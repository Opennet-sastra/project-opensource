use crate::{
    auth, engine,
    engine::PageState,
    http::{ReqwestClient, Transport},
    modules::Page,
};
use std::sync::Arc;
use swi_core::{
    CaptchaSolver, ClientConfig, Credentials, Error, FetchResult, HttpClient, PortalKind, Result,
    Session,
};

/// Entry point to one portal (student or parent). Cheap to share behind an `Arc`.
///
/// Every request goes through the same safety layer whichever portal is chosen: https and
/// `webstream.sastra.edu` only, GET only (plus the single login POST), a denylist of
/// state-changing pages, polite pacing, and expiry detection.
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
    }

    impl Fake {
        fn new(mut responses: Vec<HttpResponse>) -> Arc<Self> {
            responses.reverse();
            Arc::new(Self {
                responses: Mutex::new(responses),
                seen: Mutex::new(Vec::new()),
            })
        }
        fn seen(&self) -> Vec<String> {
            self.seen.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl HttpClient for Fake {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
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
