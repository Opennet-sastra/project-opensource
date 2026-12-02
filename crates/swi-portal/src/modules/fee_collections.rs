//! Fee collections / payment history (roadmap phase 13):
//! `resource/StudentDetailsResources.jsp?resourceid=12`.
//!
//! # Structure (from a live capture)
//!
//! One table titled "FEE COLLECTIONS" with columns `Sem.`, `Institution`, `Particulars`,
//! `Amount Collected`, `Collected Date` (one row per fee head collected, e.g. several rows for
//! one payment). The last row is a `Total :` row with fewer cells, which is skipped. There is
//! **no receipt number** on the page; the facade derives a deterministic id. Institutions seen:
//! `SASTRA`, `STUDENTS HOME` (the hostel).
//!
//! **Empty state** (shared by every `StudentDetailsResources.jsp` resource): a one-row table
//! `No Record(s) Found` and no column headers. That is [`FetchResult::Empty`].

use crate::{
    engine,
    modules::{Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use serde::Serialize;
use swi_core::{FetchResult, Raw, Result, Session};

/// Column headers that identify the collections table.
const HEADERS: [&str; 5] = [
    "Sem.",
    "Institution",
    "Particulars",
    "Amount Collected",
    "Collected Date",
];

/// One collected fee head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeeCollection {
    /// `Sem.` column.
    pub semester: Option<u32>,
    /// `Institution` column as shown (`SASTRA`, `STUDENTS HOME`, ...).
    pub institution: String,
    /// `Particulars` column: the fee head (`Tuition Fees`, `Mess Fee <month>`, ...).
    pub particulars: String,
    /// `Amount Collected` column in paise.
    pub amount_paise: Raw<i64>,
    /// `Collected Date` column.
    pub collected_on: Option<Raw<NaiveDate>>,
}

/// The fee collections page.
pub struct FeeCollections;

impl Page for FeeCollections {
    const ID: PageId = PageId::FeeCollections;
    type Output = Vec<FeeCollection>;

    fn parse(html: &str) -> FetchResult<Self::Output> {
        engine::from_result((|| {
            let name = Self::ID.name();
            let doc = parse::document(html);
            let Some(table) = parse::find_table_with_headers(&doc, &HEADERS) else {
                return if super::empty_state::is_no_records(&doc) {
                    Ok(FetchResult::Empty)
                } else {
                    Err(engine::layout_changed(
                        name,
                        "fee collections table not found",
                    ))
                };
            };
            let rows = parse::table_rows(table);
            let header_at = parse::header_row_index(&rows, &HEADERS)
                .ok_or_else(|| engine::layout_changed(name, "fee collections header row"))?;
            let header = &rows[header_at];
            let col = |h: &str| parse::column_index(header, h).expect("header checked above");
            let [sem, inst, part, amount, date] = HEADERS.map(col);
            let mut out = Vec::new();
            for cells in &rows[header_at + 1..] {
                // The `Total :` row has fewer cells.
                if cells.len() != header.len() {
                    continue;
                }
                let amount_text = &cells[amount];
                let paise = parse::parse_money_paise(amount_text).ok_or_else(|| {
                    engine::parse_error(name, "Amount Collected is not an amount")
                })?;
                let collected_on = match parse::non_blank(&cells[date]) {
                    None => None,
                    Some(t) => Some(parse::raw_date(&t).ok_or_else(|| {
                        engine::parse_error(name, "Collected Date is not a date")
                    })?),
                };
                out.push(FeeCollection {
                    semester: parse::parse_int(&cells[sem]).and_then(|n| u32::try_from(n).ok()),
                    institution: cells[inst].clone(),
                    particulars: cells[part].clone(),
                    amount_paise: Raw::new(amount_text.clone(), paise),
                    collected_on,
                });
            }
            Ok(engine::rows_or_empty(out))
        })())
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<FeeCollection>> {
    FeeCollections::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<FeeCollection>>> {
    client.fetch::<FeeCollections>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn row(sem: &str, inst: &str, part: &str, amount: &str, date: &str) -> String {
        format!(
            r#"<TR><TD class="tablecontent01"> {sem}</TD><TD class="tablecontent01"> {inst}</TD>
            <TD class="tablecontent01" align=left> {part} </TD>
            <TD class="tablecontent01" align='right'> {amount}</TD>
            <TD class="tablecontent01" nowrap> {date}</TD></TR>"#
        )
    }

    fn page(rows: &str) -> String {
        format!(
            r#"<br><table border="1"><TR class="ui-widget-header"><TD colspan='5'>FEE COLLECTIONS</TD></TR>
            <TR class="ui-widget-header"><TD>Sem.</TD><TD>Institution</TD><TD>Particulars</TD>
            <TD>Amount Collected</TD><TD nowrap>Collected Date</TD></TR>
            {rows}
            <TR><TD colspan="3" align="right"><B>Total :</B></TD><TD><B> 9,99,999.00</B></TD><TD>&nbsp;</TD>
            </TABLE><!-- else if (intResourceId == 13) {{ %> -->"#
        )
    }

    #[test]
    fn parses_rows_and_skips_total() {
        let html = page(&format!(
            "{}{}",
            row("1", "SASTRA", "Tuition Fees", "10,000.00", "05-07-2025"),
            row("2", "STUDENTS HOME", "Mess Fee Aug/2025", "1,500.50", "")
        ));
        let FetchResult::Fresh(rows) = parse(&html) else {
            panic!("expected rows");
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].semester, Some(1));
        assert_eq!(rows[0].institution, "SASTRA");
        assert_eq!(rows[0].particulars, "Tuition Fees");
        assert_eq!(rows[0].amount_paise.value, 1_000_000);
        assert_eq!(
            rows[0].collected_on.as_ref().map(|d| d.value),
            NaiveDate::from_ymd_opt(2025, 7, 5)
        );
        assert_eq!(rows[1].institution, "STUDENTS HOME");
        assert_eq!(rows[1].amount_paise.value, 150_050);
        assert_eq!(rows[1].collected_on, None);
    }

    #[test]
    fn no_records_is_empty() {
        let html = r#"<br><table border="1"><TR class="ui-widget-header">
            <TD align=center colspan='5'>No Record(s) Found</TD></TR></table>"#;
        assert_eq!(parse(html), FetchResult::Empty);
        assert_eq!(parse(&page("")), FetchResult::Empty);
    }

    #[test]
    fn other_page_is_layout_changed() {
        assert!(matches!(
            parse("<table><tr><td>Course Code</td></tr></table>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }

    #[test]
    fn bad_date_is_parse_error() {
        let html = page(&row("1", "SASTRA", "Tuition Fees", "1.00", "soon"));
        assert!(matches!(
            parse(&html),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
    }
}
