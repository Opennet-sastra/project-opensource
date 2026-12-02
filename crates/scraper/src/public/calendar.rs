//! Academic calendar PDFs.
//!
//! Target: `https://www.sastra.edu/academics/calendar.html` — an article whose
//! body is a list of PDF links, one per academic year ("Calendar 2026 - 27",
//! …), newest first. There is no HTML table of events; the calendar itself
//! only exists as PDF.

use html_scraper::Html;
use reqwest::Client;

use domain::{CalendarEntry, DomainError};

use super::{absolute_url, dates, element_text, fetch_page, sel};

pub const CALENDAR_PAGE: &str = "https://www.sastra.edu/academics/calendar.html";

/// Fetch and parse the academic calendar page.
pub async fn fetch_calendar(client: &Client) -> Result<Vec<CalendarEntry>, DomainError> {
    let html = fetch_page(client, CALENDAR_PAGE).await?;
    parse_calendar(&html)
}

/// Parse the calendar article into one [`CalendarEntry`] per PDF link, in page
/// order (newest first).
pub fn parse_calendar(html: &str) -> Result<Vec<CalendarEntry>, DomainError> {
    let document = Html::parse_document(html);
    let Some(article) = document.select(&sel(".item-page")).next() else {
        return Err(DomainError::Parse(
            "calendar: `.item-page` article not found (layout changed?)".into(),
        ));
    };

    let mut entries: Vec<CalendarEntry> = Vec::new();
    for link in article.select(&sel("a[href]")) {
        let Some(href) = link.value().attr("href") else {
            continue;
        };
        let is_pdf = href
            .split(['?', '#'])
            .next()
            .is_some_and(|p| p.to_ascii_lowercase().ends_with(".pdf"));
        if !is_pdf {
            continue;
        }
        let Some(pdf_url) = absolute_url(CALENDAR_PAGE, href) else {
            continue;
        };
        if entries.iter().any(|e| e.pdf_url == pdf_url) {
            continue;
        }
        let title = element_text(&link);
        let academic_year =
            dates::normalise_academic_year(&title).or_else(|| dates::normalise_academic_year(href));
        entries.push(CalendarEntry {
            title,
            academic_year,
            pdf_url,
        });
    }
    Ok(entries)
}
