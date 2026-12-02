//! Hostel attendance (`academy/HostelAttendance.jsp`, sidebar "Hostel Attendance"). Student
//! portal only (an empty 404 on the parent portal).
//!
//! # What the GET returns
//!
//! **No attendance data.** The page is a date-range selector: form `HostelAttendance` with a
//! `From Date` / `To Date` picker (hidden `hdnFromDate` / `hdnToDate`, ISO dates, both preset to
//! today) and a `Generate` button. The button's script `funView()` **POSTs** `iden=1`,
//! `hdnFromDate`, `hdnToDate` to `academy/HostelAttendanceInner.jsp` and injects the returned
//! HTML fragment (a `tblInbox` `DataTable`) into the page. This crate only ever GETs, so the
//! check-in/out log itself is not scraped; this module parses the GET view (the default range
//! and the data endpoint) so the page is recognised and a layout change is noticed. Filling
//! `hostel_logs` needs a capture of the inner fragment and a decision on whether a read-only
//! POST is acceptable (see `docs/scraper-roadmap.md` §9).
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
use chrono::NaiveDate;
use swi_core::{FetchResult, Result, Session};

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
