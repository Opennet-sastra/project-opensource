//! A header + rows table for resource pages whose populated layout has **not been seen** yet
//! (only their empty state was captured): hostel absent abstract / details (resources 32, 33)
//! and the scholarship amount issued (resource 71).
//!
//! Instead of guessing column names, these pages are returned as the portal prints them: the
//! optional one-cell title row, the column header row and the data rows (text, normalised).
//! Once a populated capture exists, a typed module should replace this.
//!
//! # Rules
//!
//! * A candidate table has (after an optional one-cell title row) a header row of at least two
//!   non-blank cells, followed by data rows with the same number of cells (rows with a different
//!   count, e.g. a `Total :` row, are skipped).
//! * With a `title` marker, only a table whose title row contains it (case-insensitive)
//!   counts; that table without data rows is [`FetchResult::Empty`].
//! * The dispatcher's empty state ([`empty_state`](super::empty_state)) is
//!   [`FetchResult::Empty`]; anything else is [`LayoutChanged`](swi_core::Error::LayoutChanged).

use crate::{engine, modules::empty_state, parse};
use swi_core::{FetchResult, Result};

/// A table as printed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GenericTable {
    /// The one-cell title row above the header, if any.
    pub title: Option<String>,
    /// Header cells.
    pub columns: Vec<String>,
    /// Data rows, each with `columns.len()` cells.
    pub rows: Vec<Vec<String>>,
}

impl GenericTable {
    /// Index of the first column whose header contains `needle` (case-insensitive).
    pub fn column(&self, needle: &str) -> Option<usize> {
        let needle = needle.to_ascii_lowercase();
        self.columns
            .iter()
            .position(|c| c.to_ascii_lowercase().contains(&needle))
    }
}

/// Parse `html` as described in the [module docs](self). `page` names errors.
pub(crate) fn parse_page(
    page: &str,
    html: &str,
    title: Option<&str>,
) -> Result<FetchResult<GenericTable>> {
    let doc = parse::document(html);
    let mut titled_but_empty = false;
    for table in parse::select_all(&doc, "table") {
        let rows = parse::table_rows(table);
        let (table_title, rest) = match rows.split_first() {
            Some((first, rest)) if first.len() == 1 => (Some(first[0].clone()), rest),
            _ => (None, rows.as_slice()),
        };
        if let Some(marker) = title {
            let matches = table_title.as_deref().is_some_and(|t| {
                t.to_ascii_lowercase()
                    .contains(&marker.to_ascii_lowercase())
            });
            if !matches {
                continue;
            }
        }
        let Some(at) = rest
            .iter()
            .position(|r| r.len() >= 2 && r.iter().all(|c| parse::non_blank(c).is_some()))
        else {
            titled_but_empty |= title.is_some();
            continue;
        };
        let columns = rest[at].clone();
        let data: Vec<Vec<String>> = rest[at + 1..]
            .iter()
            .filter(|r| r.len() == columns.len())
            .cloned()
            .collect();
        if data.is_empty() {
            titled_but_empty |= title.is_some();
            continue;
        }
        return Ok(FetchResult::Fresh(GenericTable {
            title: table_title,
            columns,
            rows: data,
        }));
    }
    if titled_but_empty || empty_state::is_no_records(&doc) {
        return Ok(FetchResult::Empty);
    }
    Err(engine::layout_changed(page, "data table"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    #[test]
    fn reads_title_header_and_rows() {
        let html = r#"<table><tr><td colspan="3">SAMPLE TITLE</td></tr>
            <tr><td>Date</td><td>Particulars</td><td>Amount</td></tr>
            <tr><td>01-02-2030</td><td>Thing</td><td>1,000.00</td></tr>
            <tr><td colspan="2">Total :</td><td>1,000.00</td></tr></table>"#;
        let FetchResult::Fresh(t) = parse_page("x", html, Some("sample")).unwrap() else {
            panic!("expected Fresh");
        };
        assert_eq!(t.title.as_deref(), Some("SAMPLE TITLE"));
        assert_eq!(t.columns, ["Date", "Particulars", "Amount"]);
        assert_eq!(t.rows.len(), 1);
        assert_eq!(t.column("amount"), Some(2));
        // Without a marker, the first table with a header + rows is taken.
        assert!(parse_page("x", html, None).unwrap().is_fresh());
    }

    #[test]
    fn empty_and_layout_changed() {
        let titled = r#"<table><tr><td colspan="5">SAMPLE TITLE</td></tr>
            <tr><td colspan="5">No Record(s) Found</td></tr></table>"#;
        assert_eq!(
            parse_page("x", titled, Some("SAMPLE TITLE")).unwrap(),
            FetchResult::Empty
        );
        let lower = r#"<table width="97%"><tr><td colspan="4">No records found.</td></tr></table>"#;
        assert_eq!(parse_page("x", lower, None).unwrap(), FetchResult::Empty);
        assert!(matches!(
            parse_page("x", "<br> Dear , Please contact admin office!", None),
            Err(Error::LayoutChanged { .. })
        ));
        // A data table under another title does not satisfy the marker.
        let other = r"<table><tr><td>OTHER</td></tr><tr><td>A</td><td>B</td></tr>
            <tr><td>1</td><td>2</td></tr></table>";
        assert!(matches!(
            parse_page("x", other, Some("SAMPLE TITLE")),
            Err(Error::LayoutChanged { .. })
        ));
    }
}
