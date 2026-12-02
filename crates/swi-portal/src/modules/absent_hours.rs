//! Absent details (resource 25, sidebar "Absent Details" under Attendance): every hour the
//! student was marked absent. Same layout on the student and the parent portal.
//!
//! # Granularity
//!
//! One row per **absent hour**: date, course, and the period number (`Absent Hour`, 1-8 seen).
//! Present hours are not listed, so this is an absence log; the full grid is
//! [`hour_wise`](super::hour_wise), which has no course codes (this page adds them).
//! Correlating with the timetable is the app's job.
//!
//! # Structure
//!
//! One table: title row `ABSENT DETAILS`, then `Sl.No | Absent Date | Course Code | Description |
//! Absent Hour`, then one row per absent hour (`DD-MM-YYYY` dates).
//!
//! # Markers and empty state
//!
//! The header row must be present, else [`LayoutChanged`](swi_core::Error::LayoutChanged). The
//! header without data rows, or the dispatcher's `No Record(s) Found` table
//! ([`empty_state`](super::empty_state)), is [`FetchResult::Empty`].

use crate::{
    engine,
    modules::{attendance::data_rows, empty_state, Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use swi_core::{FetchResult, Raw, Result, Session};

/// Table headers (the structural markers).
pub const HEADERS: [&str; 4] = ["Absent Date", "Course Code", "Description", "Absent Hour"];

/// One absent hour.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AbsentHour {
    /// The portal's running number (`Sl.No`), if shown.
    pub serial: Option<u32>,
    /// Day of the absence.
    pub date: Raw<NaiveDate>,
    /// Course code as printed (normalised).
    pub course_code: String,
    /// [`parse::base_code`] of the code (join key).
    pub base_code: String,
    /// Course title (`Description`).
    pub title: Option<String>,
    /// Period (hour) number of the day, 1-based.
    pub hour: Raw<u8>,
}

/// Page module for resource 25.
pub struct AbsentHours;

impl Page for AbsentHours {
    const ID: PageId = PageId::AbsentHours;
    type Output = Vec<AbsentHour>;

    fn parse(html: &str) -> FetchResult<Vec<AbsentHour>> {
        engine::from_result(parse_page(html))
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<AbsentHour>> {
    AbsentHours::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<AbsentHour>>> {
    client.fetch::<AbsentHours>(session).await
}

fn parse_page(html: &str) -> Result<FetchResult<Vec<AbsentHour>>> {
    let name = AbsentHours::ID.name();
    let doc = parse::document(html);
    let Some(table) = parse::find_table_with_headers(&doc, &HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(name, "absent details table"));
    };
    let (header, rows) = data_rows(table, &HEADERS);
    let col = |h: &str| parse::column_index(&header, h);
    let c_serial = col("Sl.No");
    let (c_date, c_code, c_title, c_hour) = (
        col("Absent Date").expect("marker"),
        col("Course Code").expect("marker"),
        col("Description").expect("marker"),
        col("Absent Hour").expect("marker"),
    );
    let mut out = Vec::new();
    for row in rows {
        let cell = |i: usize| row.get(i).and_then(|c| parse::non_blank(c));
        let (Some(date_text), Some(code)) = (cell(c_date), cell(c_code)) else {
            continue; // spacer / footer row
        };
        let date =
            parse::raw_date(&date_text).ok_or_else(|| engine::parse_error(name, "absent date"))?;
        let hour_text = cell(c_hour).ok_or_else(|| engine::parse_error(name, "absent hour"))?;
        let hour = parse::parse_int(&hour_text)
            .and_then(|h| u8::try_from(h).ok())
            .filter(|h| (1..=12).contains(h))
            .ok_or_else(|| engine::parse_error(name, "absent hour"))?;
        out.push(AbsentHour {
            serial: c_serial
                .and_then(cell)
                .and_then(|s| parse::parse_int(&s))
                .and_then(|s| u32::try_from(s).ok()),
            date,
            course_code: parse::course_code(&code),
            base_code: parse::base_code(&code),
            title: cell(c_title),
            hour: Raw::new(hour_text, hour),
        });
    }
    Ok(engine::rows_or_empty(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn page(rows: &str) -> String {
        format!(
            r#"<br><table cellspacing="1"><TR class="ui-widget-header"><TD colspan='5'>ABSENT DETAILS</TD></TR>
            <TR class="ui-widget-header"><TD class='tabletitle1'>Sl.No </TD><TD>Absent Date</TD>
              <TD>Course Code</TD><TD>Description</TD><TD>Absent Hour</TD></TR>
            {rows}
            <!-- else if (intResourceId == 3) {{ %>"#
        )
    }

    const ROWS: &str = r#"<TR><TD class="tablecontent1" > 1</TD><TD class="tablecontent1" > 03-02-2030</TD>
          <TD class="tablecontent1" > XYZ101</TD><TD class="tablecontent1" > SAMPLE COURSE</TD><TD class="tablecontent1" > 2</TD></TR>
        <TR><TD> 2</TD><TD> 04-02-2030</TD><TD> XYZ202R01</TD><TD> OTHER &amp; LAB</TD><TD> 7</TD></TR>"#;

    #[test]
    fn parses_rows() {
        let FetchResult::Fresh(rows) = parse(&page(ROWS)) else {
            panic!("expected Fresh");
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].serial, Some(1));
        assert_eq!(
            rows[0].date,
            Raw::new("03-02-2030", NaiveDate::from_ymd_opt(2030, 2, 3).unwrap())
        );
        assert_eq!(rows[0].course_code, "XYZ101");
        assert_eq!(rows[0].hour, Raw::new("2", 2));
        assert_eq!(rows[1].base_code, "XYZ202");
        assert_eq!(rows[1].title.as_deref(), Some("OTHER & LAB"));
        assert_eq!(rows[1].hour.value, 7);
    }

    #[test]
    fn empty_states() {
        assert_eq!(parse(&page("")), FetchResult::Empty);
        assert_eq!(
            parse("<table><TR><TD align=center colspan='5'>No Record(s) Found</TD></TR></table>"),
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
        let bad = ROWS.replace("> 7<", "> 7th<");
        assert!(matches!(
            parse(&page(&bad)),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
        let bad = ROWS.replace("03-02-2030", "someday");
        assert!(matches!(
            parse(&page(&bad)),
            FetchResult::Failed {
                error: Error::Parse { .. },
                ..
            }
        ));
    }
}
