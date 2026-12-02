//! "HALL TICKET" (resource 37): a **landing** page whose data lives one step further. Parsed
//! for what a plain GET shows, so a probe can tell "page works, nothing to store" from a layout
//! change.
//!
//! The page is a `HALL TICKET INSTRUCTIONS` table with a link to the public instructions
//! page, an acknowledgement checkbox and a `Print Hall Ticket` button. **No exam rows**
//! (no per-subject date, venue or seat): the button opens `academy/PrintReport.jsp` in a new
//! window, enabled client-side once the checkbox is ticked. That report is not captured yet;
//! exam venue/seat are not available (the hall plan, resource 27, is out of scope).

use crate::{
    engine,
    modules::{Page, PageId},
    parse, PortalClient,
};
use swi_core::{FetchResult, Result, Session};

/// What the hall-ticket landing page offers.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HallTicketInfo {
    /// Absolute URL of the public examination-instructions page, when linked.
    pub instructions_url: Option<String>,
    /// Path (relative to the portal base) of the printable hall ticket the button opens, when
    /// the button is present.
    pub print_path: Option<String>,
    /// The page asks for an acknowledgement before printing.
    pub acknowledgement_required: bool,
}

/// Path the `Print Hall Ticket` button opens (`funPrintHallTicket` in the page script).
pub const HALL_TICKET_PRINT_PATH: &str = "academy/PrintReport.jsp";

/// Resource 37. See the [module docs](self).
pub struct HallTicket;

impl Page for HallTicket {
    const ID: PageId = PageId::HallTicket;
    type Output = HallTicketInfo;

    fn parse(html: &str) -> FetchResult<HallTicketInfo> {
        engine::from_result(parse_hall_ticket(html))
    }
}

fn parse_hall_ticket(html: &str) -> Result<FetchResult<HallTicketInfo>> {
    let page = HallTicket::ID.name();
    engine::require_markers(page, html, &["HALL TICKET"])?;
    let doc = parse::document(html);
    let print = parse::select_first(&doc, "#cmdHallTicketPrint, input[name=cmdHallTicketPrint]");
    let instructions_url = parse::select_all(&doc, "a[href]")
        .into_iter()
        .filter_map(|a| a.value().attr("href"))
        .map(str::trim)
        .find(|h| h.to_ascii_lowercase().contains("hallticket") && h.starts_with("http"))
        .map(str::to_owned);
    if print.is_none() && instructions_url.is_none() {
        return Err(engine::layout_changed(
            page,
            "print button / instructions link",
        ));
    }
    let print_path = (print.is_some() && html.contains("PrintReport.jsp"))
        .then(|| HALL_TICKET_PRINT_PATH.to_owned());
    Ok(FetchResult::Fresh(HallTicketInfo {
        instructions_url,
        print_path,
        acknowledgement_required: parse::select_first(&doc, "#chkExamHallticket").is_some(),
    }))
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<HallTicketInfo> {
    HallTicket::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<HallTicketInfo>> {
    client.fetch::<HallTicket>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const HALL: &str = r#"<script>function funPrintHallTicket(){ var url="../academy/PrintReport.jsp?"; }</script>
      <table><tr><td class="ui-widget-header">HALL TICKET INSTRUCTIONS</td></tr>
      <tr><td>Instructions : <a href="https://example.edu/Hallticketinst/" target="_blank">Click here</a></td></tr>
      <tr><td><input type="checkbox" id="chkExamHallticket"> I acknowledge</td></tr>
      <tr><td><input type="button" disabled id="cmdHallTicketPrint" name="cmdHallTicketPrint" value="Print Hall Ticket"></td></tr>
      </table>"#;

    #[test]
    fn hall_ticket_landing() {
        let FetchResult::Fresh(info) = HallTicket::parse(HALL) else {
            panic!("expected info")
        };
        assert_eq!(
            info.instructions_url.as_deref(),
            Some("https://example.edu/Hallticketinst/")
        );
        assert_eq!(info.print_path.as_deref(), Some(HALL_TICKET_PRINT_PATH));
        assert!(info.acknowledgement_required);
    }

    #[test]
    fn hall_ticket_without_controls_is_layout_changed() {
        assert!(matches!(
            HallTicket::parse("<table><tr><td>HALL TICKET</td></tr></table>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
        assert!(matches!(
            HallTicket::parse("Dear , Please contact admin office!"),
            FetchResult::Failed { .. }
        ));
    }
}
