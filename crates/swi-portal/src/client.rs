use crate::{
    auth, engine,
    engine::PageState,
    http::{ReqwestClient, Transport, HOSTEL_ATTENDANCE_DATA_PATH},
    modules::{
        hostel_attendance::{self, HostelLogEntry},
        Page,
    },
};
use chrono::NaiveDate;
use std::sync::Arc;
use swi_core::{
    CaptchaSolver, ClientConfig, Credentials, Error, FetchResult, HttpClient, PortalKind, Result,
    Session,
};

/// Entry point to one portal (student or parent). Cheap to share behind an `Arc`.
///
/// Every request goes through the same safety layer whichever portal is chosen: https and
/// `webstream.sastra.edu` only, GET only (plus the login POST and the owner-approved,
/// read-only hostel attendance date filter, see [`hostel_attendance`](Self::hostel_attendance)),
/// a denylist of state-changing pages, polite pacing, and expiry detection.
pub struct PortalClient {
    transport: Transport,
}

/// A raw page as served, for capture tools. Holds student data: never log `body`.
#[derive(Clone)]
pub struct RawPage {
    /// Path that was requested (relative to the portal base).
    pub path: String,
    /// Final HTTP status after redirects.
    pub status: u16,
    /// Classification by the engine's expiry/status rules.
    pub state: PageState,
    /// Raw body bytes.
    pub body: Vec<u8>,
}

impl std::fmt::Debug for RawPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawPage")
            .field("path", &self.path)
            .field("status", &self.status)
            .field("state", &self.state)
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl PortalClient {
    /// Student-portal client using the default `reqwest` transport.
    /// Same as `new_for(PortalKind::Student, config)`.
    pub fn new(config: ClientConfig) -> Result<Self> {
        Self::new_for(PortalKind::Student, config)
    }

    /// Client for the given portal using the default `reqwest` transport.
    ///
    /// For [`PortalKind::Parent`], log in with [`Credentials::parent`] (the password is the
    /// student's date of birth as `DDMMYYYY`).
    pub fn new_for(kind: PortalKind, config: ClientConfig) -> Result<Self> {
        let http = ReqwestClient::new(
            config.connect_timeout,
            config.request_timeout,
            &config.user_agent,
        )?;
        Ok(Self::with_http_for(kind, Arc::new(http), config))
    }

    /// Student-portal client using a custom transport (tests, proxies). The host pin and
    /// read-only guard still apply.
    pub fn with_http(http: Arc<dyn HttpClient>, config: ClientConfig) -> Self {
        Self::with_http_for(PortalKind::Student, http, config)
    }

    /// Client for the given portal using a custom transport.
    pub fn with_http_for(
        kind: PortalKind,
        http: Arc<dyn HttpClient>,
        config: ClientConfig,
    ) -> Self {
        Self {
            transport: Transport::new(kind, http, config),
        }
    }

    /// Which portal this client talks to.
    pub fn kind(&self) -> PortalKind {
        self.transport.kind()
    }

    /// Log in with a register number, password and captcha solver.
    ///
    /// Makes at most [`ClientConfig::captcha_attempts`] submissions (default 1), each with a
    /// fresh captcha. The portal does not distinguish a wrong captcha from a wrong password, so
    /// a rejection is reported as `Error::InvalidCredentials` and retried only if that budget
    /// was raised.
    pub async fn login(
        &self,
        credentials: &Credentials,
        solver: &dyn CaptchaSolver,
    ) -> Result<Session> {
        auth::login(&self.transport, credentials, solver).await
    }

    /// Check that a session is still accepted. Returns `Error::SessionExpired` if not.
    pub async fn check_session(&self, session: &Session) -> Result<()> {
        auth::check_session(&self.transport, session).await
    }

    /// End the session on the portal.
    pub async fn logout(&self, session: &Session) -> Result<()> {
        auth::logout(&self.transport, session).await
    }

    /// Fetch and parse one page module through the engine
    /// (fetch → validate → [`Page::parse`]).
    ///
    /// The outer `Err` is only for call-level failures ([`Error::Cancelled`],
    /// [`Error::Configuration`]); session expiry, network trouble and layout changes come back
    /// as [`FetchResult::Failed`].
    pub async fn fetch<P: Page>(&self, session: &Session) -> Result<FetchResult<P::Output>> {
        let id = P::ID;
        engine::fetch(&self.transport, session, id.name(), id.path(), P::parse).await
    }

    /// Fetch any read-only `path` and run `parse` on the validated HTML. For pages that are not
    /// (yet) in the registry, or that take parameters. `page` names the page in errors.
    pub async fn fetch_path<T>(
        &self,
        session: &Session,
        page: &str,
        path: &str,
        parse: impl FnOnce(&str) -> FetchResult<T>,
    ) -> Result<FetchResult<T>> {
        engine::fetch(&self.transport, session, page, path, parse).await
    }

    /// Hostel check-in/out log for `from..=to` (student portal only).
    ///
    /// Sends the page's own date-filter XHR, `POST academy/HostelAttendanceInner.jsp` with
    /// `iden=1`, `hdnFromDate`, `hdnToDate`: the one read-only POST the transport allows
    /// besides login (see [`is_allowed_read_post`](crate::http::is_allowed_read_post)). The
    /// response runs through the usual validation (empty 404 / login form → session expired)
    /// and [`hostel_attendance::parse_logs`](crate::modules::hostel_attendance::parse_logs).
    /// A redirect answer is reported as `SessionExpired` (an XHR endpoint only redirects a dead
    /// session to the login page).
    ///
    /// The outer `Err` is `Configuration` for the parent portal or `from > to`.
    pub async fn hostel_attendance(
        &self,
        session: &Session,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<FetchResult<Vec<HostelLogEntry>>> {
        let name = hostel_attendance::LOGS_PAGE;
        match self.hostel_attendance_response(session, from, to).await {
            Ok(r) if (300..400).contains(&r.status) => {
                Ok(FetchResult::failed(Error::SessionExpired))
            }
            Ok(r) => Ok(engine::parse_validated(
                name,
                r.status,
                &r.body,
                hostel_attendance::parse_logs,
            )),
            Err(e @ (Error::Cancelled | Error::Configuration(_))) => Err(e),
            Err(e) => Ok(FetchResult::failed(e)),
        }
    }

    /// [`hostel_attendance`](Self::hostel_attendance) without parsing, for capture tools.
    /// `path` of the result is [`HOSTEL_ATTENDANCE_DATA_PATH`](crate::http::HOSTEL_ATTENDANCE_DATA_PATH).
    pub async fn hostel_attendance_raw(
        &self,
        session: &Session,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<RawPage> {
        let response = self.hostel_attendance_response(session, from, to).await?;
        Ok(RawPage {
            path: HOSTEL_ATTENDANCE_DATA_PATH.to_owned(),
            status: response.status,
            state: engine::classify(response.status, &response.body),
            body: response.body,
        })
    }

    async fn hostel_attendance_response(
        &self,
        session: &Session,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<swi_core::HttpResponse> {
        if self.kind() != PortalKind::Student {
            return Err(Error::Configuration(
                "hostel attendance exists on the student portal only".into(),
            ));
        }
        if from > to {
            return Err(Error::Configuration(
                "hostel attendance range starts after it ends".into(),
            ));
        }
        let mut working = session.clone();
        self.transport
            .post_read_form(
                HOSTEL_ATTENDANCE_DATA_PATH,
                hostel_attendance::form_fields(from, to),
                &mut working,
            )
            .await
    }

    /// GET `path` and return the raw response with its [`PageState`], without parsing. For
    /// capture tools. The denylist and logout guard still apply (as `Err(Configuration)`);
    /// transport-level failures (network, 401/403, 429, 5xx) are the `Err` too.
    pub async fn get_raw(&self, session: &Session, path: &str) -> Result<RawPage> {
        if engine::is_session_action(path) {
            return Err(Error::Configuration(
                "page fetches may not request the logout page".into(),
            ));
        }
        let mut working = session.clone();
        let response = self.transport.get(path, &mut working).await?;
        Ok(RawPage {
            path: path.to_owned(),
            status: response.status,
            state: engine::classify(response.status, &response.body),
            body: response.body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::PageId;
    use async_trait::async_trait;
    use std::sync::Mutex;
    use std::time::Duration;
    use swi_core::{HttpRequest, HttpResponse, RetryPolicy};

    /// Fake portal: answers every request with the next canned response and records URLs.
    struct Fake {
        responses: Mutex<Vec<HttpResponse>>,
        seen: Mutex<Vec<String>>,
        requests: Mutex<Vec<HttpRequest>>,
    }

    impl Fake {
        fn new(mut responses: Vec<HttpResponse>) -> Arc<Self> {
            responses.reverse();
            Arc::new(Self {
                responses: Mutex::new(responses),
                seen: Mutex::new(Vec::new()),
                requests: Mutex::new(Vec::new()),
            })
        }
        fn seen(&self) -> Vec<String> {
            self.seen.lock().unwrap().clone()
        }
        fn requests(&self) -> Vec<HttpRequest> {
            self.requests.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl HttpClient for Fake {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
            self.requests.lock().unwrap().push(request.clone());
            self.seen.lock().unwrap().push(request.url);
            self.responses.lock().unwrap().pop().ok_or(Error::Network {
                context: "test".into(),
                detail: "no more canned responses".into(),
            })
        }
    }

    fn ok(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn fast() -> ClientConfig {
        ClientConfig {
            min_request_interval: Duration::ZERO,
            jitter: Duration::ZERO,
            retry: RetryPolicy {
                max_attempts: 1,
                base_delay: Duration::ZERO,
            },
            ..ClientConfig::default()
        }
    }

    fn session() -> Session {
        let mut s = Session::new(
            std::collections::BTreeMap::new(),
            chrono::Utc::now().fixed_offset(),
        );
        s.set_cookie("JSESSIONID", "X");
        s
    }

    /// Test page: requires a `<table class="rows">` marker and returns its cell texts.
    struct Rows;
    impl Page for Rows {
        const ID: PageId = PageId::Hostel;
        type Output = Vec<String>;
        fn parse(html: &str) -> FetchResult<Vec<String>> {
            let name = Self::ID.name();
            let doc = crate::parse::document(html);
            match engine::require_selector(name, &doc, "table.rows") {
                Ok(t) => engine::rows_or_empty(
                    crate::parse::table_rows(t).into_iter().flatten().collect(),
                ),
                Err(e) => FetchResult::failed(e),
            }
        }
    }

    async fn run(responses: Vec<HttpResponse>) -> (Result<FetchResult<Vec<String>>>, Vec<String>) {
        let fake = Fake::new(responses);
        let client = PortalClient::with_http(fake.clone(), fast());
        let r = client.fetch::<Rows>(&session()).await;
        (r, fake.seen())
    }

    #[tokio::test]
    async fn engine_parses_a_valid_page() {
        let (r, seen) = run(vec![ok(
            200,
            "<table class=rows><tr><td>A&nbsp;1</td></tr></table>",
        )])
        .await;
        assert_eq!(r.unwrap(), FetchResult::Fresh(vec!["A 1".to_owned()]));
        assert_eq!(
            seen,
            ["https://webstream.sastra.edu/sastrapwi/resource/StudentDetailsResources.jsp?resourceid=3"]
        );
    }

    #[tokio::test]
    async fn engine_reports_empty_for_valid_page_without_rows() {
        let (r, _) = run(vec![ok(200, "<table class=rows></table>")]).await;
        assert_eq!(r.unwrap(), FetchResult::Empty);
    }

    #[tokio::test]
    async fn engine_reports_layout_change_not_empty() {
        let (r, _) = run(vec![ok(200, "<div>maintenance</div>")]).await;
        assert!(matches!(
            r.unwrap().error(),
            Some(Error::LayoutChanged { .. })
        ));
    }

    #[tokio::test]
    async fn engine_detects_expiry() {
        let (r, _) = run(vec![ok(404, "")]).await;
        assert_eq!(r.unwrap(), FetchResult::failed(Error::SessionExpired));
        let (r, _) = run(vec![ok(200, r#"<form id="frmLogin">"#)]).await;
        assert_eq!(r.unwrap(), FetchResult::failed(Error::SessionExpired));
        // Redirect to the login page is also expiry.
        let redirect = HttpResponse {
            status: 302,
            headers: vec![("location".into(), "/sastrapwi/".into())],
            body: Vec::new(),
        };
        let (r, seen) = run(vec![redirect, ok(200, r#"<input name="txtRegNumber">"#)]).await;
        assert_eq!(r.unwrap(), FetchResult::failed(Error::SessionExpired));
        assert_eq!(seen.len(), 2);
    }

    #[tokio::test]
    async fn engine_maps_server_errors_into_failed() {
        let (r, _) = run(vec![ok(503, "")]).await;
        assert_eq!(
            r.unwrap(),
            FetchResult::failed(Error::PortalDown { status: Some(503) })
        );
        let (r, _) = run(vec![ok(403, "")]).await;
        assert!(matches!(
            r.unwrap().error(),
            Some(Error::AccessDenied { .. })
        ));
    }

    struct NoSolve;
    #[async_trait]
    impl swi_core::CaptchaSolver for NoSolve {
        async fn solve(&self, _: &swi_core::CaptchaImage, _: u32) -> Result<String> {
            Ok("x".into())
        }
    }

    #[tokio::test]
    async fn empty_captcha_body_is_captcha_unavailable() {
        let mut responses = vec![ok(200, r#"<form id="frmLogin"></form>"#)];
        responses.extend((0..4).map(|_| ok(200, "")));
        let fake = Fake::new(responses);
        let client = PortalClient::with_http(fake.clone(), fast());
        let err = client
            .login(&swi_core::Credentials::new("1", "p"), &NoSolve)
            .await
            .unwrap_err();
        assert_eq!(err, Error::CaptchaUnavailable);
        assert!(err.is_transient());
        assert!(!err.to_string().contains("down"));
    }

    #[tokio::test]
    async fn non_image_non_empty_captcha_stays_portal_down() {
        let mut responses = vec![ok(200, r#"<form id="frmLogin"></form>"#)];
        responses.extend((0..4).map(|_| ok(200, "<html>oops</html>")));
        let fake = Fake::new(responses);
        let client = PortalClient::with_http(fake.clone(), fast());
        let err = client
            .login(&swi_core::Credentials::new("1", "p"), &NoSolve)
            .await
            .unwrap_err();
        assert_eq!(err, Error::PortalDown { status: None });
        assert_eq!(err.to_string(), "portal is down or unavailable");
    }

    #[tokio::test]
    async fn guarded_paths_are_refused_before_any_request() {
        let fake = Fake::new(vec![]);
        let client = PortalClient::with_http(fake.clone(), fast());
        for path in [
            "ChangePassword.jsp?hdnPageAction=0",
            "academy/StudentsGrievances.jsp",
            "usermanager/Logout.jsp",
        ] {
            let r = client
                .fetch_path(&session(), "x", path, |_| FetchResult::<()>::Empty)
                .await;
            assert!(matches!(r, Err(Error::Configuration(_))), "{path}");
            assert!(matches!(
                client.get_raw(&session(), path).await,
                Err(Error::Configuration(_))
            ));
        }
        assert_eq!(fake.seen().len(), 0);
    }

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    const INBOX: &str = r#"<table id="tblInbox"><tr><th>Date</th><th>Log Time</th><th>Status</th></tr>
        <tr><td>03-07-2030</td><td>21:05</td><td>IN</td></tr></table>"#;

    #[tokio::test]
    async fn hostel_attendance_posts_the_date_filter_only() {
        let fake = Fake::new(vec![ok(200, INBOX)]);
        let client = PortalClient::with_http(fake.clone(), fast());
        let r = client
            .hostel_attendance(&session(), ymd(2030, 7, 1), ymd(2030, 12, 31))
            .await
            .unwrap();
        let FetchResult::Fresh(rows) = r else {
            panic!("expected Fresh, got {r:?}");
        };
        assert_eq!(rows[0].date.value, ymd(2030, 7, 3));
        let reqs = fake.requests();
        assert_eq!(reqs.len(), 1);
        let req = &reqs[0];
        assert_eq!(req.method, swi_core::HttpMethod::Post);
        assert_eq!(
            req.url,
            "https://webstream.sastra.edu/sastrapwi/academy/HostelAttendanceInner.jsp"
        );
        let form: Vec<(&str, &str)> = req
            .form
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            form,
            [
                ("iden", "1"),
                ("hdnFromDate", "2030-07-01"),
                ("hdnToDate", "2030-12-31")
            ]
        );
        let header = |name: &str| {
            req.headers
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(header("x-requested-with"), Some("XMLHttpRequest"));
        assert_eq!(
            header("referer"),
            Some("https://webstream.sastra.edu/sastrapwi/academy/HostelAttendance.jsp")
        );
        assert_eq!(header("cookie"), Some("JSESSIONID=X"));
    }

    #[tokio::test]
    async fn hostel_attendance_is_refused_without_a_request() {
        let fake = Fake::new(vec![]);
        let parent = PortalClient::with_http_for(PortalKind::Parent, fake.clone(), fast());
        let r = parent
            .hostel_attendance(&session(), ymd(2030, 7, 1), ymd(2030, 7, 2))
            .await;
        assert!(matches!(r, Err(Error::Configuration(_))));
        let student = PortalClient::with_http(fake.clone(), fast());
        let r = student
            .hostel_attendance(&session(), ymd(2030, 7, 2), ymd(2030, 7, 1))
            .await;
        assert!(matches!(r, Err(Error::Configuration(_))));
        // The transport refuses any other POST, and this path with other fields.
        let good = hostel_attendance::form_fields(ymd(2030, 7, 1), ymd(2030, 7, 2));
        let mut extra = good.clone();
        extra.push(("hdnAction".into(), "save".into()));
        for (path, form) in [
            ("accounts/FeedueInner.jsp", good.clone()),
            ("academy/HostelAttendance.jsp", good.clone()),
            ("academy/StudentsGrievances.jsp", good.clone()),
            (HOSTEL_ATTENDANCE_DATA_PATH, extra),
            (HOSTEL_ATTENDANCE_DATA_PATH, Vec::new()),
        ] {
            let r = student
                .transport
                .post_read_form(path, form, &mut session())
                .await;
            assert!(matches!(r, Err(Error::Configuration(_))), "{path}");
        }
        assert!(fake.requests().is_empty());
    }

    #[tokio::test]
    async fn hostel_attendance_detects_expiry() {
        let redirect = HttpResponse {
            status: 302,
            headers: vec![("location".into(), "/sastrapwi/".into())],
            body: Vec::new(),
        };
        let fake = Fake::new(vec![
            redirect,
            ok(404, ""),
            ok(200, "<form id=\"frmLogin\">"),
        ]);
        let client = PortalClient::with_http(fake.clone(), fast());
        for _ in 0..3 {
            let r = client
                .hostel_attendance(&session(), ymd(2030, 7, 1), ymd(2030, 7, 2))
                .await
                .unwrap();
            assert_eq!(r, FetchResult::failed(Error::SessionExpired));
        }
        // The redirect was not followed.
        assert_eq!(fake.requests().len(), 3);
        let raw = PortalClient::with_http(Fake::new(vec![ok(200, INBOX)]), fast())
            .hostel_attendance_raw(&session(), ymd(2030, 7, 1), ymd(2030, 7, 2))
            .await
            .unwrap();
        assert_eq!(
            (raw.path.as_str(), raw.state),
            ("academy/HostelAttendanceInner.jsp", PageState::Ok)
        );
    }

    #[tokio::test]
    async fn redirect_to_a_forbidden_page_is_refused() {
        let redirect = HttpResponse {
            status: 302,
            headers: vec![("location".into(), "ChangePassword.jsp".into())],
            body: Vec::new(),
        };
        let fake = Fake::new(vec![redirect]);
        let client = PortalClient::with_http(fake.clone(), fast());
        let r = client.fetch::<Rows>(&session()).await;
        assert!(matches!(r, Err(Error::Configuration(_))));
        assert_eq!(fake.seen().len(), 1);
    }

    #[tokio::test]
    async fn parent_client_uses_parent_urls() {
        let fake = Fake::new(vec![ok(200, "<table class=rows></table>"), ok(302, "")]);
        let client = PortalClient::with_http_for(PortalKind::Parent, fake.clone(), fast());
        assert_eq!(client.kind(), PortalKind::Parent);
        let _ = client.fetch::<Rows>(&session()).await.unwrap();
        client.logout(&session()).await.unwrap_err(); // 302 without location
        let seen = fake.seen();
        assert!(seen[0].starts_with("https://webstream.sastra.edu/sastraparentweb/resource/"));
        assert_eq!(
            seen[1],
            "https://webstream.sastra.edu/sastraparentweb/usermanager/Logout.jsp"
        );
    }

    #[tokio::test]
    async fn raw_page_reports_state() {
        let fake = Fake::new(vec![ok(404, ""), ok(200, "<html>x</html>")]);
        let client = PortalClient::with_http(fake, fast());
        let a = client.get_raw(&session(), "nope.jsp").await.unwrap();
        assert_eq!((a.status, a.state), (404, PageState::SessionExpired));
        let b = client
            .get_raw(&session(), "usermanager/home.jsp")
            .await
            .unwrap();
        assert_eq!((b.status, b.state), (200, PageState::Ok));
        assert!(!format!("{b:?}").contains("<html>"));
    }
}
