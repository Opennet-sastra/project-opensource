//! Fee dues as one table (resource 20): `resource/StudentDetailsResources.jsp?resourceid=20`.
//!
//! Served by the **parent** portal, which has no `accounts/Feedue*.jsp` pages (they are an
//! empty 404 there). The student portal answers resource 20 with an empty body (no table, no
//! empty-state text), which this parser reports as `LayoutChanged`: on the student portal use
//! [`fee_due`](super::fee_due) instead.
//!
//! # Structure (from a live parent-portal capture)
//!
//! One table titled "FEE DUE" with columns `Sem.`, `Institution`, `Particulars`, `Due Amount`,
//! `Due Date`, then a `Total :` row and an "Exam Fee Split-up" notes row (both skipped). Unlike
//! the student page there is no checkbox, so **no portal due id** and no pay controls.
//! Empty state (shared by the resource pages): a lone `No Record(s) Found` row → `Empty`.

use crate::{
    engine,
    modules::{Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use serde::Serialize;
use swi_core::{FetchResult, Raw, Result, Session};

/// Column headers that identify the table.
const HEADERS: [&str; 5] = [
    "Sem.",
    "Institution",
    "Particulars",
    "Due Amount",
    "Due Date",
];

/// One fee demand row of resource 20.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResourceFeeDue {
    /// `Sem.` column.
    pub semester: Option<u32>,
    /// `Institution` column as shown (`SASTRA`, `STUDENTS HOME`, ...).
    pub institution: String,
    /// `Particulars` column: the fee title.
    pub particulars: String,
    /// `Due Amount` column in paise.
    pub amount_paise: Raw<i64>,
    /// `Due Date` column.
    pub due_date: Option<Raw<NaiveDate>>,
}

/// The resource-20 fee due page.
pub struct FeeDueResource;

impl Page for FeeDueResource {
    const ID: PageId = PageId::FeeDueResource;
    type Output = Vec<ResourceFeeDue>;

    fn parse(html: &str) -> FetchResult<Self::Output> {
        engine::from_result((|| {
            let name = Self::ID.name();
            let doc = parse::document(html);
            let Some(table) = parse::find_table_with_headers(&doc, &HEADERS) else {
                return if super::empty_state::is_no_records(&doc) {
                    Ok(FetchResult::Empty)
                } else {
                    Err(engine::layout_changed(name, "fee due table not found"))
                };
            };
            let rows = parse::table_rows(table);
            let header_at = parse::header_row_index(&rows, &HEADERS)
                .ok_or_else(|| engine::layout_changed(name, "fee due header row"))?;
            let header = &rows[header_at];
            let col = |h: &str| parse::column_index(header, h).expect("header checked above");
            let [sem, inst, part, amount, date] = HEADERS.map(col);
            let mut out = Vec::new();
            for cells in &rows[header_at + 1..] {
                // `Total :` and notes rows have fewer cells.
                if cells.len() != header.len() {
                    continue;
                }
                let amount_text = &cells[amount];
                let paise = parse::parse_money_paise(amount_text)
                    .ok_or_else(|| engine::parse_error(name, "Due Amount is not an amount"))?;
                let due_date = match parse::non_blank(&cells[date]) {
                    None => None,
                    Some(t) => Some(
                        parse::raw_date(&t)
                            .ok_or_else(|| engine::parse_error(name, "Due Date is not a date"))?,
                    ),
                };
                out.push(ResourceFeeDue {
                    semester: parse::parse_int(&cells[sem]).and_then(|n| u32::try_from(n).ok()),
                    institution: cells[inst].clone(),
                    particulars: cells[part].clone(),
                    amount_paise: Raw::new(amount_text.clone(), paise),
                    due_date,
                });
            }
            Ok(engine::rows_or_empty(out))
        })())
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<ResourceFeeDue>> {
    FeeDueResource::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<ResourceFeeDue>>> {
    client.fetch::<FeeDueResource>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn page(rows: &str) -> String {
        format!(
            r#"<br><table border="1"><TR class="ui-widget-header"><TD colspan='5'>FEE DUE</TD></TR>
            <TR class="ui-widget-header"><TD>Sem.</TD><TD>Institution</TD><TD>Particulars</TD>
            <TD>Due Amount</TD><TD NOWRAP>Due Date</TD></TR>
            {rows}
            <TR><TD colspan="3" align="right"><B>Total :</B></TD><TD><B> 1,111.00</B></TD></TR>
            <tr><td colspan="5"><p>Exam Fee Split-up :</p><p>Theory Rs. 100 (per course)</p></td></tr>
            </TABLE>"#
        )
    }

    const ROW: &str = r#"<TR><TD> 4</TD><TD> SASTRA</TD><TD> Tuition Fees </TD>
        <TD align="right"> 1,000.00</TD><TD>15-12-2026</TD></TR>
        <TR><TD> 4</TD><TD> STUDENTS HOME</TD><TD> Mess Fee </TD>
        <TD align="right"> 111</TD><TD></TD></TR>"#;

    #[test]
    fn parses_rows_and_skips_total() {
        let FetchResult::Fresh(rows) = parse(&page(ROW)) else {
            panic!("expected rows");
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].semester, Some(4));
        assert_eq!(rows[0].institution, "SASTRA");
        assert_eq!(rows[0].particulars, "Tuition Fees");
        assert_eq!(rows[0].amount_paise.value, 100_000);
        assert_eq!(
            rows[0].due_date.as_ref().map(|d| d.value),
            NaiveDate::from_ymd_opt(2026, 12, 15)
        );
        assert_eq!(rows[1].due_date, None);
    }

    #[test]
    fn empty_states() {
        assert_eq!(parse(&page("")), FetchResult::Empty);
        let none = r#"<table><TR class="ui-widget-header"><TD colspan='5'>No Record(s) Found</TD></TR></table>"#;
        assert_eq!(parse(none), FetchResult::Empty);
    }

    #[test]
    fn student_portal_blank_body_is_layout_changed() {
        // What the student portal serves for resource 20: no table, no empty-state text.
        let blank = "<style>td{}</style><br>\n<!--\n else if (intResourceId == 21) {\n";
        assert!(matches!(
            parse(blank),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
