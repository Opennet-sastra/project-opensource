//! Mentor meeting details (resource 15, sidebar "Mentor Meeting Details"). Same layout on the
//! student and the parent portal. Parsed only: storage has no table for it yet.
//!
//! # Structure
//!
//! One table: title row `MENTOR MEETING DETAILS`, then `Meeting Type | Meeting Date | Remarks |
//! Organized By | Action`, then one row per meeting (`DD-MM-YYYY` dates). `Action` is a status
//! text (e.g. `Completed`), not a link or button.
//!
//! # Markers and empty state
//!
//! The header row must be present, else [`LayoutChanged`](swi_core::Error::LayoutChanged). The
//! header without data rows, or the dispatcher's `No Record(s) Found` table, is
//! [`FetchResult::Empty`].

use crate::{
    engine,
    modules::{attendance::data_rows, empty_state, Page, PageId},
    parse, PortalClient,
};
use chrono::NaiveDate;
use swi_core::{FetchResult, Raw, Result, Session};

/// Table headers (the structural markers).
pub const HEADERS: [&str; 5] = [
    "Meeting Type",
    "Meeting Date",
    "Remarks",
    "Organized By",
    "Action",
];

/// One mentor meeting.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MentorMeeting {
    /// Kind of meeting as printed.
    pub meeting_type: Option<String>,
    /// Date of the meeting.
    pub date: Option<Raw<NaiveDate>>,
    /// Mentor's remarks (free text).
    pub remarks: Option<String>,
    /// Who organised it (faculty name as printed).
    pub organized_by: Option<String>,
    /// Status text of the `Action` column (e.g. `Completed`).
    pub status: Option<String>,
}

/// Page module for resource 15.
pub struct MentorMeetings;

impl Page for MentorMeetings {
    const ID: PageId = PageId::MentorMeetings;
    type Output = Vec<MentorMeeting>;

    fn parse(html: &str) -> FetchResult<Vec<MentorMeeting>> {
        engine::from_result(parse_page(html))
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<MentorMeeting>> {
    MentorMeetings::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<MentorMeeting>>> {
    client.fetch::<MentorMeetings>(session).await
}

fn parse_page(html: &str) -> Result<FetchResult<Vec<MentorMeeting>>> {
    let name = MentorMeetings::ID.name();
    let doc = parse::document(html);
    let Some(table) = parse::find_table_with_headers(&doc, &HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(name, "mentor meeting table"));
    };
    let (header, rows) = data_rows(table, &HEADERS);
    let col = |h: &str| parse::column_index(&header, h).expect("marker");
    let (c_type, c_date, c_remarks, c_by, c_action) = (
        col("Meeting Type"),
        col("Meeting Date"),
        col("Remarks"),
        col("Organized By"),
        col("Action"),
    );
    let mut out = Vec::new();
    for row in rows {
        let cell = |i: usize| row.get(i).and_then(|c| parse::non_blank(c));
        let date = match cell(c_date) {
            None => None,
            Some(t) => {
                Some(parse::raw_date(&t).ok_or_else(|| engine::parse_error(name, "meeting date"))?)
            }
        };
        let meeting = MentorMeeting {
            meeting_type: cell(c_type),
            date,
            remarks: cell(c_remarks),
            organized_by: cell(c_by),
            status: cell(c_action),
        };
        if meeting.meeting_type.is_some() || meeting.date.is_some() {
            out.push(meeting);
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
            r#"<br><table><TR class="ui-widget-header"><TD colspan='5' align="center">MENTOR MEETING DETAILS</TD></TR>
            <TR class="ui-widget-header"><TD>Meeting Type</TD><TD>Meeting Date</TD><TD>Remarks</TD>
              <TD width='==%'>Organized By</TD><TD>Action</TD></TR>
            {rows}</TABLE>"#
        )
    }

    #[test]
    fn parses_meetings() {
        let html = page(
            r"<TR><TD> Mentor Meeting</TD><TD> 05-08-2030</TD><TD> Keep going</TD><TD> Sample, A</TD>
               <TD width='15%%'> Completed</TD></TR>",
        );
        let FetchResult::Fresh(rows) = parse(&html) else {
            panic!("expected Fresh");
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].meeting_type.as_deref(), Some("Mentor Meeting"));
        assert_eq!(
            rows[0].date.as_ref().map(|d| d.value),
            NaiveDate::from_ymd_opt(2030, 8, 5)
        );
        assert_eq!(rows[0].organized_by.as_deref(), Some("Sample, A"));
        assert_eq!(rows[0].status.as_deref(), Some("Completed"));
    }

    #[test]
    fn empty_and_layout() {
        assert_eq!(parse(&page("")), FetchResult::Empty);
        assert!(matches!(
            parse("<p>nothing</p>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
