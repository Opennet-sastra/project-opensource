//! Hostel attendance (`academy/HostelAttendance.jsp`, sidebar "Hostel Attendance"). Student
//! portal only (an empty 404 on the parent portal).
//!
//! # What the GET returns
//!
//! **No attendance data.** The page is a date-range selector: form `HostelAttendance` with a
//! `From Date` / `To Date` picker (visible boxes `DD-MM-YYYY`; hidden `hdnFromDate` /
//! `hdnToDate`, ISO dates, both preset to today) and a `Generate` button. [`HostelAttendance`]
//! parses this view (the default range and the data endpoint) so a layout change is noticed.
//!
//! # The data: a read-only POST
//!
//! The button's script `funView()` **POSTs** `iden=1`, `hdnFromDate`, `hdnToDate` (ISO) to
//! `academy/HostelAttendanceInner.jsp` as an XHR and injects the returned fragment: a
//! `<table id="tblInbox">` whose rows after the header are *(date, log time, status)*. This is
//! the one POST the transport allows besides login (approved by the project owner; it only
//! filters a date range, see
//! [`is_allowed_read_post`](crate::http::is_allowed_read_post)).
//! [`PortalClient::hostel_attendance`] sends it; [`parse_logs`] parses the fragment:
//!
//! * no `#tblInbox` → [`Empty`](FetchResult::Empty) when the fragment says "No record(s)" /
//!   "No data", else [`LayoutChanged`](swi_core::Error::LayoutChanged);
//! * a `#tblInbox` with only its header (or a lone message row) → `Empty`;
//! * columns are found by header text (`date`, `time`, `status` / `direction` / `in/out`), else
//!   the last three cells of a row are taken as date, time, status (a leading `S.No` column is
//!   tolerated); dates become `NaiveDate`, times `NaiveTime`, the status is kept raw.
//!
//! # Markers
//!
//! The form `#HostelAttendance` with both hidden date inputs, else
//! [`LayoutChanged`](swi_core::Error::LayoutChanged). The page never has an empty state of its
//! own.

use crate::{
    engine,
    modules::{Page, PageId},
    parse, PortalClient,
};
use chrono::{Datelike, NaiveDate, NaiveTime};
use swi_core::{FetchResult, Raw, Result, Session};

/// The date-range form, as served by a GET.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HostelAttendanceForm {
    /// Default `From Date` (`hdnFromDate`, normally today).
    pub from_date: Option<NaiveDate>,
    /// Default `To Date` (`hdnToDate`, normally today).
    pub to_date: Option<NaiveDate>,
    /// Endpoint the page script POSTs the range to, relative to the portal base (from the
    /// script's `var url = '../...'`), e.g. `academy/HostelAttendanceInner.jsp`.
    pub data_path: Option<String>,
}

/// Page module for the hostel attendance form.
pub struct HostelAttendance;

impl Page for HostelAttendance {
    const ID: PageId = PageId::HostelAttendance;
    type Output = HostelAttendanceForm;

    fn parse(html: &str) -> FetchResult<HostelAttendanceForm> {
        engine::from_result(parse_page(html))
    }
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<HostelAttendanceForm> {
    HostelAttendance::parse(html)
}

/// Fetch (GET) and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<HostelAttendanceForm>> {
    client.fetch::<HostelAttendance>(session).await
}

fn parse_page(html: &str) -> Result<FetchResult<HostelAttendanceForm>> {
    let name = HostelAttendance::ID.name();
    let doc = parse::document(html);
    let form = parse::select_first(&doc, "form#HostelAttendance")
        .ok_or_else(|| engine::layout_changed(name, "HostelAttendance form"))?;
    let date = |id: &str| -> Result<Option<NaiveDate>> {
        let input = parse::select_in(form, &format!("input#{id}"))
            .ok_or_else(|| engine::layout_changed(name, id))?;
        Ok(input.value().attr("value").and_then(parse::parse_date))
    };
    let from_date = date("hdnFromDate")?;
    let to_date = date("hdnToDate")?;
    let data_path = parse::select_all(&doc, "script")
        .into_iter()
        .find_map(|s| script_url(&s.text().collect::<String>()));
    Ok(FetchResult::Fresh(HostelAttendanceForm {
        from_date,
        to_date,
        data_path,
    }))
}

/// The value of `var url = '../x/y.jsp'` in a script, without the leading `../`.
fn script_url(script: &str) -> Option<String> {
    let at = script.find("var url")?;
    let rest = &script[at + "var url".len()..];
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let body = &rest[1..];
    let end = body.find(quote)?;
    let url = body[..end].trim();
    let url = url.trim_start_matches("../").trim_start_matches('/');
    (!url.is_empty()).then(|| url.to_owned())
}

// ── the data fragment (`HostelAttendanceInner.jsp`) ─────────────────────────

/// Name of the data fragment in errors and offline tools.
pub const LOGS_PAGE: &str = "hostel_logs";

/// One check-in/out entry of `#tblInbox`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HostelLogEntry {
    /// Date column.
    pub date: Raw<NaiveDate>,
    /// Log time column (`None` when blank). Seconds are kept as served.
    pub time: Option<Raw<NaiveTime>>,
    /// Status / direction as printed (`IN`, `OUT`, ...): not interpreted.
    pub status: String,
}

/// The form fields the page's own script sends for `from..=to`: `iden=1`, `hdnFromDate`,
/// `hdnToDate` (ISO dates). Exactly what the transport's allow-list accepts.
pub fn form_fields(from: NaiveDate, to: NaiveDate) -> Vec<(String, String)> {
    vec![
        ("iden".to_owned(), "1".to_owned()),
        (
            "hdnFromDate".to_owned(),
            from.format("%Y-%m-%d").to_string(),
        ),
        ("hdnToDate".to_owned(), to.format("%Y-%m-%d").to_string()),
    ]
}

/// The semester containing `day`: 1 January – 30 June or 1 July – 31 December.
pub fn semester_range(day: NaiveDate) -> (NaiveDate, NaiveDate) {
    let y = day.year();
    let date = |m, d| NaiveDate::from_ymd_opt(y, m, d).expect("valid semester bound");
    if day.month() <= 6 {
        (date(1, 1), date(6, 30))
    } else {
        (date(7, 1), date(12, 31))
    }
}

/// Today's date in IST (the portal's time zone).
pub fn today_ist() -> NaiveDate {
    chrono::Utc::now()
        .with_timezone(&swi_core::ist())
        .date_naive()
}

/// Pure parser of the POST response (offline / tests). See the [module docs](self).
pub fn parse_logs(html: &str) -> FetchResult<Vec<HostelLogEntry>> {
    engine::from_result(parse_logs_inner(html))
}

/// POST the date range and parse the result (same as [`PortalClient::hostel_attendance`]).
pub async fn fetch_logs(
    client: &PortalClient,
    session: &Session,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<FetchResult<Vec<HostelLogEntry>>> {
    client.hostel_attendance(session, from, to).await
}

/// "No record(s) found", "No data available in table", ...
fn is_message(text: &str) -> bool {
    let t = text.to_lowercase();
    t.contains("no record") || t.contains("no data")
}

/// Column positions (date, time, status) from a header row, if it names all three.
fn header_columns(header: &[String]) -> Option<(usize, usize, usize)> {
    let find = |words: &[&str]| {
        header.iter().position(|h| {
            let h = h.to_lowercase();
            words.iter().any(|w| h.contains(w))
        })
    };
    let time = find(&["time"])?;
    let date = header
        .iter()
        .enumerate()
        .position(|(i, h)| i != time && h.to_lowercase().contains("date"))?;
    let status = find(&["status", "direction", "in/out", "in / out", "type", "mode"])?;
    (date != status && time != status).then_some((date, time, status))
}

/// A time cell: the last whitespace-separated token that is a time (`21:05`, `09:05:33 PM`,
/// `05-01-2026 21:05`), or the whole cell.
fn cell_time(text: &str) -> Option<NaiveTime> {
    parse::parse_time(text).or_else(|| {
        let tokens: Vec<&str> = text.split_whitespace().collect();
        (0..tokens.len()).find_map(|i| parse::parse_time(&tokens[i..].join(" ")))
    })
}

fn parse_logs_inner(html: &str) -> Result<FetchResult<Vec<HostelLogEntry>>> {
    let name = LOGS_PAGE;
    let doc = parse::document(html);
    let Some(table) = parse::select_first(&doc, "table#tblInbox") else {
        let text = parse::element_text(doc.root_element());
        return if is_message(&text) {
            Ok(FetchResult::Empty)
        } else {
            Err(engine::layout_changed(
                name,
                "element not found: table#tblInbox",
            ))
        };
    };
    let rows = parse::table_rows(table);
    // The header is every leading row without a date in it.
    let header_at = rows
        .iter()
        .position(|r| r.iter().any(|c| parse::parse_date(c).is_some()))
        .unwrap_or(rows.len());
    // More than one such row (message rows aside) means dates this parser does not read.
    let leading = rows[..header_at]
        .iter()
        .filter(|r| !(r.len() == 1 && is_message(&r[0])))
        .count();
    if leading > 1 {
        return Err(engine::layout_changed(
            name,
            "log rows without a readable date",
        ));
    }
    let named = rows[..header_at]
        .iter()
        .rev()
        .find_map(|r| header_columns(r));
    let mut out = Vec::new();
    for cells in &rows[header_at..] {
        if cells.len() == 1 && is_message(&cells[0]) {
            continue;
        }
        let (d, t, s) = match named {
            Some(cols) => cols,
            None if cells.len() >= 3 => (cells.len() - 3, cells.len() - 2, cells.len() - 1),
            None => return Err(engine::layout_changed(name, "log row has too few cells")),
        };
        let cell = |i: usize| -> Result<&String> {
            cells
                .get(i)
                .ok_or_else(|| engine::layout_changed(name, "log row has too few cells"))
        };
        let date_text = cell(d)?;
        let date = parse::raw_date(date_text)
            .ok_or_else(|| engine::parse_error(name, "date is not a date"))?;
        let time_text = cell(t)?;
        let time = match parse::non_blank(time_text) {
            None => None,
            Some(text) => Some(Raw::new(
                text.clone(),
                cell_time(&text).ok_or_else(|| engine::parse_error(name, "time is not a time"))?,
            )),
        };
        let status = parse::normalize_text(cell(s)?);
        if status.is_empty() {
            return Err(engine::parse_error(name, "status is blank"));
        }
        out.push(HostelLogEntry { date, time, status });
    }
    Ok(engine::rows_or_empty(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const PAGE: &str = r#"<html><head><script>
        var frmTitle = "Hostel Attendance";
        var url = '../academy/HostelAttendanceInner.jsp';
        function funView() { $.post(url, [], function (data) {}); }
        </script></head><body>
        <form id="HostelAttendance" name="HostelAttendance" method="post">
        <table><tr><td colspan="4">HOSTEL ATTENDANCE</td></tr>
        <tr><td>From Date</td><td><input type="text" id="txtFromDate">
            <input type="hidden" id="hdnFromDate" name="hdnFromDate" value="2030-02-01"></td>
            <td>To Date</td><td><input type="text" id="txtToDate">
            <input type="hidden" id="hdnToDate" name="hdnToDate" value="2030-02-03"></td></tr>
        </table><div id="divAttendanceDetails"></div></form></body></html>"#;

    #[test]
    fn parses_the_form() {
        let FetchResult::Fresh(f) = parse(PAGE) else {
            panic!("expected Fresh");
        };
        assert_eq!(f.from_date, NaiveDate::from_ymd_opt(2030, 2, 1));
        assert_eq!(f.to_date, NaiveDate::from_ymd_opt(2030, 2, 3));
        assert_eq!(
            f.data_path.as_deref(),
            Some("academy/HostelAttendanceInner.jsp")
        );
    }

    #[test]
    fn layout_changed_without_the_form() {
        assert!(matches!(
            parse("<br> Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
        let no_input = PAGE.replace("hdnToDate", "hdnSomething");
        assert!(matches!(
            parse(&no_input),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn inbox(head: &str, rows: &str) -> String {
        format!(
            r#"<script>$('#tblInbox').DataTable();</script>
            <table id="tblInbox" class="display"><thead>{head}</thead><tbody>{rows}</tbody></table>"#
        )
    }

    const HEAD: &str = "<tr><th>Date</th><th>Log Time</th><th>Status</th></tr>";

    #[test]
    fn parses_log_rows() {
        let html = inbox(
            HEAD,
            "<tr><td>03-02-2030</td><td>21:05:33</td><td>IN</td></tr>
             <tr><td>04-02-2030</td><td>07:10 AM</td><td> OUT </td></tr>
             <tr><td>05-02-2030</td><td></td><td>Absent</td></tr>",
        );
        let FetchResult::Fresh(rows) = parse_logs(&html) else {
            panic!("expected Fresh");
        };
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].date.value, ymd(2030, 2, 3));
        assert_eq!(rows[0].date.raw, "03-02-2030");
        assert_eq!(
            rows[0].time.as_ref().map(|t| t.value),
            NaiveTime::from_hms_opt(21, 5, 33)
        );
        assert_eq!(rows[0].status, "IN");
        assert_eq!(
            rows[1].time.as_ref().map(|t| t.value),
            NaiveTime::from_hms_opt(7, 10, 0)
        );
        assert_eq!(rows[1].status, "OUT");
        assert_eq!(rows[2].time, None);
    }

    #[test]
    fn columns_by_header_or_position() {
        // Header order differs from the default.
        let html = inbox(
            "<tr><th>Status</th><th>Date</th><th>Time</th></tr>",
            "<tr><td>IN</td><td>2030-02-03</td><td>21:05</td></tr>",
        );
        let FetchResult::Fresh(rows) = parse_logs(&html) else {
            panic!("expected Fresh");
        };
        assert_eq!(
            (rows[0].date.value, rows[0].status.as_str()),
            (ymd(2030, 2, 3), "IN")
        );
        // Unknown header words and a leading serial number: last three cells.
        let html = inbox(
            "<tr><th>#</th><th>A</th><th>B</th><th>C</th></tr>",
            "<tr><td>1</td><td>03-02-2030</td><td>03-02-2030 21:05</td><td>IN</td></tr>",
        );
        let FetchResult::Fresh(rows) = parse_logs(&html) else {
            panic!("expected Fresh");
        };
        assert_eq!(
            rows[0].time.as_ref().map(|t| t.value),
            NaiveTime::from_hms_opt(21, 5, 0)
        );
    }

    #[test]
    fn empty_states() {
        assert_eq!(parse_logs(&inbox(HEAD, "")), FetchResult::Empty);
        assert_eq!(
            parse_logs(&inbox(
                HEAD,
                r#"<tr><td colspan="3">No data available in table</td></tr>"#
            )),
            FetchResult::Empty
        );
        assert_eq!(
            parse_logs("<div><b>No Record(s) Found</b></div>"),
            FetchResult::Empty
        );
    }

    #[test]
    fn layout_and_parse_errors() {
        let failed = |html: &str| match parse_logs(html) {
            FetchResult::Failed { error, .. } => error,
            other => panic!("expected Failed, got {other:?}"),
        };
        assert!(matches!(
            failed("<table id=other><tr><td>x</td></tr></table>"),
            Error::LayoutChanged { .. }
        ));
        assert!(matches!(
            failed(&inbox(
                HEAD,
                "<tr><td>Feb 3rd</td><td>21:05</td><td>IN</td></tr>
                 <tr><td>Feb 4th</td><td>21:05</td><td>IN</td></tr>"
            )),
            Error::LayoutChanged { .. }
        ));
        assert!(matches!(
            failed(&inbox(
                HEAD,
                "<tr><td>03-02-2030</td><td>late</td><td>IN</td></tr>"
            )),
            Error::Parse { .. }
        ));
        assert!(matches!(
            failed(&inbox(
                HEAD,
                "<tr><td>03-02-2030</td><td>21:05</td><td></td></tr>"
            )),
            Error::Parse { .. }
        ));
    }

    #[test]
    fn form_and_semester() {
        assert_eq!(
            form_fields(ymd(2026, 7, 1), ymd(2026, 12, 31)),
            vec![
                ("iden".to_owned(), "1".to_owned()),
                ("hdnFromDate".to_owned(), "2026-07-01".to_owned()),
                ("hdnToDate".to_owned(), "2026-12-31".to_owned()),
            ]
        );
        assert!(crate::http::is_allowed_read_post(
            swi_core::PortalKind::Student,
            crate::http::HOSTEL_ATTENDANCE_DATA_PATH,
            &form_fields(ymd(2026, 7, 1), ymd(2026, 12, 31))
        ));
        assert_eq!(
            semester_range(ymd(2026, 6, 30)),
            (ymd(2026, 1, 1), ymd(2026, 6, 30))
        );
        assert_eq!(
            semester_range(ymd(2026, 7, 1)),
            (ymd(2026, 7, 1), ymd(2026, 12, 31))
        );
    }

    #[test]
    fn script_url_variants() {
        assert_eq!(
            script_url(r#"var url="../a/b.jsp";"#).as_deref(),
            Some("a/b.jsp")
        );
        assert_eq!(script_url("var url = x;"), None);
        assert_eq!(script_url("nothing"), None);
    }
}
