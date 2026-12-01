//! "Academic Updates" and "News / Events" feeds.
//!
//! Two sources carry the same items:
//!
//! * the Joomla category listings — `/academic-updates.html` and
//!   `/running-events.html` — a table of title, link and **Created Date**
//!   (primary source, parsed by [`parse_listing`]);
//! * the homepage, which shows the same items in two `.newseventcontent`
//!   boxes but without dates (fallback, parsed by [`parse_homepage`]).
//!
//! The article URL is the stable key; titles get edited in place (e.g. a
//! recurring "Hall Plan" post).

use html_scraper::Html;
use reqwest::Client;

use domain::{Announcement, AnnouncementKind, DomainError};

use super::{absolute_url, dates, element_text, fetch_page, sel, SASTRA_BASE};

/// Category listing URL for a feed. `limit=100` returns every published item
/// on one page (the site keeps only the current ones published).
pub fn listing_url(kind: AnnouncementKind) -> String {
    let path = match kind {
        AnnouncementKind::AcademicUpdate => "academic-updates",
        AnnouncementKind::NewsEvent => "running-events",
    };
    format!("{SASTRA_BASE}/{path}.html?limit=100")
}

/// Fetch one feed from its category listing (with published dates).
pub async fn fetch_announcements(
    client: &Client,
    kind: AnnouncementKind,
) -> Result<Vec<Announcement>, DomainError> {
    let html = fetch_page(client, &listing_url(kind)).await?;
    parse_listing(&html, kind)
}

/// Fetch both feeds from the homepage (no published dates).
pub async fn fetch_homepage_announcements(
    client: &Client,
) -> Result<Vec<Announcement>, DomainError> {
    let html = fetch_page(client, &format!("{SASTRA_BASE}/")).await?;
    parse_homepage(&html)
}

/// Fetch `(academic_updates, news_events)`.
///
/// Uses the dated category listings; a feed whose listing fails falls back to
/// the homepage.
pub async fn fetch_all(
    client: &Client,
) -> Result<(Vec<Announcement>, Vec<Announcement>), DomainError> {
    let (updates, news) = tokio::join!(
        fetch_announcements(client, AnnouncementKind::AcademicUpdate),
        fetch_announcements(client, AnnouncementKind::NewsEvent),
    );
    if let (Ok(updates), Ok(news)) = (&updates, &news) {
        return Ok((updates.clone(), news.clone()));
    }

    log::warn!("category listing failed, falling back to the homepage");
    let homepage = fetch_homepage_announcements(client).await?;
    let pick = |kind, listed: Result<Vec<Announcement>, DomainError>| {
        listed.unwrap_or_else(|e| {
            log::warn!("{} listing: {e}", kind_label(kind));
            homepage
                .iter()
                .filter(|a| a.kind == kind)
                .cloned()
                .collect()
        })
    };
    Ok((
        pick(AnnouncementKind::AcademicUpdate, updates),
        pick(AnnouncementKind::NewsEvent, news),
    ))
}

/// Parse a Joomla category listing (`/academic-updates.html`, `/running-events.html`).
///
/// Returns `DomainError::Parse` when the listing table is missing (layout
/// change); an empty but well-formed listing gives an empty vector.
pub fn parse_listing(html: &str, kind: AnnouncementKind) -> Result<Vec<Announcement>, DomainError> {
    let document = Html::parse_document(html);

    if document.select(&sel(".category-list")).next().is_none() {
        return Err(DomainError::Parse(format!(
            "{} listing: `.category-list` not found (layout changed?)",
            kind_label(kind)
        )));
    }

    let row_sel = sel(".category-list table tbody tr");
    let cell_sel = sel("td");
    let link_sel = sel("a[href]");

    let mut items = Vec::new();
    for row in document.select(&row_sel) {
        let cells: Vec<_> = row.select(&cell_sel).collect();
        let Some(link) = cells.first().and_then(|td| td.select(&link_sel).next()) else {
            continue;
        };
        let Some(url) = link
            .value()
            .attr("href")
            .and_then(|h| absolute_url(SASTRA_BASE, h))
        else {
            continue;
        };
        let title = element_text(&link);
        if title.is_empty() {
            continue;
        }
        let published = cells
            .get(1)
            .and_then(|td| dates::parse_day_month_year(&element_text(td)));
        items.push(announcement(kind, title, url, published));
    }
    Ok(items)
}

/// Parse both feeds from the homepage.
///
/// Each `.newseventcontent` box has an `<h1>` heading ("Academic Updates",
/// "News / Events", "Advertisements"); only the first two are kept. Markup
/// inside HTML comments (an older tabbed layout) is ignored by the parser.
pub fn parse_homepage(html: &str) -> Result<Vec<Announcement>, DomainError> {
    let document = Html::parse_document(html);
    let heading_sel = sel("h1");
    let link_sel = sel("a.mod-articles-category-title[href]");

    let mut found_section = false;
    let mut items = Vec::new();
    for section in document.select(&sel(".newseventcontent")) {
        let Some(heading) = section.select(&heading_sel).next() else {
            continue;
        };
        let heading = element_text(&heading).to_ascii_lowercase();
        let kind = if heading.contains("academic update") {
            AnnouncementKind::AcademicUpdate
        } else if heading.contains("news") {
            AnnouncementKind::NewsEvent
        } else {
            continue;
        };
        found_section = true;

        for link in section.select(&link_sel) {
            let title = element_text(&link);
            let url = link
                .value()
                .attr("href")
                .and_then(|h| absolute_url(SASTRA_BASE, h));
            if let (false, Some(url)) = (title.is_empty(), url) {
                items.push(announcement(kind, title, url, None));
            }
        }
    }

    if !found_section {
        return Err(DomainError::Parse(
            "homepage: no Academic Updates / News sections found (layout changed?)".into(),
        ));
    }
    Ok(items)
}

fn announcement(
    kind: AnnouncementKind,
    title: String,
    url: String,
    published: Option<String>,
) -> Announcement {
    let (event_start, event_end) = dates::parse_event_range(&title).unzip();
    Announcement {
        kind,
        title,
        url,
        published,
        event_start,
        event_end,
    }
}

fn kind_label(kind: AnnouncementKind) -> &'static str {
    match kind {
        AnnouncementKind::AcademicUpdate => "academic updates",
        AnnouncementKind::NewsEvent => "news/events",
    }
}
