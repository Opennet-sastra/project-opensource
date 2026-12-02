//! Attendance (resource 7, sidebar "Attendance"): course-wise totals and cumulative monthly
//! counts. Same layout on the student and the parent portal.
//!
//! # Structure
//!
//! Two tables on one page:
//!
//! * **COURSEWISE ATTENDANCE**: title row, then `Code | Description | Total Hrs. | Present Hrs. |
//!   Absent Hrs. | %`, one row per course, then a blank spacer row. The `%` cell is wrapped in a
//!   coloured `<font>`.
//! * **CUMULATIVE ATTENDANCE**: title row, then `Month / Year | Present | Absent | OD (Present) |
//!   OD (Absent) | Medical`, one row per month (`Jul - 2025`).
//!
//! There is no overall (all-courses) summary row on this page; totals are the app's job.
//!
//! # Markers and empty state
//!
//! Both header rows must be present, else [`LayoutChanged`](swi_core::Error::LayoutChanged).
//! Both tables without data rows, or the dispatcher's `No Record(s) Found` table
//! ([`empty_state`](super::empty_state)) instead of them, is [`FetchResult::Empty`].

use crate::{
    engine,
    modules::{empty_state, Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use swi_core::{FetchResult, Raw, Result, Session};

/// Course-wise table headers (the structural markers).
pub const COURSE_HEADERS: [&str; 6] = [
    "Code",
    "Description",
    "Total Hrs.",
    "Present Hrs.",
    "Absent Hrs.",
    "%",
];
/// Cumulative (monthly) table headers (the structural markers).
pub const MONTHLY_HEADERS: [&str; 6] = [
    "Month / Year",
    "Present",
    "Absent",
    "OD (Present)",
    "OD (Absent)",
    "Medical",
];

/// The whole attendance page.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AttendanceReport {
    /// One row per course, in portal order.
    pub courses: Vec<CourseAttendance>,
    /// One row per month, in portal order.
    pub monthly: Vec<MonthlyAttendance>,
}

/// Hours of one course.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CourseAttendance {
    /// Course code as printed (normalised, e.g. `CSE307R01`).
    pub course_code: String,
    /// [`parse::base_code`] of the code (join key).
    pub base_code: String,
    /// Course title (`Description`).
    pub title: Option<String>,
    /// Hours conducted.
    pub total_hours: Raw<u32>,
    /// Hours attended.
    pub present_hours: Raw<u32>,
    /// Hours missed.
    pub absent_hours: Raw<u32>,
    /// The portal's own (rounded) percentage; `None` when the cell is blank.
    pub percentage: Option<Raw<f64>>,
}

/// Cumulative counts of one month.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MonthlyAttendance {
    /// The month as `YYYY-MM` (raw: `Jul - 2025`).
    pub month: Raw<String>,
    /// Hours present.
    pub present: u32,
    /// Hours absent.
    pub absent: u32,
    /// On-duty hours counted as present.
    pub od_present: Option<u32>,
    /// On-duty hours counted as absent.
    pub od_absent: Option<u32>,
    /// Medical-leave hours.
    pub medical: Option<u32>,
}

/// Page module for resource 7.
pub struct Attendance;

impl Page for Attendance {
    const ID: PageId = PageId::Attendance;
    type Output = AttendanceReport;

    fn parse(html: &str) -> FetchResult<AttendanceReport> {
        engine::from_result(parse_page(html))
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<AttendanceReport> {
    Attendance::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<AttendanceReport>> {
    client.fetch::<Attendance>(session).await
}

fn parse_page(html: &str) -> Result<FetchResult<AttendanceReport>> {
    let name = Attendance::ID.name();
    let doc = parse::document(html);
    let course_table = parse::find_table_with_headers(&doc, &COURSE_HEADERS);
    let monthly_table = parse::find_table_with_headers(&doc, &MONTHLY_HEADERS);
    let (course_table, monthly_table) = match (course_table, monthly_table) {
        (Some(c), Some(m)) => (c, m),
        (None, None) if empty_state::is_no_records(&doc) => return Ok(FetchResult::Empty),
        (None, _) => return Err(engine::layout_changed(name, "course-wise attendance table")),
        (_, None) => return Err(engine::layout_changed(name, "cumulative attendance table")),
    };

    let (header, rows) = data_rows(course_table, &COURSE_HEADERS);
    let col = |h: &str| parse::column_index(&header, h).expect("header located above");
    let (c_code, c_title, c_total, c_present, c_absent, c_pct) = (
        col("Code"),
        col("Description"),
        col("Total Hrs."),
        col("Present Hrs."),
        col("Absent Hrs."),
        col("%"),
    );
    let mut courses = Vec::new();
    for row in rows {
        let Some(code) = row.get(c_code).and_then(|c| parse::non_blank(c)) else {
            continue; // spacer row
        };
        courses.push(CourseAttendance {
            course_code: parse::course_code(&code),
            base_code: parse::base_code(&code),
            title: row.get(c_title).and_then(|c| parse::non_blank(c)),
            total_hours: hours(name, &row, c_total, "total hours")?,
            present_hours: hours(name, &row, c_present, "present hours")?,
            absent_hours: hours(name, &row, c_absent, "absent hours")?,
            percentage: match row.get(c_pct).and_then(|c| parse::non_blank(c)) {
                None => None,
                Some(text) => Some(Raw::new(
                    text.clone(),
                    parse::parse_percentage(&text)
                        .ok_or_else(|| engine::parse_error(name, "attendance percentage"))?,
                )),
            },
        });
    }

    let (header, rows) = data_rows(monthly_table, &MONTHLY_HEADERS);
    let col = |h: &str| parse::column_index(&header, h).expect("header located above");
    let (m_month, m_present, m_absent, m_od_present, m_od_absent, m_med) = (
        col("Month / Year"),
        col("Present"),
        col("Absent"),
        col("OD (Present)"),
        col("OD (Absent)"),
        col("Medical"),
    );
    let mut monthly = Vec::new();
    for row in rows {
        let Some(text) = row.get(m_month).and_then(|c| parse::non_blank(c)) else {
            continue;
        };
        let month = parse_month(&text).ok_or_else(|| engine::parse_error(name, "month / year"))?;
        monthly.push(MonthlyAttendance {
            month: Raw::new(text, month),
            present: hours(name, &row, m_present, "monthly present")?.value,
            absent: hours(name, &row, m_absent, "monthly absent")?.value,
            od_present: optional_hours(name, &row, m_od_present, "OD present")?,
            od_absent: optional_hours(name, &row, m_od_absent, "OD absent")?,
            medical: optional_hours(name, &row, m_med, "medical")?,
        });
    }

    Ok(if courses.is_empty() && monthly.is_empty() {
        FetchResult::Empty
    } else {
        FetchResult::Fresh(AttendanceReport { courses, monthly })
    })
}

/// The header row of `table` and the rows after it.
pub(crate) fn data_rows(
    table: parse::Element<'_>,
    headers: &[&str],
) -> (Vec<String>, Vec<Vec<String>>) {
    let mut rows = parse::table_rows(table);
    let at = parse::header_row_index(&rows, headers).expect("table found by these headers");
    let data = rows.split_off(at + 1);
    let header = rows.pop().expect("header row exists");
    (header, data)
}

/// A required whole number of hours.
fn hours(page: &str, row: &[String], col: usize, field: &str) -> Result<Raw<u32>> {
    let text = row.get(col).map_or("", String::as_str);
    parse_hours(text)
        .map(|v| Raw::new(parse::normalize_text(text), v))
        .ok_or_else(|| engine::parse_error(page, field))
}

/// An optional whole number of hours (blank is `None`, garbage is an error).
fn optional_hours(page: &str, row: &[String], col: usize, field: &str) -> Result<Option<u32>> {
    match row.get(col).and_then(|c| parse::non_blank(c)) {
        None => Ok(None),
        Some(text) => parse_hours(&text)
            .map(Some)
            .ok_or_else(|| engine::parse_error(page, field)),
    }
}

fn parse_hours(text: &str) -> Option<u32> {
    parse::parse_int(text).and_then(|v| u32::try_from(v).ok())
}

/// `Jul - 2025` (also `Jul-2025`, `July 2025`, `07/2025`) → `2025-07`.
pub fn parse_month(text: &str) -> Option<String> {
    let t = parse::normalize_text(text);
    let compact: String = t
        .chars()
        .map(|c| if matches!(c, '/' | ' ') { '-' } else { c })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    ["%d-%b-%Y", "%d-%B-%Y", "%d-%m-%Y"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(&format!("01-{compact}"), f).ok())
        .map(|d| d.format("%Y-%m").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn page(course_rows: &str, month_rows: &str) -> String {
        format!(
            r#"<html><body><br>
            <table><TR><TD colspan='6' class="ui-widget-header">COURSEWISE ATTENDANCE</TD></TR>
            <TR class="ui-widget-header"><TD>Code</TD><TD>Description</TD><TD>Total Hrs.</TD>
              <TD>Present Hrs.</TD><TD>Absent Hrs.</TD><TD>%</TD></TR>
            {course_rows}
            <tr><td colspan="6">&nbsp;</td></tr></table><br><br>
            <table><TR class="ui-widget-header"><TD colspan='6'>CUMULATIVE ATTENDANCE</TD></TR>
            <TR class="ui-widget-header"><TD>Month / Year</TD><TD>Present</TD><TD>Absent</TD>
              <TD nowrap>OD (Present) </TD><TD>OD (Absent) </TD><TD>Medical</TD></TR>
            {month_rows}
            </TABLE>
            <!-- else if (intResourceId == 8) {{ %>"#
        )
    }

    const COURSE: &str = r#"<TR><TD class="tablecontent1"> XYZ101</TD><TD class="tablecontent1"> SAMPLE COURSE</TD>
        <TD class="tablecontent1"> 40</TD><TD class="tablecontent1"> 36</TD><TD class="tablecontent1"> 4</TD>
        <TD class="tablecontent1" style="background-color:green"><font style="color:white"> 90</font></TD></TR>
        <TR><TD> XYZ202R01</TD><TD> OTHER COURSE &amp; LAB</TD><TD> 20</TD><TD> 15</TD><TD> 5</TD>
        <TD><font> 75.5</font></TD></TR>"#;
    const MONTH: &str = r#"<TR><TD class="tablecontent1"> Jul - 2030</TD><TD> 60</TD><TD> 6</TD><TD> 2</TD><TD> 0</TD><TD> 1</TD></TR>
        <TR><TD> Aug - 2030</TD><TD> 70</TD><TD> 0</TD><TD> 0</TD><TD> </TD><TD> 0</TD></TR>"#;

    #[test]
    fn parses_both_tables() {
        let FetchResult::Fresh(report) = parse(&page(COURSE, MONTH)) else {
            panic!("expected Fresh");
        };
        assert_eq!(report.courses.len(), 2);
        let c = &report.courses[0];
        assert_eq!(c.course_code, "XYZ101");
        assert_eq!(c.title.as_deref(), Some("SAMPLE COURSE"));
        assert_eq!(
            (
                c.total_hours.value,
                c.present_hours.value,
                c.absent_hours.value
            ),
            (40, 36, 4)
        );
        assert_eq!(c.percentage, Some(Raw::new("90", 90.0)));
        let c = &report.courses[1];
        assert_eq!(
            (c.course_code.as_str(), c.base_code.as_str()),
            ("XYZ202R01", "XYZ202")
        );
        assert_eq!(c.title.as_deref(), Some("OTHER COURSE & LAB"));
        assert_eq!(c.percentage.as_ref().map(|p| p.value), Some(75.5));

        assert_eq!(report.monthly.len(), 2);
        let m = &report.monthly[0];
        assert_eq!(m.month, Raw::new("Jul - 2030", "2030-07".to_owned()));
        assert_eq!(
            (m.present, m.absent, m.od_present, m.od_absent, m.medical),
            (60, 6, Some(2), Some(0), Some(1))
        );
        assert_eq!(report.monthly[1].od_absent, None);
    }

    #[test]
    fn tables_without_rows_are_empty() {
        assert_eq!(parse(&page("", "")), FetchResult::Empty);
        let only_months = parse(&page("", MONTH));
        assert!(matches!(only_months, FetchResult::Fresh(r) if r.courses.is_empty()));
    }

    #[test]
    fn dispatcher_empty_state_is_empty() {
        let html = "<br><table><TR class='ui-widget-header'><TD colspan='5'>No Record(s) Found</TD></TR></table>";
        assert_eq!(parse(html), FetchResult::Empty);
    }

    #[test]
    fn missing_markers_are_layout_changed() {
        let r = parse("<br> Dear , Please contact admin office!");
        assert!(matches!(
            r,
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
        let half = page(COURSE, MONTH).replace("OD (Absent)", "OD Absent");
        assert!(matches!(
            parse(&half),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }

    #[test]
    fn garbage_numbers_are_parse_errors() {
        let bad = COURSE.replace(" 36<", " x<");
        assert!(matches!(
            parse(&page(&bad, MONTH)),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
    }

    #[test]
    fn months() {
        assert_eq!(parse_month("Jul - 2030").as_deref(), Some("2030-07"));
        assert_eq!(parse_month("September 2030").as_deref(), Some("2030-09"));
        assert_eq!(parse_month("Dec-2030").as_deref(), Some("2030-12"));
        assert_eq!(parse_month("07/2030").as_deref(), Some("2030-07"));
        assert_eq!(parse_month("Total"), None);
    }
}
