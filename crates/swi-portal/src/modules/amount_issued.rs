//! Scholarship amount issued (resource 71, sidebar "Amount Issued"): amounts paid out **to** the
//! student.
//!
//! # What was seen
//!
//! Only the empty state, on both portals: a table whose title row reads `SCHOLARSHIP AMOUNT
//! ISSUED` (`colspan=5`) followed by a `No Record(s) Found` row. The populated columns are
//! unknown (five, from the `colspan`), so the page is returned as a [`GenericTable`] (header +
//! rows as printed) plus, per row, the amount from the first column whose header contains
//! `Amount` (in paise, when it parses).
//!
//! # Markers and empty state
//!
//! The title `SCHOLARSHIP AMOUNT ISSUED` is the marker: that table without data rows (or the
//! dispatcher's empty state) is [`FetchResult::Empty`]; no such table is
//! [`LayoutChanged`](swi_core::Error::LayoutChanged).
//!
//! Not stored yet: with no populated sample, a table (migration) would be designed blind; the
//! parser output is enough for an app to show the rows.

use crate::{
    engine,
    modules::{
        generic_table::{self, GenericTable},
        Page, PageId,
    },
    parse, PortalClient,
};
use swi_core::{FetchResult, Result, Session};

/// Title of the page's table (structural marker).
pub const TITLE: &str = "SCHOLARSHIP AMOUNT ISSUED";

/// The parsed page.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AmountIssued {
    /// The table as printed.
    pub table: GenericTable,
    /// Per row of [`table`](Self::table): the `Amount` column in paise, when present and valid.
    pub amounts_paise: Vec<Option<i64>>,
}

/// Page module for resource 71.
pub struct AmountIssuedPage;

impl Page for AmountIssuedPage {
    const ID: PageId = PageId::AmountIssued;
    type Output = AmountIssued;

    fn parse(html: &str) -> FetchResult<AmountIssued> {
        engine::from_result(generic_table::parse_page(
            Self::ID.name(),
            html,
            Some(TITLE),
        ))
        .map(|table| {
            let col = table.column("amount");
            let amounts_paise = table
                .rows
                .iter()
                .map(|r| col.and_then(|c| parse::parse_money_paise(&r[c])))
                .collect();
            AmountIssued {
                table,
                amounts_paise,
            }
        })
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<AmountIssued> {
    AmountIssuedPage::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(client: &PortalClient, session: &Session) -> Result<FetchResult<AmountIssued>> {
    client.fetch::<AmountIssuedPage>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    #[test]
    fn empty_state() {
        let html = r#"<table cellspacing="0" cellpadding="5" width="97%">
            <tr><td colspan="5">SCHOLARSHIP AMOUNT ISSUED</td></tr>
            <tr><td colspan="5" class="tablecontent01">No Record(s) Found</td></tr></table>"#;
        assert_eq!(parse(html), FetchResult::Empty);
    }

    #[test]
    fn rows_with_amounts() {
        let html = r#"<table><tr><td colspan="5">SCHOLARSHIP AMOUNT ISSUED</td></tr>
            <tr><td>Sl.No</td><td>Scheme</td><td>Date</td><td>Amount</td><td>Remarks</td></tr>
            <tr><td>1</td><td>Sample scheme</td><td>01-02-2030</td><td>12,500.00</td><td>x</td></tr>
            <tr><td>2</td><td>Other</td><td>01-03-2030</td><td>n/a</td><td>y</td></tr></table>"#;
        let FetchResult::Fresh(a) = parse(html) else {
            panic!("expected Fresh");
        };
        assert_eq!(a.table.rows.len(), 2);
        assert_eq!(a.amounts_paise, vec![Some(1_250_000), None]);
    }

    #[test]
    fn dispatcher_empty_state_and_layout_changed() {
        assert_eq!(
            parse("<table><tr><td>No Record(s) Found</td></tr></table>"),
            FetchResult::Empty
        );
        assert!(matches!(
            parse("<br> Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
