//! Weekly timetable (`academy/frmStudentTimetable.jsp`).
//!
//! Structure (form `#frmStudentTimetable`, title cell `TIMETABLE`):
//!
//! * grid `table#courseDetails`: row 1 is a blank `rowspan=2` cell then period numbers `1..11`;
//!   row 2 the bell schedule (`08:45-09:45`, ... in **12-hour clock without AM/PM**, so
//!   `01:00-02:00` is 13:00-14:00 and the last period `07:30-08:30` is 19:30-20:30); then one row per day (`Mon`..`Sat`) with one cell per
//!   period, `CODE-SECTION` (`ABC101-G`) or empty;
//! * course table with headers `Code | Description | Section | Faculty | Venue`.

use crate::{
    engine,
    modules::{
        tables::{self, cell},
        Page, PageId,
    },
    parse, PortalClient,
};
use chrono::{NaiveTime, Timelike};
use swi_core::{FetchResult, Result, Session};

/// The whole timetable page.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Timetable {
    /// Bell schedule from the grid header (may be empty if the row is missing).
    pub periods: Vec<Period>,
    /// Occupied grid cells. Empty periods are not listed.
    pub slots: Vec<Slot>,
    /// Course details table.
    pub courses: Vec<TimetableCourse>,
}

/// One period of the bell schedule.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Period {
    /// Period number (1-based).
    pub period_no: u8,
    /// Raw header text, e.g. `01:00-02:00`.
    pub raw: String,
    /// Start, 24-hour clock.
    pub start: Option<NaiveTime>,
    /// End, 24-hour clock.
    pub end: Option<NaiveTime>,
}

/// One occupied cell of the grid.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Slot {
    /// 1 = Monday .. 7 = Sunday.
    pub day_of_week: u8,
    /// Period number.
    pub period_no: u8,
    /// Exact course code (`ABC405R02`).
    pub code: String,
    /// Code without revision suffix.
    pub base_code: String,
    /// Section after the last `-` (`G`), when present.
    pub section: Option<String>,
    /// The cell text as shown (`ABC405R02-G`).
    pub raw: String,
}

/// One row of the course details table.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TimetableCourse {
    /// Exact course code.
    pub code: String,
    /// Code without revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// Section.
    pub section: Option<String>,
    /// Faculty name as shown (`Surname, Initial`).
    pub faculty: Option<String>,
    /// Venue as shown (`R101, BLOCK`).
    pub venue: Option<String>,
}

/// The timetable page. See the [module docs](self).
pub struct TimetablePage;

impl Page for TimetablePage {
    const ID: PageId = PageId::Timetable;
    type Output = Timetable;

    fn parse(html: &str) -> FetchResult<Timetable> {
        engine::from_result(parse_timetable(html))
    }
}

const COURSE_HEADERS: &[&str] = &["Code", "Description", "Section", "Faculty", "Venue"];

fn parse_timetable(html: &str) -> Result<FetchResult<Timetable>> {
    let page = TimetablePage::ID.name();
    engine::require_markers(page, html, &["TIMETABLE", "courseDetails"])?;
    let doc = parse::document(html);
    let grid = engine::require_selector(page, &doc, "table#courseDetails")?;
    let rows = parse::table_rows(grid);

    // Header: the first row with at least two numeric cells gives the period numbers.
    let header_at = rows
        .iter()
        .position(|r| r.iter().filter(|c| c.parse::<u8>().is_ok()).count() >= 2)
        .ok_or_else(|| engine::layout_changed(page, "period number row"))?;
    let period_numbers: Vec<u8> = rows[header_at]
        .iter()
        .filter_map(|c| c.parse::<u8>().ok())
        .collect();

    let mut periods = Vec::new();
    let mut slots = Vec::new();
    for row in &rows[header_at + 1..] {
        if let Some(day) = row.first().and_then(|d| day_of_week(d)) {
            for (i, text) in row.iter().skip(1).enumerate() {
                let Some(&period_no) = period_numbers.get(i) else {
                    break;
                };
                slots.extend(slot_cells(day, period_no, text));
            }
        } else if periods.is_empty() && row.iter().any(|c| parse::parse_time_range(c).is_some()) {
            // Bell schedule row (the blank first cell is spanned from row 1, so cells align).
            let mut last = None;
            for (text, &period_no) in row.iter().zip(&period_numbers) {
                let range = parse::parse_time_range(text).map(|(s, e)| {
                    let s = after(s, &mut last);
                    (s, after(e, &mut last))
                });
                periods.push(Period {
                    period_no,
                    raw: text.clone(),
                    start: range.map(|r| r.0),
                    end: range.map(|r| r.1),
                });
            }
        }
    }

    let courses = tables::header_table(&doc, COURSE_HEADERS).map_or_else(Vec::new, |t| {
        let (code_i, title_i, section_i, faculty_i, venue_i) = (
            t.col("Code").unwrap_or(0),
            t.col("Description"),
            t.col("Section"),
            t.col("Faculty"),
            t.col("Venue"),
        );
        t.rows
            .iter()
            .filter_map(|row| {
                let code = parse::course_code(cell(row, code_i));
                (!code.is_empty()).then(|| TimetableCourse {
                    base_code: parse::base_code(&code),
                    title: tables::opt_cell(row, title_i),
                    section: tables::opt_cell(row, section_i),
                    faculty: tables::opt_cell(row, faculty_i),
                    venue: tables::opt_cell(row, venue_i),
                    code,
                })
            })
            .collect::<Vec<_>>()
    });

    if slots.is_empty() && courses.is_empty() {
        return Ok(FetchResult::Empty);
    }
    Ok(FetchResult::Fresh(Timetable {
        periods,
        slots,
        courses,
    }))
}

/// `Mon`/`Monday` .. `Sun` → 1..=7.
fn day_of_week(text: &str) -> Option<u8> {
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let t = parse::normalize_text(text).to_ascii_lowercase();
    let prefix = t.get(..3)?;
    DAYS.iter()
        .position(|d| *d == prefix)
        .and_then(|i| u8::try_from(i + 1).ok())
}

/// The portal writes the bell schedule in 12-hour clock without AM/PM (`12:00-01:00`,
/// `07:30-08:30` in the evening). The schedule only moves forward through the day, so a time
/// earlier than the previous one is moved 12 hours on.
fn after(t: NaiveTime, last: &mut Option<NaiveTime>) -> NaiveTime {
    let t = match *last {
        Some(prev) if t < prev && t.hour() < 12 => t.with_hour(t.hour() + 12).unwrap_or(t),
        _ => t,
    };
    *last = Some(t);
    t
}

/// A grid cell can hold one `CODE-SECTION` entry or, defensively, several separated by `/`,
/// `,` or spaces.
fn slot_cells(day: u8, period_no: u8, text: &str) -> Vec<Slot> {
    let raw = parse::normalize_text(text);
    raw.split(['/', ',', ' '])
        .filter(|p| !p.is_empty())
        .filter_map(|part| {
            let (code, section) = match part.rsplit_once('-') {
                Some((c, s)) if !c.is_empty() && s.len() <= 3 && !s.is_empty() => {
                    (c, Some(s.to_owned()))
                }
                _ => (part, None),
            };
            let code = parse::course_code(code);
            (!code.is_empty()).then(|| Slot {
                day_of_week: day,
                period_no,
                base_code: parse::base_code(&code),
                code,
                section,
                raw: raw.clone(),
            })
        })
        .collect()
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Timetable> {
    TimetablePage::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(client: &PortalClient, session: &Session) -> Result<FetchResult<Timetable>> {
    client.fetch::<TimetablePage>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn page(grid_rows: &str, course_rows: &str) -> String {
        format!(
            r#"<html><body><form id='frmStudentTimetable'><table><tr><td class='tabletitle02'>TIMETABLE</td></tr>
            <tr><td><table id="courseDetails">
              <TR><TD rowspan="2">&nbsp;</TD><TD>1</TD><TD>2</TD><TD>3</TD></TR>
              <TR><TD>08:45-09:45</TD><TD>12:00-01:00</TD><TD>07:30-08:30</TD></TR>
              {grid_rows}
            </table></td></tr>
            <TR><TD><TABLE><TR><TD>Code</TD><TD>Description</TD><TD>Section</TD><TD>Faculty</TD><TD>Venue</TD></TR>
              {course_rows}
            </TABLE></TD></TR></table></form></body></html>"#
        )
    }

    #[test]
    fn parses_grid_bell_schedule_and_courses() {
        let html = page(
            "<TR><TD><b>Mon</b></TD><TD>ABC101R02-G</TD><TD></TD><TD>XYZ202-G</TD></TR>
             <TR><TD><b>Tue</b></TD><TD></TD><TD>XYZ202-G</TD><TD></TD></TR>",
            "<TR><TD>ABC101R02</TD><TD>SAMPLE ONE</TD><TD>G</TD><TD>Teacher, A</TD><TD>R101,&nbsp;BLOCK</TD></TR>",
        );
        let FetchResult::Fresh(tt) = TimetablePage::parse(&html) else {
            panic!("expected data")
        };
        assert_eq!(tt.periods.len(), 3);
        assert_eq!(tt.periods[0].start, NaiveTime::from_hms_opt(8, 45, 0));
        assert_eq!(tt.periods[1].start, NaiveTime::from_hms_opt(12, 0, 0));
        assert_eq!(tt.periods[1].end, NaiveTime::from_hms_opt(13, 0, 0));
        assert_eq!(tt.periods[2].start, NaiveTime::from_hms_opt(19, 30, 0));
        assert_eq!(tt.periods[2].end, NaiveTime::from_hms_opt(20, 30, 0));
        assert_eq!(tt.slots.len(), 3);
        assert_eq!(
            tt.slots[0],
            Slot {
                day_of_week: 1,
                period_no: 1,
                code: "ABC101R02".into(),
                base_code: "ABC101".into(),
                section: Some("G".into()),
                raw: "ABC101R02-G".into(),
            }
        );
        assert_eq!((tt.slots[1].day_of_week, tt.slots[1].period_no), (1, 3));
        assert_eq!((tt.slots[2].day_of_week, tt.slots[2].period_no), (2, 2));
        assert_eq!(tt.courses.len(), 1);
        assert_eq!(tt.courses[0].faculty.as_deref(), Some("Teacher, A"));
        assert_eq!(tt.courses[0].venue.as_deref(), Some("R101, BLOCK"));
    }

    #[test]
    fn blank_grid_is_empty() {
        let html = page("<TR><TD>Mon</TD><TD></TD><TD></TD><TD></TD></TR>", "");
        assert_eq!(TimetablePage::parse(&html), FetchResult::Empty);
    }

    #[test]
    fn missing_grid_is_layout_changed() {
        assert!(matches!(
            TimetablePage::parse("<p>TIMETABLE</p>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
