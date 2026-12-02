//! Fee receipts (resource 39, sidebar "Fee Receipts"). Student portal only: the parent portal
//! answers `Dear , Please contact admin office!` ([`LayoutChanged`](swi_core::Error::LayoutChanged)).
//!
//! # Structure
//!
//! One table: title row `FEE Receipts`, header `Receipt No. | Receipt Date | Particulars |
//! Receipt Amount`, then one row per **receipt** (one payment), newest first, then a `Total :`
//! row with fewer cells (skipped). The receipt number cell has
//! `onclick="funPrintReeipt('<no>','<kind>')"`: kind `1` opens `online/onlineReceipt.jsp`, `2`
//! `online/onlinePaymentAcknowledgement.jsp` (neither is fetched). `Particulars` is the fee
//! heads of that payment run together (`Hostel Admission Fee Hostel-Lodging Fee`, sometimes
//! without a space: `Breakage Fine Apr/2030Mess Fee May/2030`); the amount is their sum, so a
//! receipt corresponds to one or more rows of the fee collections page (resource 12) with the
//! same date.
//!
//! # Markers and empty state
//!
//! The header row must be present, else `LayoutChanged`. Header without rows, or the
//! dispatcher's empty state, is [`FetchResult::Empty`].

use crate::{
    engine,
    modules::{attendance::data_rows, empty_state, Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use std::collections::HashMap;
use swi_core::{FetchResult, Raw, Result, Session};

/// Table headers (the structural markers).
pub const HEADERS: [&str; 4] = [
    "Receipt No.",
    "Receipt Date",
    "Particulars",
    "Receipt Amount",
];

/// One receipt.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FeeReceipt {
    /// The portal's receipt number (digits as printed).
    pub receipt_no: String,
    /// `Receipt Date`.
    pub date: Option<Raw<NaiveDate>>,
    /// `Particulars`: the fee heads, as printed.
    pub particulars: String,
    /// `Receipt Amount` in paise.
    pub amount_paise: Raw<i64>,
    /// Second argument of the row's `funPrintReeipt` (1 = receipt, 2 = payment
    /// acknowledgement), when present.
    pub print_kind: Option<u8>,
}

/// Page module for resource 39.
pub struct FeeReceipts;

impl Page for FeeReceipts {
    const ID: PageId = PageId::FeeReceipts;
    type Output = Vec<FeeReceipt>;

    fn parse(html: &str) -> FetchResult<Vec<FeeReceipt>> {
        engine::from_result(parse_page(html))
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<FeeReceipt>> {
    FeeReceipts::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<FeeReceipt>>> {
    client.fetch::<FeeReceipts>(session).await
}

fn parse_page(html: &str) -> Result<FetchResult<Vec<FeeReceipt>>> {
    let name = FeeReceipts::ID.name();
    let doc = parse::document(html);
    let Some(table) = parse::find_table_with_headers(&doc, &HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(name, "fee receipts table"));
    };
    // Receipt number → print kind, from the `onclick` handlers.
    let kinds: HashMap<String, u8> = table
        .select(&parse::selector("td[onclick]"))
        .filter_map(|td| print_args(td.value().attr("onclick")?))
        .collect();
    let (header, rows) = data_rows(table, &HEADERS);
    let col = |h: &str| parse::column_index(&header, h).expect("marker");
    let [c_no, c_date, c_part, c_amount] = HEADERS.map(col);
    let mut out = Vec::new();
    for row in rows {
        if row.len() != header.len() {
            continue; // `Total :` row
        }
        let Some(receipt_no) = parse::non_blank(&row[c_no]) else {
            continue;
        };
        let amount_text = parse::normalize_text(&row[c_amount]);
        let paise = parse::parse_money_paise(&amount_text)
            .ok_or_else(|| engine::parse_error(name, "receipt amount"))?;
        let date = match parse::non_blank(&row[c_date]) {
            None => None,
            Some(t) => {
                Some(parse::raw_date(&t).ok_or_else(|| engine::parse_error(name, "receipt date"))?)
            }
        };
        out.push(FeeReceipt {
            print_kind: kinds.get(&receipt_no).copied(),
            receipt_no,
            date,
            particulars: parse::normalize_text(&row[c_part]),
            amount_paise: Raw::new(amount_text, paise),
        });
    }
    Ok(engine::rows_or_empty(out))
}

/// `funPrintReeipt('123','1')` → `("123", 1)`.
fn print_args(onclick: &str) -> Option<(String, u8)> {
    let args = onclick.split_once('(')?.1.split_once(')')?.0;
    let mut parts = args
        .split(',')
        .map(|a| a.trim().trim_matches(|c| c == '\'' || c == '"'));
    let no = parts.next().filter(|s| !s.is_empty())?.to_owned();
    let kind = parts.next()?.parse().ok()?;
    Some((no, kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn page(rows: &str) -> String {
        format!(
            r#"<TABLE cellspacing="1" width="97%"><TR class="ui-widget-header"><TD colspan="4">FEE Receipts</TD></TR>
            <TR><TD class="tabletitle01">Receipt No.</TD><TD class="tabletitle01">Receipt Date</TD>
                <TD class="tabletitle01">Particulars</TD><TD class="tabletitle01">Receipt Amount</TD></TR>
            {rows}
            <TR><TD colspan="3" align="right"><font color="black"><B>Total :</B></font></TD>
                <TD align="right"><font color="black"><B> 9,99,999.00</B></font></TD></TR></TABLE>"#
        )
    }

    const ROWS: &str = r#"
        <TR><TD style="cursor:pointer" onclick="funPrintReeipt('1000001','1')"><u>1000001</u></TD>
            <TD> 05-02-2030</TD><TD align=left> Mess Fee Jan/2030</TD><TD align='right'> 1,500.50</TD></TR>
        <TR><TD style="cursor:pointer" onclick="funPrintReeipt('1000002','2')"><u>1000002</u></TD>
            <TD> 01-01-2030</TD><TD align=left> Hostel Admission Fee Hostel-Lodging Fee</TD><TD align='right'> 20,000.00</TD></TR>"#;

    #[test]
    fn parses_receipts() {
        let FetchResult::Fresh(rows) = parse(&page(ROWS)) else {
            panic!("expected Fresh");
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].receipt_no, "1000001");
        assert_eq!(
            rows[0].date.as_ref().map(|d| d.value),
            NaiveDate::from_ymd_opt(2030, 2, 5)
        );
        assert_eq!(rows[0].particulars, "Mess Fee Jan/2030");
        assert_eq!(rows[0].amount_paise.value, 150_050);
        assert_eq!(rows[0].print_kind, Some(1));
        assert_eq!(rows[1].print_kind, Some(2));
        assert_eq!(rows[1].amount_paise.value, 2_000_000);
    }

    #[test]
    fn empty_states() {
        assert_eq!(parse(&page("")), FetchResult::Empty);
        assert_eq!(
            parse("<table><tr><td colspan='4'>No Record(s) Found</td></tr></table>"),
            FetchResult::Empty
        );
    }

    #[test]
    fn layout_and_parse_errors() {
        assert!(matches!(
            parse("<br> Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
        assert!(matches!(
            parse(&page(&ROWS.replace("1,500.50", "lots"))),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
        assert!(matches!(
            parse(&page(&ROWS.replace("05-02-2030", "someday"))),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
    }

    #[test]
    fn print_args_forms() {
        assert_eq!(
            print_args("funPrintReeipt('12','1')"),
            Some(("12".into(), 1))
        );
        assert_eq!(
            print_args("funPrintReeipt( \"12\" , 2 )"),
            Some(("12".into(), 2))
        );
        assert_eq!(print_args("x()"), None);
    }
}
