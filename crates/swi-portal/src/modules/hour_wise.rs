//! Hour-wise attendance (`academy/studentHourWiseAttendance.jsp`, sidebar "Hour Wise
//! Attendance"): the full date × period grid. Same layout on the student and the parent portal
//! (the parent page only adds dashboard scripts and moves the disclaimer).
//!
//! # Structure
//!
//! * Title cell `HOUR WISE ATTENDANCE`.
//! * Grid table: header row `Attendance Date | 1 | 2 | ... | 8`, then one row per working day,
//!   newest first. The date cell reads `28-Oct-2030` (parent) or `28-Oct-2030 Wednesday`
//!   (student; the weekday is also in a `title` attribute). Each period cell holds a status
//!   symbol, or is blank (nbsp) when no class was held / nothing is marked.
//! * Legend: `A`-Absent, `P`-Present. Only `P` and `A` were seen; anything else (the summary
//!   also counts `CL`, `ML`, `OD`, `DA`, `LA` hours) is kept as its raw symbol.
//! * Summary values live in hidden inputs inside the grid table (`hdnWorkingDays`,
//!   `hdnHrsPresent`, `hdnHrsAbsent`, `hdnCL`, `hdnML`, `hdnOD`, `hdnDA`, `hdnLA`,
//!   `hdnHrsOverAllAbsent`, `hdnPresentPercentage`); the visible summary table (`No. Hours
//!   Present`, ...) is empty in the HTML and filled from them by script, so the inputs are read.
//!
//! # Markers and empty state
//!
//! The grid header row (`Attendance Date` followed by period numbers) must be present, else
//! [`LayoutChanged`](swi_core::Error::LayoutChanged). A grid with no marked hour, or the
//! dispatcher's `No Record(s) Found` table, is [`FetchResult::Empty`].

use crate::{
    engine,
    modules::{empty_state, Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use swi_core::{FetchResult, Raw, Result, Session};

/// First header cell of the grid (structural marker).
pub const DATE_HEADER: &str = "Attendance Date";

/// What a period cell's symbol means. The raw symbol is always kept in [`HourMark::raw`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HourStatus {
    /// `P`.
    Present,
    /// `A`.
    Absent,
    /// `OD` (on duty).
    OnDuty,
    /// `ML` (medical leave).
    MedicalLeave,
    /// `CL` (casual leave).
    CasualLeave,
    /// Any other symbol (e.g. `DA`, `LA`, whose meaning the page does not state).
    Other,
}

impl HourStatus {
    /// Classify a normalised, upper-cased symbol.
    pub fn from_symbol(symbol: &str) -> Self {
        match symbol {
            "P" => Self::Present,
            "A" | "AB" => Self::Absent,
            "OD" => Self::OnDuty,
            "ML" => Self::MedicalLeave,
            "CL" => Self::CasualLeave,
            _ => Self::Other,
        }
    }
}

/// One marked hour.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HourMark {
    /// Period number from the header row (1-based).
    pub period: u8,
    /// Classified status.
    pub status: HourStatus,
    /// The symbol as printed, normalised and upper-cased (`P`, `A`, ...).
    pub raw: String,
}

/// One working day of the grid. Blank periods are left out.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HourWiseDay {
    /// The day (`28-Oct-2030` style; a trailing weekday is dropped from the parse, kept in `raw`).
    pub date: Raw<NaiveDate>,
    /// Marked hours, in period order.
    pub hours: Vec<HourMark>,
}

/// The page's summary values (hidden inputs). Each is `None` when its input is missing.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct HourWiseSummary {
    /// `hdnWorkingDays`.
    pub working_days: Option<u32>,
    /// `hdnHrsPresent` ("No. Hours Present").
    pub hours_present: Option<u32>,
    /// `hdnHrsAbsent` (shown as "No. Hours Leave" by the page script).
    pub hours_absent: Option<u32>,
    /// `hdnHrsOverAllAbsent` ("No. Hours Absent (including Leave)").
    pub hours_absent_overall: Option<u32>,
    /// `hdnCL`.
    pub casual_leave: Option<u32>,
    /// `hdnML`.
    pub medical_leave: Option<u32>,
    /// `hdnOD`.
    pub on_duty: Option<u32>,
    /// `hdnDA`.
    pub da: Option<u32>,
    /// `hdnLA`.
    pub la: Option<u32>,
    /// `hdnPresentPercentage`.
    pub present_percentage: Option<f64>,
}

/// The parsed page.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HourWiseReport {
    /// Days in page order (newest first on the real page).
    pub days: Vec<HourWiseDay>,
    /// Summary values.
    pub summary: HourWiseSummary,
}

impl HourWiseReport {
    /// Every marked hour as `(date, mark)`.
    pub fn marks(&self) -> impl Iterator<Item = (NaiveDate, &HourMark)> {
        self.days
            .iter()
            .flat_map(|d| d.hours.iter().map(move |h| (d.date.value, h)))
    }
}

/// Page module for the hour-wise attendance page.
pub struct HourWiseAttendance;

impl Page for HourWiseAttendance {
    const ID: PageId = PageId::HourWiseAttendance;
    type Output = HourWiseReport;

    fn parse(html: &str) -> FetchResult<HourWiseReport> {
        engine::from_result(parse_page(html))
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<HourWiseReport> {
    HourWiseAttendance::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<HourWiseReport>> {
    client.fetch::<HourWiseAttendance>(session).await
}

fn parse_page(html: &str) -> Result<FetchResult<HourWiseReport>> {
    let name = HourWiseAttendance::ID.name();
    let doc = parse::document(html);
    let Some(table) = parse::find_table_with_headers(&doc, &[DATE_HEADER]) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(name, "hour-wise grid"));
    };
    let rows = parse::table_rows(table);
    let at = parse::header_row_index(&rows, &[DATE_HEADER]).expect("table found by header");
    let header = &rows[at];
    let c_date = parse::column_index(header, DATE_HEADER).expect("marker");
    // Period number of each column after the date column.
    let mut periods: Vec<(usize, u8)> = Vec::new();
    for (i, text) in header.iter().enumerate().skip(c_date + 1) {
        let period = parse::parse_int(text)
            .and_then(|p| u8::try_from(p).ok())
            .filter(|p| (1..=12).contains(p))
            .ok_or_else(|| engine::layout_changed(name, "period number in grid header"))?;
        periods.push((i, period));
    }
    if periods.is_empty() {
        return Err(engine::layout_changed(name, "grid has no period columns"));
    }

    let mut days = Vec::new();
    for row in &rows[at + 1..] {
        let Some(date_text) = row.get(c_date).and_then(|c| parse::non_blank(c)) else {
            continue;
        };
        let first = date_text.split_whitespace().next().unwrap_or_default();
        let date =
            parse::parse_date(first).ok_or_else(|| engine::parse_error(name, "attendance date"))?;
        let hours = periods
            .iter()
            .filter_map(|&(i, period)| {
                let raw = parse::non_blank(row.get(i)?)?.to_ascii_uppercase();
                Some(HourMark {
                    period,
                    status: HourStatus::from_symbol(&raw),
                    raw,
                })
            })
            .collect();
        days.push(HourWiseDay {
            date: Raw::new(date_text, date),
            hours,
        });
    }

    let summary = summary(&doc, name)?;
    if days.iter().all(|d| d.hours.is_empty()) {
        return Ok(FetchResult::Empty);
    }
    Ok(FetchResult::Fresh(HourWiseReport { days, summary }))
}

fn hidden_value(doc: &parse::Document, id: &str) -> Option<String> {
    parse::select_first(doc, &format!("input#{id}"))
        .and_then(|e| e.value().attr("value"))
        .and_then(parse::non_blank)
}

fn summary(doc: &parse::Document, page: &str) -> Result<HourWiseSummary> {
    let count = |id: &str| -> Result<Option<u32>> {
        match hidden_value(doc, id) {
            None => Ok(None),
            Some(t) => parse::parse_int(&t)
                .and_then(|v| u32::try_from(v).ok())
                .map(Some)
                .ok_or_else(|| engine::parse_error(page, id)),
        }
    };
    Ok(HourWiseSummary {
        working_days: count("hdnWorkingDays")?,
        hours_present: count("hdnHrsPresent")?,
        hours_absent: count("hdnHrsAbsent")?,
        hours_absent_overall: count("hdnHrsOverAllAbsent")?,
        casual_leave: count("hdnCL")?,
        medical_leave: count("hdnML")?,
        on_duty: count("hdnOD")?,
        da: count("hdnDA")?,
        la: count("hdnLA")?,
        present_percentage: match hidden_value(doc, "hdnPresentPercentage") {
            None => None,
            Some(t) => Some(
                parse::parse_percentage(&t)
                    .ok_or_else(|| engine::parse_error(page, "hdnPresentPercentage"))?,
            ),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn page(rows: &str) -> String {
        format!(
            r#"<html><body><TABLE width="70%"><TR><TD colspan="2" class="header">HOUR WISE ATTENDANCE</TD></TR>
            <tr><TD valign="top"><TABLE name="table1">
              <tr><td class='subheader'>Attendance Date</td><td>1</td><td>2</td><td>3</td><td>4</td></tr>
              {rows}
              <input type="hidden" id="hdnWorkingDays" value="2">
              <input type="hidden" id="hdnHrsPresent" value="4">
              <input type="hidden" id="hdnHrsAbsent" value="1">
              <input type="hidden" id="hdnOD" value="0">
              <input type="hidden" id="hdnHrsOverAllAbsent" value="2">
              <input type="hidden" id="hdnPresentPercentage" value="66.67">
            </table></TD>
            <TD><TABLE><TR><TD nowrap>No. Hours Present</TD><TD id="td_2"></TD></TR></TABLE></TD></tr></TABLE></body></html>"#
        )
    }

    const ROWS: &str = r"
        <tr><td class='subheader' title='Monday'>04-Feb-2030&nbsp;Monday </td>
          <td style=background-color:green; class='subheader1'>P</td><td>A</td>
          <td style=background-color:lightblue;>&nbsp;</td><td>od</td></tr>
        <tr><td class='subheader' title='Friday'>01-Feb-2030</td>
          <td>P</td><td>P</td><td>DA</td><td>&nbsp;</td></tr>";

    #[test]
    fn parses_grid_and_summary() {
        let FetchResult::Fresh(r) = parse(&page(ROWS)) else {
            panic!("expected Fresh");
        };
        assert_eq!(r.days.len(), 2);
        let d0 = &r.days[0];
        assert_eq!(d0.date.value, NaiveDate::from_ymd_opt(2030, 2, 4).unwrap());
        assert_eq!(d0.date.raw, "04-Feb-2030 Monday");
        let got: Vec<_> = d0
            .hours
            .iter()
            .map(|h| (h.period, h.status, h.raw.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                (1, HourStatus::Present, "P"),
                (2, HourStatus::Absent, "A"),
                (4, HourStatus::OnDuty, "OD"),
            ]
        );
        assert_eq!(r.days[1].hours[2].status, HourStatus::Other);
        assert_eq!(r.days[1].hours[2].raw, "DA");
        assert_eq!(r.marks().count(), 6);
        assert_eq!(r.summary.working_days, Some(2));
        assert_eq!(r.summary.hours_present, Some(4));
        assert_eq!(r.summary.hours_absent_overall, Some(2));
        assert_eq!(r.summary.casual_leave, None);
        assert_eq!(r.summary.present_percentage, Some(66.67));
    }

    #[test]
    fn empty_states() {
        assert_eq!(parse(&page("")), FetchResult::Empty);
        let blank =
            r"<tr><td>04-Feb-2030</td><td>&nbsp;</td><td></td><td> </td><td>&nbsp;</td></tr>";
        assert_eq!(parse(&page(blank)), FetchResult::Empty);
        assert_eq!(
            parse("<table><tr><td>No Record(s) Found</td></tr></table>"),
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
        let bad_header = page(ROWS).replace("<td>4</td>", "<td>Four</td>");
        assert!(matches!(
            parse(&bad_header),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
        let bad_date = page(&ROWS.replace("01-Feb-2030", "someday"));
        assert!(matches!(
            parse(&bad_date),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
        let bad_sum = page(ROWS).replace(r#"value="4""#, r#"value="four""#);
        assert!(matches!(
            parse(&bad_sum),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
    }
}
