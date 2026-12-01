//! The resource dispatcher's shared empty state.
//!
//! `resource/StudentDetailsResources.jsp?resourceid=N` renders "nothing to show" the same way for
//! every resource (seen on both portals): one `ui-widget-header` table whose only non-blank row
//! is a single cell reading `No Record(s) Found`, with **no** column headers. Page modules accept
//! it as [`FetchResult::Empty`](swi_core::FetchResult::Empty) when their own table is missing;
//! anything else without the page's markers stays `LayoutChanged`.

use crate::parse::{self, Document};

/// Text of the dispatcher's empty-state cell.
pub const NO_RECORDS: &str = "No Record(s) Found";

/// True when some table in `doc` consists of exactly one non-blank row with a single cell
/// reading [`NO_RECORDS`] (case-insensitive). Comments and scripts are not looked at, so the
/// JSP fragments the portal leaks in HTML comments cannot trigger it.
pub fn is_no_records(doc: &Document) -> bool {
    parse::select_all(doc, "table").into_iter().any(|t| {
        let rows = parse::table_rows(t);
        rows.len() == 1 && rows[0].len() == 1 && rows[0][0].eq_ignore_ascii_case(NO_RECORDS)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_dispatcher_empty_state() {
        let html = r#"<br><table><TR class="ui-widget-header"><TD align=center colspan='5'>No Record(s) Found</TD></TR></table>
            <!-- No Record(s) Found -->"#;
        assert!(is_no_records(&parse::document(html)));
    }

    #[test]
    fn ignores_comments_and_tables_with_data() {
        assert!(!is_no_records(&parse::document(
            "<p>x</p><!-- <table><tr><td>No Record(s) Found</td></tr></table> -->"
        )));
        assert!(!is_no_records(&parse::document(
            "<table><tr><td>No Record(s) Found</td></tr><tr><td>A</td></tr></table>"
        )));
    }
}
