//! Curriculum & syllabus links.
//!
//! Target: `https://www.sastra.edu/academics/curriculum-and-syllabus.html`.
//! The page has one `.program-grid-container[data-campus]` per campus. Inside,
//! `p.program-description` headings ("B.Tech., Programmes") are followed by
//! `article.program-card`s holding the programme title (`h3.program-title`)
//! and one `a.batch-btn` per regulation batch.
//!
//! Each batch link opens a Flip-PDF flipbook of the consolidated course
//! directory on `apps.sastra.edu`. Flipbooks are page images driven by
//! JavaScript, so course lists cannot be scraped from them; this module
//! returns the programme → batch → flipbook index only.

use std::sync::LazyLock;

use html_scraper::Html;
use regex::Regex;
use reqwest::Client;

use domain::{CurriculumProgram, DomainError};

use super::{absolute_url, dates, element_text, fetch_page, sel};

pub const CURRICULUM_PAGE: &str = "https://www.sastra.edu/academics/curriculum-and-syllabus.html";

/// Fetch and parse the curriculum page.
pub async fn fetch_curriculum(client: &Client) -> Result<Vec<CurriculumProgram>, DomainError> {
    let html = fetch_page(client, CURRICULUM_PAGE).await?;
    parse_curriculum(&html)
}

/// Parse the curriculum page into one [`CurriculumProgram`] per batch link.
///
/// Cards without a link (e.g. Chennai campus programmes) are skipped.
pub fn parse_curriculum(html: &str) -> Result<Vec<CurriculumProgram>, DomainError> {
    let document = Html::parse_document(html);
    let containers: Vec<_> = document.select(&sel(".program-grid-container")).collect();
    if containers.is_empty() {
        return Err(DomainError::Parse(
            "curriculum: `.program-grid-container` not found (layout changed?)".into(),
        ));
    }

    let walk_sel = sel("p.program-description, article.program-card");
    let title_sel = sel(".program-title");
    let batch_sel = sel("a.batch-btn[href]");

    let mut programs: Vec<CurriculumProgram> = Vec::new();
    for container in containers {
        let campus = container
            .value()
            .attr("data-campus")
            .map_or_else(String::new, title_case);
        let mut category = String::new();

        for el in container.select(&walk_sel) {
            if el.value().name() == "p" {
                category = element_text(&el);
                continue;
            }
            let title = el
                .select(&title_sel)
                .next()
                .map_or_else(String::new, |t| element_text(&t));
            if title.is_empty() {
                continue;
            }
            for link in el.select(&batch_sel) {
                let Some(index_url) = link
                    .value()
                    .attr("href")
                    .and_then(|h| absolute_url(CURRICULUM_PAGE, h))
                    .map(normalise_index_url)
                else {
                    continue;
                };
                if programs
                    .iter()
                    .any(|p| p.index_url == index_url && p.campus == campus)
                {
                    continue;
                }
                let label = element_text(&link);
                let batch = batch_from_label(&label).or_else(|| batch_from_url(&index_url));
                programs.push(CurriculumProgram {
                    campus: campus.clone(),
                    category: category.clone(),
                    title: title.clone(),
                    school_code: school_code_from_url(&index_url),
                    batch,
                    index_url,
                });
            }
        }
    }
    Ok(programs)
}

/// Flipbook URLs are directories; give them a trailing slash so the same
/// programme linked as `…/BCSE/202122` and `…/BCSE/202122/` compares equal.
fn normalise_index_url(url: String) -> String {
    if url.ends_with('/') || url.contains('?') {
        url
    } else {
        format!("{url}/")
    }
}

fn path_segments(url: &str) -> Vec<&str> {
    let path = url.split("://").nth(1).unwrap_or(url);
    path.split('/').skip(1).filter(|s| !s.is_empty()).collect()
}

/// First path segment after the leading `prog/` (and a stray `Prog/`) that is
/// not a batch, e.g. `SoC` in `/prog/SoC/BCSE/202122/`.
pub(crate) fn school_code_from_url(url: &str) -> Option<String> {
    path_segments(url)
        .into_iter()
        .skip_while(|s| s.eq_ignore_ascii_case("prog"))
        .find(|s| dates::normalise_academic_year(s).is_none())
        .map(str::to_string)
}

/// Batch from a button label such as `"2024-25"` or `"2022-27"` (five-year
/// law programmes), kept as `YYYY-YY`.
pub(crate) fn batch_from_label(label: &str) -> Option<String> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(20\d{2})\s*[-–_/]\s*(\d{2})\b").expect("static regex"));
    let caps = RE.captures(label)?;
    Some(format!("{}-{}", &caps[1], &caps[2]))
}

/// Batch from the URL: a `2025_26` / `202122` / `2025-26` path segment, or a
/// `…202526` suffix on the programme code (`BEEE202526`).
pub(crate) fn batch_from_url(url: &str) -> Option<String> {
    path_segments(url)
        .into_iter()
        .rev()
        .find_map(dates::normalise_academic_year)
}

fn title_case(raw: &str) -> String {
    let mut chars = raw.trim().chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}
