//! Room details (resource 3, sidebar "Room Details"): the student's hostel allocation. Same
//! layout on the student and the parent portal.
//!
//! # Structure
//!
//! One table: title row `STUDENTS HOME DETAILS`, then `Home Name | Room No. | Date of Allocate |
//! Mess Name`, then one row per allocation (one seen; `DD-MM-YYYY` date).
//!
//! # Markers and empty state
//!
//! The header row must be present, else [`LayoutChanged`](swi_core::Error::LayoutChanged). The
//! header without data rows, or the dispatcher's `No Record(s) Found` table
//! ([`empty_state`](super::empty_state)), is [`FetchResult::Empty`]: no allocation. That is
//! **not** proof of being a day scholar (a hosteler between allocations looks the same, and no
//! page says "day scholar"), so the residence is only derived as *hosteler* from a row.

use crate::{
    engine,
    modules::{attendance::data_rows, empty_state, Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use swi_core::{FetchResult, Raw, Result, Session};

/// Table headers (the structural markers).
pub const HEADERS: [&str; 4] = ["Home Name", "Room No.", "Date of Allocate", "Mess Name"];

/// One hostel allocation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HostelAllocation {
    /// Hostel (block) name (`Home Name`).
    pub hostel_name: Option<String>,
    /// Room number as printed.
    pub room_no: Option<String>,
    /// Allocation date (`Date of Allocate`).
    pub allocated_on: Option<Raw<NaiveDate>>,
    /// Mess the student eats at.
    pub mess_name: Option<String>,
}

/// Page module for resource 3.
pub struct Hostel;

impl Page for Hostel {
    const ID: PageId = PageId::Hostel;
    type Output = Vec<HostelAllocation>;

    fn parse(html: &str) -> FetchResult<Vec<HostelAllocation>> {
        engine::from_result(parse_page(html))
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<HostelAllocation>> {
    Hostel::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<HostelAllocation>>> {
    client.fetch::<Hostel>(session).await
}

fn parse_page(html: &str) -> Result<FetchResult<Vec<HostelAllocation>>> {
    let name = Hostel::ID.name();
    let doc = parse::document(html);
    let Some(table) = parse::find_table_with_headers(&doc, &HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(name, "home details table"));
    };
    let (header, rows) = data_rows(table, &HEADERS);
    let col = |h: &str| parse::column_index(&header, h).expect("marker");
    let (c_home, c_room, c_date, c_mess) = (
        col("Home Name"),
        col("Room No."),
        col("Date of Allocate"),
        col("Mess Name"),
    );
    let mut out = Vec::new();
    for row in rows {
        let cell = |i: usize| row.get(i).and_then(|c| parse::non_blank(c));
        let allocated_on = match cell(c_date) {
            None => None,
            Some(t) => Some(
                parse::raw_date(&t).ok_or_else(|| engine::parse_error(name, "date of allocate"))?,
            ),
        };
        let allocation = HostelAllocation {
            hostel_name: cell(c_home),
            room_no: cell(c_room),
            allocated_on,
            mess_name: cell(c_mess),
        };
        if allocation.hostel_name.is_some() || allocation.room_no.is_some() {
            out.push(allocation);
        }
    }
    Ok(engine::rows_or_empty(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn page(rows: &str) -> String {
        format!(
            r#"<br><table><tr class="ui-widget-header"><td colspan="4">STUDENTS HOME DETAILS<br></td></tr>
            <TR class="ui-widget-header"><TD>Home Name</TD><TD>Room No.</TD><TD>Date of Allocate</TD><TD>Mess Name</TD></TR>
            {rows}</table><!-- else if (intResourceId == 4) {{ %>"#
        )
    }

    #[test]
    fn parses_allocation() {
        let html = page(
            r#"<TR><TD class="tablecontent2"> Sample Block -1</TD><TD class="tablecontent2"> Z 101</TD>
               <TD class="tablecontent2"> 01-07-2030</TD><TD class="tablecontent2"> SAMPLE MESS</TD></TR>"#,
        );
        let FetchResult::Fresh(rows) = parse(&html) else {
            panic!("expected Fresh");
        };
        assert_eq!(
            rows,
            vec![HostelAllocation {
                hostel_name: Some("Sample Block -1".into()),
                room_no: Some("Z 101".into()),
                allocated_on: Some(Raw::new(
                    "01-07-2030",
                    NaiveDate::from_ymd_opt(2030, 7, 1).unwrap()
                )),
                mess_name: Some("SAMPLE MESS".into()),
            }]
        );
    }

    #[test]
    fn empty_states() {
        assert_eq!(parse(&page("")), FetchResult::Empty);
        assert_eq!(
            parse("<table><TR class='ui-widget-header'><TD colspan='4'>No Record(s) Found</TD></TR></table>"),
            FetchResult::Empty
        );
    }

    #[test]
    fn layout_changed_without_markers() {
        assert!(matches!(
            parse("<br> Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
