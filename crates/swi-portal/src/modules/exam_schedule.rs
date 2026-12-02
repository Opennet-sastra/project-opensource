//! End-semester exams: the schedule (resource 23) and the nominal roll (resource 29).
//!
//! * [`ExamSchedule`] (23): title row `EXAMINATION SCHEDULE`, headers
//!   `Exam Date | Exam Time | Subject Code | Description | Status` (`05-11-2030`,
//!   `09:30 AM - 12:30 PM`, status e.g. `Present`), then a footnote row spanning all columns.
//!   The table is **never closed** in the raw HTML (`</TABLE>` is missing), which is why a naive
//!   regex finds no table; the HTML parser closes it.
//! * [`NominalRoll`] (29): title row `NOMINAL ROLL - SUBJECTS APPEARING FOR END SEMESTER
//!   EXAMINATIONS`, headers `Sl.No. | Exam Month / Year | Sub.Code | Sub. Description`.

use crate::{
    engine,
    modules::{
        empty_state,
        tables::{self, cell},
        Page, PageId,
    },
    parse, PortalClient,
};
use chrono::{NaiveDate, NaiveTime};
use swi_core::{FetchResult, Raw, Result, Session};

// ── schedule (resource 23) ──────────────────────────────────────────────────

/// One scheduled exam.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ScheduledExam {
    /// Exam date.
    pub date: Option<Raw<NaiveDate>>,
    /// Time cell as shown (`09:30 AM - 12:30 PM`).
    pub time_raw: Option<String>,
    /// Start time.
    pub start: Option<NaiveTime>,
    /// End time.
    pub end: Option<NaiveTime>,
    /// Exact course code.
    pub code: String,
    /// Code without revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// Status column as shown (e.g. `Present`; meaning not documented by the portal).
    pub status: Option<String>,
}

const SCHEDULE_HEADERS: &[&str] = &["Exam Date", "Exam Time", "Subject Code"];

/// Resource 23. See the [module docs](self).
pub struct ExamSchedule;

impl Page for ExamSchedule {
    const ID: PageId = PageId::ExamSchedule;
    type Output = Vec<ScheduledExam>;

    fn parse(html: &str) -> FetchResult<Vec<ScheduledExam>> {
        engine::from_result(parse_schedule(html))
    }
}

fn parse_schedule(html: &str) -> Result<FetchResult<Vec<ScheduledExam>>> {
    let page = ExamSchedule::ID.name();
    engine::require_markers(page, html, &["EXAMINATION SCHEDULE"])?;
    let doc = parse::document(html);
    let Some(t) = tables::header_table(&doc, SCHEDULE_HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(page, "schedule table headers"));
    };
    let (date_i, time_i, code_i, title_i, status_i) = (
        t.col("Exam Date").unwrap_or(0),
        t.col("Exam Time").unwrap_or(1),
        t.col("Subject Code").unwrap_or(2),
        t.col("Description"),
        t.col("Status"),
    );
    let rows = t
        .rows
        .iter()
        // The footnote row is a single spanning cell.
        .filter(|row| row.len() > code_i)
        .filter_map(|row| {
            let code = parse::course_code(cell(row, code_i));
            if code.is_empty() {
                return None;
            }
            let time_raw = parse::non_blank(cell(row, time_i));
            let range = time_raw.as_deref().and_then(parse::parse_time_range);
            Some(ScheduledExam {
                date: tables::raw_date(cell(row, date_i)),
                start: range.map(|r| r.0),
                end: range.map(|r| r.1),
                time_raw,
                base_code: parse::base_code(&code),
                title: tables::opt_cell(row, title_i),
                status: tables::opt_cell(row, status_i),
                code,
            })
        })
        .collect();
    Ok(engine::rows_or_empty(rows))
}

// ── nominal roll (resource 29) ──────────────────────────────────────────────

/// One subject on the nominal roll.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NominalRollEntry {
    /// Exam month/year as shown (`Nov / 2026`).
    pub exam_session_raw: String,
    /// Normalised exam session (`NOV 2026`).
    pub exam_session: String,
    /// Exact course code.
    pub code: String,
    /// Code without revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
}

const ROLL_HEADERS: &[&str] = &["Exam Month / Year", "Sub.Code"];

/// Resource 29. See the [module docs](self).
pub struct NominalRoll;

impl Page for NominalRoll {
    const ID: PageId = PageId::NominalRoll;
    type Output = Vec<NominalRollEntry>;

    fn parse(html: &str) -> FetchResult<Vec<NominalRollEntry>> {
        engine::from_result(parse_roll(html))
    }
}

fn parse_roll(html: &str) -> Result<FetchResult<Vec<NominalRollEntry>>> {
    let page = NominalRoll::ID.name();
    engine::require_markers(page, html, &["NOMINAL ROLL"])?;
    let doc = parse::document(html);
    let Some(t) = tables::header_table(&doc, ROLL_HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(page, "nominal roll table headers"));
    };
    let (session_i, code_i, title_i) = (
        t.col("Exam Month / Year").unwrap_or(1),
        t.col("Sub.Code").unwrap_or(2),
        t.col("Sub. Description"),
    );
    let rows = t
        .rows
        .iter()
        .filter_map(|row| {
            let code = parse::course_code(cell(row, code_i));
            if code.is_empty() || row.len() <= code_i {
                return None;
            }
            let session_raw = parse::normalize_text(cell(row, session_i));
            Some(NominalRollEntry {
                exam_session: tables::exam_session_label(&session_raw),
                exam_session_raw: session_raw,
                base_code: parse::base_code(&code),
                title: tables::opt_cell(row, title_i),
                code,
            })
        })
        .collect();
    Ok(engine::rows_or_empty(rows))
}

/// Pure parser of the schedule (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<ScheduledExam>> {
    ExamSchedule::parse(html)
}

/// Fetch and parse the schedule through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<ScheduledExam>>> {
    client.fetch::<ExamSchedule>(session).await
}

/// Fetch and parse the nominal roll through the engine.
pub async fn fetch_nominal_roll(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<NominalRollEntry>>> {
    client.fetch::<NominalRoll>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const SCHEDULE: &str = r#"<br><table>
      <TR><TD colspan='5'>EXAMINATION SCHEDULE</TD></TR>
      <TR><TD>Exam Date</TD><TD>Exam Time</TD><TD>Subject Code</TD><TD>Description</TD><TD>Status</TD></TR>
      <TR><TD> 13-11-2030</TD><TD> 09:30 AM - 12:30 PM</TD><TD> ABC101</TD><TD> SAMPLE ONE</TD><TD> Present</TD></TR>
      <TR><TD> 16-11-2030</TD><TD> 02:00 PM - 05:00 PM</TD><TD> XYZ202R01</TD><TD> SAMPLE TWO</TD><TD> Present</TD></TR>
      <TR><TD colspan="5"><b>* For Exam dates of practicals - Contact your School.</b></TD></tr>
      <!-- the portal never closes this table"#;

    #[test]
    fn parses_unclosed_schedule() {
        let FetchResult::Fresh(rows) = ExamSchedule::parse(SCHEDULE) else {
            panic!("expected rows")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows[0].date.as_ref().map(|d| d.value),
            NaiveDate::from_ymd_opt(2030, 11, 13)
        );
        assert_eq!(rows[0].start, NaiveTime::from_hms_opt(9, 30, 0));
        assert_eq!(rows[0].end, NaiveTime::from_hms_opt(12, 30, 0));
        assert_eq!(rows[1].start, NaiveTime::from_hms_opt(14, 0, 0));
        assert_eq!(rows[1].base_code, "XYZ202");
        assert_eq!(rows[1].status.as_deref(), Some("Present"));
    }

    #[test]
    fn schedule_without_marker_is_layout_changed() {
        assert!(matches!(
            ExamSchedule::parse("<table></table>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }

    const ROLL: &str = r"<table>
      <TR><TD colspan='5'>NOMINAL ROLL - SUBJECTS APPEARING FOR END SEMESTER EXAMINATIONS</TD> </TR>
      <TR><TD>Sl.No.</TD><TD>Exam Month / Year</TD><TD>Sub.Code</TD><TD>Sub. Description</TD></TR>
      <TR><TD> 1</TD><TD nowrap>
      Nov / 2030</TD><TD> ABC101</TD><TD> SAMPLE ONE</TD></TR>
    </TABLE>";

    #[test]
    fn parses_nominal_roll() {
        let FetchResult::Fresh(rows) = NominalRoll::parse(ROLL) else {
            panic!("expected rows")
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].exam_session, "NOV 2030");
        assert_eq!(rows[0].code, "ABC101");
        assert_eq!(rows[0].title.as_deref(), Some("SAMPLE ONE"));
    }
}
