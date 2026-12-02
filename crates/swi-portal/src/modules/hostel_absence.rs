//! Hostel absences: resource 32 "Absent Abstract" and resource 33 "Absent Details" (sidebar
//! hostel section).
//!
//! # What was seen
//!
//! Only the empty state (resource 33 on both portals, resource 32 on the parent portal; the
//! student portal's resource 32 has not been captured): one table (`cellspacing=1`, `width=97%`) with a single
//! `colspan=4` cell reading `No records found.` (a different wording from the usual
//! `No Record(s) Found`; [`empty_state`](super::empty_state) accepts both). The populated layout
//! is unknown (probably four columns, from the `colspan`), so the pages are returned as a
//! [`GenericTable`] (header + rows as printed) rather than with guessed field names. The student
//! portal's pages are larger only because of the shared dispatcher scripts (`DataTables` set-up
//! and a leaked JSP comment), not because of extra content.
//!
//! # Markers and empty state
//!
//! See [`generic_table`](super::generic_table): a table with a header row and data rows is
//! `Fresh`; the empty-state table is [`FetchResult::Empty`]; anything else (e.g. the parent
//! portal's `Dear , Please contact admin office!`) is
//! [`LayoutChanged`](swi_core::Error::LayoutChanged).
//!
//! Not stored: no table fits until the real columns are known (`hostel_logs` holds check-in/out
//! events, not absence records).

use crate::{
    engine,
    modules::{
        generic_table::{self, GenericTable},
        Page, PageId,
    },
    PortalClient,
};
use swi_core::{FetchResult, Result, Session};

/// Page module for resource 32 (hostel absent abstract).
pub struct HostelAbsentAbstract;

impl Page for HostelAbsentAbstract {
    const ID: PageId = PageId::HostelAbsentAbstract;
    type Output = GenericTable;

    fn parse(html: &str) -> FetchResult<GenericTable> {
        engine::from_result(generic_table::parse_page(Self::ID.name(), html, None))
    }
}

/// Page module for resource 33 (hostel absent details).
pub struct HostelAbsentDetails;

impl Page for HostelAbsentDetails {
    const ID: PageId = PageId::HostelAbsentDetails;
    type Output = GenericTable;

    fn parse(html: &str) -> FetchResult<GenericTable> {
        engine::from_result(generic_table::parse_page(Self::ID.name(), html, None))
    }
}

/// Pure parser for resource 32 (offline / tests).
pub fn parse_abstract(html: &str) -> FetchResult<GenericTable> {
    HostelAbsentAbstract::parse(html)
}

/// Pure parser for resource 33 (offline / tests).
pub fn parse_details(html: &str) -> FetchResult<GenericTable> {
    HostelAbsentDetails::parse(html)
}

/// Fetch and parse resource 32 through the engine.
pub async fn fetch_abstract(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<GenericTable>> {
    client.fetch::<HostelAbsentAbstract>(session).await
}

/// Fetch and parse resource 33 through the engine.
pub async fn fetch_details(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<GenericTable>> {
    client.fetch::<HostelAbsentDetails>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const EMPTY: &str = r#"<style>.x{}</style><!-- <link href="x.css"> <script --><br><table cellspacing="1" cellpadding="0" width="97%" border="0">
        <tr><td colspan="4" align="center">No records found.</td></tr></table>"#;

    #[test]
    fn empty_state_on_both_pages() {
        assert_eq!(parse_abstract(EMPTY), FetchResult::Empty);
        assert_eq!(parse_details(EMPTY), FetchResult::Empty);
        let plain = r"<table><tr><td>No records found.</td></tr></table>";
        assert_eq!(parse_details(plain), FetchResult::Empty);
    }

    #[test]
    fn rows_are_kept_as_printed() {
        let html = r#"<table width="97%"><tr><td>Sl.No</td><td>Date</td><td>Session</td><td>Status</td></tr>
            <tr><td>1</td><td>01-02-2030</td><td>Night</td><td>Absent</td></tr></table>"#;
        let FetchResult::Fresh(t) = parse_details(html) else {
            panic!("expected Fresh");
        };
        assert_eq!(t.columns.len(), 4);
        assert_eq!(t.rows, vec![vec!["1", "01-02-2030", "Night", "Absent"]]);
    }

    #[test]
    fn admin_office_page_is_layout_changed() {
        assert!(matches!(
            parse_abstract("<br> Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
