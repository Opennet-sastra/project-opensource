//! The page pipeline every page module runs through: **fetch → validate → parse → `FetchResult`**.
//!
//! Rules (from `docs/architecture-v1.md` and the scraper roadmap; modules must not reimplement
//! them):
//!
//! 1. The HTTP status is checked before parsing. An **empty 404** or the **login form** means the
//!    session is gone: [`Error::SessionExpired`]. (Observed live: a dead session gets an empty
//!    404 on protected pages, not a redirect.) A 404 with a body, or any other unexpected
//!    status, is [`Error::LayoutChanged`] (the page moved). 401/403, 429 and 5xx are mapped by
//!    the transport to `AccessDenied`, `RateLimited` and `PortalDown`.
//! 2. The parser checks its structural markers first ([`require_markers`],
//!    [`require_selector`]). Missing markers give [`Error::LayoutChanged`], **never** an empty
//!    list.
//! 3. A structurally valid page with zero rows gives [`FetchResult::Empty`] ([`rows_or_empty`]).
//! 4. Call-level failures ([`Error::Cancelled`], [`Error::Configuration`], e.g. a denylisted path)
//!    are the outer `Err`; everything else ends up in [`FetchResult::Failed`].
//!
//! [`validate`] + a module's pure `parse` is exactly what runs offline against saved captures, so
//! a parser developed against `--offline` files behaves the same on the live portal.

use crate::{auth::is_login_page, http::Transport};
use swi_core::{Error, FetchResult, HttpResponse, Result, Session};

/// What a response says about the page, before any parsing. Used by [`validate`] and by the
/// capture tool to report per-path results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageState {
    /// HTTP 200 and not the login form.
    Ok,
    /// Empty 404 or the login form: the session is not accepted. Note that an empty 404 is
    /// also what a **non-existent path** returns to a dead session, so while probing unknown
    /// paths confirm liveness separately before trusting this.
    SessionExpired,
    /// 404 with a body: the path does not exist (for a live session).
    NotFound,
    /// Any other status.
    Unexpected(u16),
}

/// Classify a final (post-redirect) response.
pub fn classify(status: u16, body: &[u8]) -> PageState {
    if status == 404 && body.iter().all(u8::is_ascii_whitespace) {
        return PageState::SessionExpired;
    }
    if is_login_page(&decode_body(body)) {
        return PageState::SessionExpired;
    }
    match status {
        200 => PageState::Ok,
        404 => PageState::NotFound,
        other => PageState::Unexpected(other),
    }
}

/// Decode a response body. UTF-8 when valid, otherwise ISO-8859-1 (each byte one char), which is
/// what older JSP pages without a declared charset usually send. Never fails.
pub fn decode_body(body: &[u8]) -> String {
    match std::str::from_utf8(body) {
        Ok(s) => s.to_owned(),
        Err(_) => body.iter().map(|&b| char::from(b)).collect(),
    }
}

/// Apply rule 1 to a response for page `page` and return the decoded HTML on success.
pub fn validate(page: &str, response: &HttpResponse) -> Result<String> {
    validate_parts(page, response.status, &response.body)
}

/// [`validate`] on raw parts (used for offline files: pass status 200).
pub fn validate_parts(page: &str, status: u16, body: &[u8]) -> Result<String> {
    match classify(status, body) {
        PageState::Ok => Ok(decode_body(body)),
        PageState::SessionExpired => Err(Error::SessionExpired),
        PageState::NotFound => Err(layout_changed(page, "HTTP 404 (page not found)")),
        PageState::Unexpected(s) => Err(layout_changed(page, &format!("unexpected HTTP {s}"))),
    }
}

/// Validate, then run the module's pure parser. Errors from validation become
/// [`FetchResult::Failed`].
pub fn parse_validated<T>(
    page: &str,
    status: u16,
    body: &[u8],
    parse: impl FnOnce(&str) -> FetchResult<T>,
) -> FetchResult<T> {
    match validate_parts(page, status, body) {
        Ok(html) => parse(&html),
        Err(e) => FetchResult::failed(e),
    }
}

/// GET `path` with a copy of `session`, validate and parse. See the module docs for which
/// failures are the outer `Err`.
pub(crate) async fn fetch<T>(
    transport: &Transport,
    session: &Session,
    page: &str,
    path: &str,
    parse: impl FnOnce(&str) -> FetchResult<T>,
) -> Result<FetchResult<T>> {
    if is_session_action(path) {
        return Err(Error::Configuration(
            "page fetches may not request the logout page".into(),
        ));
    }
    let mut working = session.clone();
    match transport.get(path, &mut working).await {
        Ok(response) => Ok(parse_validated(
            page,
            response.status,
            &response.body,
            parse,
        )),
        Err(e @ (Error::Cancelled | Error::Configuration(_))) => Err(e),
        Err(e) => Ok(FetchResult::failed(e)),
    }
}

/// True for paths that perform a session action (logout). Only `PortalClient::logout` may
/// request them.
pub fn is_session_action(path: &str) -> bool {
    path.to_ascii_lowercase().contains("logout")
}

// ── helpers for parsers ─────────────────────────────────────────────────────

/// [`Error::LayoutChanged`] for `page`.
pub fn layout_changed(page: &str, detail: &str) -> Error {
    Error::LayoutChanged {
        page: page.to_owned(),
        detail: detail.to_owned(),
    }
}

/// [`Error::Parse`] for `page`. `detail` names the field, never its value.
pub fn parse_error(page: &str, detail: &str) -> Error {
    Error::Parse {
        page: page.to_owned(),
        detail: detail.to_owned(),
    }
}

/// Rule 2: every marker must occur in `html` (case-insensitive substring), else
/// [`Error::LayoutChanged`] naming the first missing marker.
pub fn require_markers(page: &str, html: &str, markers: &[&str]) -> Result<()> {
    let lower = html.to_lowercase();
    match markers.iter().find(|m| !lower.contains(&m.to_lowercase())) {
        Some(missing) => Err(layout_changed(
            page,
            &format!("marker not found: {missing}"),
        )),
        None => Ok(()),
    }
}

/// Rule 2 with a CSS selector: the first match, else [`Error::LayoutChanged`].
pub fn require_selector<'a>(
    page: &str,
    doc: &'a crate::parse::Document,
    css: &str,
) -> Result<crate::parse::Element<'a>> {
    crate::parse::select_first(doc, css)
        .ok_or_else(|| layout_changed(page, &format!("element not found: {css}")))
}

/// Rule 3: no rows is [`FetchResult::Empty`], otherwise [`FetchResult::Fresh`].
pub fn rows_or_empty<T>(rows: Vec<T>) -> FetchResult<Vec<T>> {
    if rows.is_empty() {
        FetchResult::Empty
    } else {
        FetchResult::Fresh(rows)
    }
}

/// Turn a parser's `Result` into a `FetchResult` (an `Err` becomes `Failed` without partial
/// data). Lets parsers use `?` internally.
pub fn from_result<T>(result: Result<FetchResult<T>>) -> FetchResult<T> {
    result.unwrap_or_else(FetchResult::failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGIN: &str = r#"<form id="frmLogin" method="post"><input name="txtRegNumber"></form>"#;

    #[test]
    fn classifies_responses() {
        assert_eq!(classify(404, b""), PageState::SessionExpired);
        assert_eq!(classify(404, b" \r\n"), PageState::SessionExpired);
        assert_eq!(classify(200, LOGIN.as_bytes()), PageState::SessionExpired);
        assert_eq!(classify(404, b"<h1>Not Found</h1>"), PageState::NotFound);
        assert_eq!(classify(200, b"<table></table>"), PageState::Ok);
        assert_eq!(classify(400, b"bad"), PageState::Unexpected(400));
    }

    #[test]
    fn validation_maps_to_errors() {
        assert_eq!(validate_parts("p", 404, b""), Err(Error::SessionExpired));
        assert!(matches!(
            validate_parts("p", 404, b"x"),
            Err(Error::LayoutChanged { .. })
        ));
        assert_eq!(validate_parts("p", 200, b"ok").as_deref(), Ok("ok"));
    }

    #[test]
    fn decodes_latin1_fallback() {
        assert_eq!(decode_body(b"caf\xe9"), "café");
        assert_eq!(decode_body("café".as_bytes()), "café");
    }

    #[test]
    fn markers_are_checked() {
        assert!(
            require_markers("p", "<TABLE id=x>Course Code", &["course code", "<table"]).is_ok()
        );
        let err = require_markers("p", "<div>", &["Course Code"]).unwrap_err();
        assert_eq!(
            err,
            Error::LayoutChanged {
                page: "p".into(),
                detail: "marker not found: Course Code".into()
            }
        );
    }

    #[test]
    fn empty_rows_are_empty_not_failed() {
        assert_eq!(rows_or_empty::<u8>(vec![]), FetchResult::Empty);
        assert_eq!(rows_or_empty(vec![1]), FetchResult::Fresh(vec![1]));
    }

    #[test]
    fn logout_is_a_session_action() {
        assert!(is_session_action("usermanager/Logout.jsp"));
        assert!(!is_session_action("usermanager/home.jsp"));
    }
}
