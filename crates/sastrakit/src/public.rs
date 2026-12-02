//! Public-site resources (`sastra.edu`, no login), backed by `sastrakit-scraper`.

use crate::registry::PublicResource;
use async_trait::async_trait;
use chrono::NaiveDate;
use domain::{Announcement, CalendarEntry, DomainError};
use sastrakit_scraper::{public, SastraPublicSource};
use sastrakit_storage::{AnnouncementRow, CalendarEventRow, ChangeSet, Resource, Store};
use std::collections::HashSet;
use swi_core::{Error as PortalError, FetchResult};

/// Map a scraper error onto the shared error type, so the engine classifies it the same way
/// (network → offline; parse → layout changed).
fn portal_error(page: &str, error: DomainError) -> PortalError {
    match error {
        DomainError::Network(detail) => PortalError::Network {
            context: format!("fetching {page}"),
            detail,
        },
        // The site answered: never "offline".
        DomainError::Http { status, detail } => match status {
            429 | 500..=599 => PortalError::PortalDown {
                status: Some(status),
            },
            401 | 403 => PortalError::AccessDenied {
                page: page.to_owned(),
            },
            _ => PortalError::LayoutChanged {
                page: page.to_owned(),
                detail,
            },
        },
        DomainError::Parse(detail) => PortalError::LayoutChanged {
            page: page.to_owned(),
            detail,
        },
        DomainError::Other(detail) => PortalError::Parse {
            page: page.to_owned(),
            detail,
        },
    }
}

fn list<T>(page: &str, result: Result<Vec<T>, DomainError>) -> FetchResult<Vec<T>> {
    match result {
        Ok(rows) if rows.is_empty() => FetchResult::Empty,
        Ok(rows) => FetchResult::Fresh(rows),
        Err(e) => FetchResult::failed(portal_error(page, e)),
    }
}

fn date(text: Option<&str>) -> Option<NaiveDate> {
    text.and_then(|t| NaiveDate::parse_from_str(t, "%Y-%m-%d").ok())
}

/// "Academic Updates" and "News / Events" feeds → `announcements`.
pub(crate) struct Announcements(pub(crate) SastraPublicSource);

#[async_trait]
impl PublicResource for Announcements {
    type Output = Vec<Announcement>;
    type Rows = Vec<AnnouncementRow>;

    fn resource(&self) -> Resource {
        Resource::Announcements
    }

    async fn fetch(&self) -> swi_core::Result<FetchResult<Self::Output>> {
        let result =
            public::announcements::fetch_all(self.0.client())
                .await
                .map(|(mut updates, news)| {
                    updates.extend(news);
                    updates
                });
        Ok(list("announcements", result))
    }

    fn to_rows(&self, output: Self::Output) -> Self::Rows {
        // The URL is the natural key; the same article can appear in both feeds.
        let mut seen = HashSet::new();
        output
            .into_iter()
            .filter(|a| seen.insert(a.url.clone()))
            .map(|a| AnnouncementRow {
                published_on: date(a.published.as_deref()),
                kind: a.kind.as_str().to_owned(),
                title: a.title,
                url: a.url,
            })
            .collect()
    }

    fn write(
        &self,
        store: &Store,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_announcements(rows, content_hash)
    }
}

/// Academic-calendar PDFs → `calendar_events` (title as the event, no dates: the site only
/// links PDFs).
pub(crate) struct Calendar(pub(crate) SastraPublicSource);

#[async_trait]
impl PublicResource for Calendar {
    type Output = Vec<CalendarEntry>;
    type Rows = Vec<CalendarEventRow>;

    fn resource(&self) -> Resource {
        Resource::Calendar
    }

    async fn fetch(&self) -> swi_core::Result<FetchResult<Self::Output>> {
        Ok(list(
            "calendar",
            public::calendar::fetch_calendar(self.0.client()).await,
        ))
    }

    fn to_rows(&self, output: Self::Output) -> Self::Rows {
        // Natural key is (event, start_date) and start_date is always None here.
        let mut seen = HashSet::new();
        output
            .into_iter()
            .filter(|c| seen.insert(c.title.clone()))
            .map(|c| CalendarEventRow {
                event: c.title,
                start_date: None,
                end_date: None,
                pdf_url: Some(c.pdf_url),
            })
            .collect()
    }

    fn write(
        &self,
        store: &Store,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_calendar(rows, content_hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_status_errors_are_not_network_errors() {
        let http = |status| DomainError::Http {
            status,
            detail: "x".into(),
        };
        assert_eq!(
            portal_error("a", http(503)),
            PortalError::PortalDown { status: Some(503) }
        );
        assert!(matches!(
            portal_error("a", http(404)),
            PortalError::LayoutChanged { .. }
        ));
        assert!(matches!(
            portal_error("a", DomainError::Network("dns".into())),
            PortalError::Network { .. }
        ));
    }
}
