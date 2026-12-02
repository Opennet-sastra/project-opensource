//! The resource dispatcher's shared empty state.
//!
//! `resource/StudentDetailsResources.jsp?resourceid=N` renders "nothing to show" in a few
//! closely related ways (seen on both portals), always as a table **without** column headers:
//!
//! * one `ui-widget-header` table whose only non-blank row is a single cell reading
//!   `No Record(s) Found` (most resources);
//! * the same with the wording `No records found.` (hostel resources 32 / 33);
//! * a title row (one cell, e.g. `SCHOLARSHIP AMOUNT ISSUED`) followed by the single
//!   `No Record(s) Found` cell (resource 71).
//!
//! Page modules accept it as [`FetchResult::Empty`](swi_core::FetchResult::Empty) when their own
//! table is missing; anything else without the page's markers stays `LayoutChanged`.

use crate::parse::{self, Document};

/// Text of the dispatcher's empty-state cell.
pub const NO_RECORDS: &str = "No Record(s) Found";

/// Every empty-state wording seen, compared case-insensitively.
pub const NO_RECORDS_WORDINGS: &[&str] = &[NO_RECORDS, "No records found.", "No records found"];

/// True when `text` is one of [`NO_RECORDS_WORDINGS`] (case-insensitive).
pub fn is_no_records_text(text: &str) -> bool {
    NO_RECORDS_WORDINGS
        .iter()
        .any(|w| text.eq_ignore_ascii_case(w))
}

/// True when some table in `doc` consists only of single-cell rows, the last of which reads one
/// of [`NO_RECORDS_WORDINGS`] (case-insensitive), with at most one title row before it.
/// Comments and scripts are not looked at, so the JSP fragments the portal leaks in HTML
/// comments cannot trigger it.
pub fn is_no_records(doc: &Document) -> bool {
    parse::select_all(doc, "table").into_iter().any(|t| {
        let rows = parse::table_rows(t);
        matches!(rows.len(), 1 | 2)
            && rows.iter().all(|r| r.len() == 1)
            && is_no_records_text(&rows[rows.len() - 1][0])
    })
}

// ── academics extras: per-page empty wording ──

/// Empty state of "Arrear Details" (resource 61): the column headers are rendered, followed by a
/// single-cell row with this text.
pub const NO_ARREARS: &str = "No Arrear(s) Found";

/// True when some table row in `doc` is a single non-blank cell reading `message`
/// (case-insensitive, trailing `.` ignored), even below header rows. For pages whose empty state
/// keeps the column headers (unlike [`is_no_records`]). Comments and scripts are not looked at.
pub fn has_message_row(doc: &Document, message: &str) -> bool {
    let wanted = message.trim_end_matches('.');
    parse::select_all(doc, "table").into_iter().any(|t| {
        parse::table_rows(t).iter().any(|row| {
            let cells: Vec<&String> = row.iter().filter(|c| !c.is_empty()).collect();
            cells.len() == 1 && cells[0].trim_end_matches('.').eq_ignore_ascii_case(wanted)
        })
    })
}

// ── end academics extras ──

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a_message_row_below_headers() {
        let html = r"<table><tr><td>Arrear Details</td></tr>
            <tr><td>Sl.No.</td><td>Code</td></tr><tr><td colspan=5>No Arrear(s) Found</td></tr></table>
            <!-- <table><tr><td>No records found.</td></tr></table> -->";
        let doc = parse::document(html);
        assert!(has_message_row(&doc, NO_ARREARS));
        assert!(!has_message_row(&doc, "No records found."));
    }

    #[test]
    fn detects_the_dispatcher_empty_state() {
        let html = r#"<br><table><TR class="ui-widget-header"><TD align=center colspan='5'>No Record(s) Found</TD></TR></table>
            <!-- No Record(s) Found -->"#;
        assert!(is_no_records(&parse::document(html)));
    }

    #[test]
    fn detects_the_other_wordings() {
        let lower = r#"<table cellspacing="1" width="97%"><tr><td colspan="4">No records found.</td></tr></table>"#;
        assert!(is_no_records(&parse::document(lower)));
        let titled = r#"<table><tr><td colspan="5">SAMPLE TITLE</td></tr>
            <tr><td colspan="5" class="tablecontent01">No Record(s) Found</td></tr></table>"#;
        assert!(is_no_records(&parse::document(titled)));
    }

    #[test]
    fn ignores_comments_and_tables_with_data() {
        assert!(!is_no_records(&parse::document(
            "<p>x</p><!-- <table><tr><td>No Record(s) Found</td></tr></table> -->"
        )));
        assert!(!is_no_records(&parse::document(
            "<table><tr><td>No Record(s) Found</td></tr><tr><td>A</td></tr></table>"
        )));
        assert!(!is_no_records(&parse::document(
            "<table><tr><td>A</td><td>B</td></tr><tr><td>No Record(s) Found</td></tr></table>"
        )));
        assert!(!is_no_records(&parse::document(
            "<table><tr><td>T</td></tr><tr><td>U</td></tr><tr><td>No records found.</td></tr></table>"
        )));
    }
}
