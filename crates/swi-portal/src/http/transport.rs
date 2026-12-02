use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use swi_core::{
    ClientConfig, Error, HttpClient, HttpMethod, HttpRequest, HttpResponse, PortalKind, Result,
    Session,
};
use tokio::sync::Mutex;

/// The only host credentials and cookies are ever sent to.
pub const HOST: &str = "webstream.sastra.edu";
/// Root of the student portal (same as `PortalKind::Student.base_url()`).
pub const BASE_URL: &str = PortalKind::Student.base_url();

const MAX_REDIRECTS: usize = 5;

/// Fragments of page names that change server state or start a user-only action. A request
/// whose URL (lower-cased, on any redirect hop) contains one of these is refused, even if a
/// caller asks. Deliberately broad: a false positive only costs one page, a false negative could
/// submit a grievance, a leave request or a payment.
///
/// Logout is not listed here (the client's `logout` uses it); page fetches refuse it separately.
pub const FORBIDDEN_PATH_FRAGMENTS: &[&str] = &[
    // password change / reset (`ChangePassword.jsp`, `usermanager/ForgetPassword.jsp`)
    "password",
    // grievance read+submit page and its save handler (`academy/StudentsGrievances.jsp`)
    "grievance",
    // leave applications (`HostelStudentLeaveApplication.jsp`)
    "leaveapplication",
    "studentleave",
    // payments
    "payment",
    "paynow",
    "onlinepay",
    // fee pages (`accounts/Feedue.jsp`): gateway request/verification handlers under
    // `online/` (`CUBRequest.jsp`, `ZOHORequest.jsp`, `CUBVerification.jsp`,
    // `ZOHOVerification.jsp`, `billdeskRequest.jsp`, `billdeskVerifyMode.jsp`),
    // `accounts/PayMode.jsp`, the cancel handler `accounts/FeedueInner.jsp` (POST) and the
    // external `evarsityFeePayment/` portal. Only `Feedue.jsp` / `FeedueIndex.jsp` are read.
    "online/",
    "cubrequest",
    "zohorequest",
    "verification",
    "billdesk",
    "paymode",
    "feedueinner",
    "feepayment",
    // generic mutation handlers (`funSaveRequest`, ...)
    "saverequest",
    "save",
    "submit",
    "delete",
    "update",
    "insert",
    "upload",
];

/// Ids on the resource dispatcher page (`StudentDetailsResources.jsp?resourceid=N`) that are
/// forms, not read pages, and must never be requested:
///
/// * `8`: counseling request form (student portal).
/// * `13`: the counseling request **save** handler: a bare GET answers "Counseling Request Not
///   Saved" on the parent portal (with parameters it would submit a request).
/// * `35`: choice of examination centre (a selection form), `64`: event registration,
///   `72`: online payment acknowledgement: all actions, not read pages.
pub const FORBIDDEN_RESOURCE_IDS: &[u32] = &[8, 13, 35, 64, 72];

/// True when `url_or_path` names a page the crate must never request.
pub fn is_forbidden_path(url_or_path: &str) -> bool {
    let lowered = url_or_path.to_ascii_lowercase();
    FORBIDDEN_PATH_FRAGMENTS.iter().any(|p| lowered.contains(p))
        || resource_id(&lowered).is_some_and(|id| FORBIDDEN_RESOURCE_IDS.contains(&id))
}

/// The `resourceid` query value of a (lower-cased) URL, if any. Exact number match, so `8`
/// does not catch `80`.
fn resource_id(lowered: &str) -> Option<u32> {
    let start = lowered.find("resourceid=")? + "resourceid=".len();
    let digits: String = lowered[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn refuse_forbidden(url: &str) -> Result<()> {
    if is_forbidden_path(url) {
        Err(Error::Configuration(
            "refusing to request a state-changing page".into(),
        ))
    } else {
        Ok(())
    }
}

pub(crate) struct Transport {
    kind: PortalKind,
    http: Arc<dyn HttpClient>,
    config: ClientConfig,
    last_request: Mutex<Option<Instant>>,
}

impl Transport {
    pub(crate) fn new(kind: PortalKind, http: Arc<dyn HttpClient>, config: ClientConfig) -> Self {
        Self {
            kind,
            http,
            config,
            last_request: Mutex::new(None),
        }
    }

    pub(crate) fn config(&self) -> &ClientConfig {
        &self.config
    }

    pub(crate) fn kind(&self) -> PortalKind {
        self.kind
    }

    fn base_url(&self) -> &'static str {
        self.kind.base_url()
    }

    /// Read-only GET of a path relative to the portal's base URL. Follows redirects manually
    /// (host pin and denylist re-checked on every hop), stores rotated cookies in `session`,
    /// retries transient failures.
    pub(crate) async fn get(&self, path: &str, session: &mut Session) -> Result<HttpResponse> {
        let url = resolve(self.base_url(), path)?;
        refuse_forbidden(&url)?;
        let retry = &self.config.retry;
        let mut attempt = 1;
        loop {
            match self.get_following_redirects(&url, session).await {
                Err(e) if e.is_transient() && attempt < retry.max_attempts => {
                    let delay = retry.base_delay * 2u32.pow(attempt - 1);
                    log::debug!("transient failure, retrying in {delay:?} (attempt {attempt})");
                    tokio::time::sleep(delay).await;
                    attempt += 1;
                }
                other => return other,
            }
        }
    }

    /// One non-redirect-following POST of the login form to the portal root. Not generic on
    /// purpose: this is the only state-changing request the crate can make, and it only
    /// creates a session.
    pub(crate) async fn post_login(
        &self,
        form: Vec<(String, String)>,
        session: &mut Session,
    ) -> Result<HttpResponse> {
        let mut headers = base_headers(session);
        headers.push(("origin".into(), format!("https://{HOST}")));
        headers.push(("referer".into(), self.base_url().into()));
        let response = self
            .send_once(HttpRequest {
                method: HttpMethod::Post,
                url: self.base_url().into(),
                headers,
                form,
            })
            .await?;
        absorb_cookies(&response, session);
        Ok(response)
    }

    async fn get_following_redirects(
        &self,
        start: &str,
        session: &mut Session,
    ) -> Result<HttpResponse> {
        let mut url = start.to_owned();
        for _ in 0..=MAX_REDIRECTS {
            let mut headers = base_headers(session);
            headers.push(("referer".into(), self.base_url().into()));
            let response = self
                .send_once(HttpRequest {
                    method: HttpMethod::Get,
                    url: url.clone(),
                    headers,
                    form: Vec::new(),
                })
                .await?;
            absorb_cookies(&response, session);
            if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
                let location = response.header("location").ok_or(Error::PortalDown {
                    status: Some(response.status),
                })?;
                url = resolve(&url, location)?;
                refuse_forbidden(&url)?;
                continue;
            }
            return check_status(response);
        }
        Err(Error::PortalDown { status: None })
    }

    /// Pace, validate the URL, send, and normalise status-level failures.
    async fn send_once(&self, request: HttpRequest) -> Result<HttpResponse> {
        assert_pinned(&request.url)?;
        self.pace().await;
        let response = self.http.send(request).await?;
        if response.status >= 500 || response.status == 429 {
            return check_status(response);
        }
        Ok(response)
    }

    async fn pace(&self) {
        let mut last = self.last_request.lock().await;
        let jitter_ms = u64::try_from(self.config.jitter.as_millis()).unwrap_or(0);
        let extra = if jitter_ms == 0 {
            0
        } else {
            u64::from(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_nanos()),
            ) % (jitter_ms + 1)
        };
        let gap = self.config.min_request_interval + Duration::from_millis(extra);
        if let Some(prev) = *last {
            if let Some(wait) = gap.checked_sub(prev.elapsed()) {
                tokio::time::sleep(wait).await;
            }
        }
        *last = Some(Instant::now());
    }
}

fn base_headers(session: &Session) -> Vec<(String, String)> {
    let mut h = vec![
        (
            "accept".to_owned(),
            "text/html,application/xhtml+xml,*/*;q=0.8".to_owned(),
        ),
        ("accept-language".to_owned(), "en-US,en;q=0.9".to_owned()),
    ];
    if let Some(cookie) = session.cookie_header() {
        h.push(("cookie".into(), cookie));
    }
    h
}

fn absorb_cookies(response: &HttpResponse, session: &mut Session) {
    for line in response.headers_named("set-cookie") {
        let first = line.split(';').next().unwrap_or_default();
        if let Some((name, value)) = first.split_once('=') {
            let (name, value) = (name.trim(), value.trim());
            if !name.is_empty() && !value.is_empty() {
                session.set_cookie(name, value);
            }
        }
    }
}

fn check_status(response: HttpResponse) -> Result<HttpResponse> {
    match response.status {
        429 => Err(Error::RateLimited {
            retry_after_secs: response.header("retry-after").and_then(|v| v.parse().ok()),
        }),
        500..=599 => Err(Error::PortalDown {
            status: Some(response.status),
        }),
        401 | 403 => Err(Error::AccessDenied {
            page: "requested page".into(),
        }),
        _ => Ok(response),
    }
}

/// Resolve `target` against `base`, then require `https` and the pinned host.
fn resolve(base: &str, target: &str) -> Result<String> {
    let base =
        reqwest::Url::parse(base).map_err(|_| Error::Configuration("invalid base URL".into()))?;
    let url = base
        .join(target)
        .map_err(|_| Error::Configuration("invalid URL".into()))?;
    let url = url.to_string();
    assert_pinned(&url)?;
    Ok(url)
}

fn assert_pinned(url: &str) -> Result<()> {
    let parsed =
        reqwest::Url::parse(url).map_err(|_| Error::Configuration("invalid URL".into()))?;
    let ok = parsed.scheme() == "https"
        && parsed.host_str() == Some(HOST)
        && parsed.port().is_none()
        && parsed.username().is_empty()
        && parsed.password().is_none();
    if ok {
        Ok(())
    } else {
        Err(Error::Configuration(format!(
            "refusing to contact anything but https://{HOST}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_accepts_portal_only() {
        assert!(assert_pinned("https://webstream.sastra.edu/sastrapwi/x.jsp").is_ok());
        assert!(assert_pinned("http://webstream.sastra.edu/x").is_err());
        assert!(assert_pinned("https://evil.example/x").is_err());
        assert!(assert_pinned("https://webstream.sastra.edu.evil.example/x").is_err());
        assert!(assert_pinned("https://user@webstream.sastra.edu/x").is_err());
    }

    #[test]
    fn resolve_rejects_foreign_targets() {
        assert!(resolve(BASE_URL, "usermanager/home.jsp").is_ok());
        assert!(resolve(BASE_URL, "https://evil.example/").is_err());
        assert!(resolve(BASE_URL, "//evil.example/").is_err());
    }

    #[test]
    fn denylist_blocks_state_changing_pages() {
        for path in [
            "ChangePassword.jsp?hdnPageAction=0",
            "usermanager/ForgetPassword.jsp",
            "academy/StudentsGrievances.jsp",
            "HostelStudentLeaveApplication.jsp",
            "accounts/OnlinePayment.jsp",
            "SaveRequest.jsp",
            "x.jsp?action=submit",
            "resource/StudentDetailsResources.jsp?resourceid=8",
            "resource/StudentDetailsResources.jsp?resourceid=13",
            "resource/StudentDetailsResources.jsp?resourceid=08&x=1",
            // endpoints referenced by the fee due page's form and scripts
            "online/CUBRequest.jsp?institutionid=1&transactionids=1&regno=1",
            "online/ZOHORequest.jsp?InstitutionId=1",
            "online/CUBVerification.jsp?onlinereceiptid=1",
            "online/ZOHOVerification.jsp?receiptid=1",
            "online/billdeskRequest.jsp?transactionids=1",
            "online/billdeskVerifyMode.jsp?onlinereceiptid=1",
            "accounts/PayMode.jsp?transactionids=1",
            "accounts/FeedueInner.jsp",
            "https://webstream.sastra.edu/evarsityFeePayment/",
        ] {
            assert!(is_forbidden_path(path), "{path} should be refused");
        }
        for path in [
            "usermanager/home.jsp",
            "resource/StudentDetailsResources.jsp?resourceid=7",
            "academy/frmStudentTimetable.jsp",
            "accounts/Feedue.jsp?arg=1",
            "accounts/Feedue.jsp?arg=7",
            "accounts/FeedueIndex.jsp",
            "resource/StudentDetailsResources.jsp?resourceid=12",
            "StudentCourseRegistrationIndex.jsp",
            "HostelAttendance.jsp",
            "resource/StudentDetailsResources.jsp?resourceid=80",
            "resource/StudentDetailsResources.jsp?resourceid=18",
        ] {
            assert!(!is_forbidden_path(path), "{path} should be allowed");
        }
    }

    #[test]
    fn resolves_against_each_portal() {
        assert_eq!(
            resolve(PortalKind::Parent.base_url(), "usermanager/home.jsp").unwrap(),
            "https://webstream.sastra.edu/sastraparentweb/usermanager/home.jsp"
        );
        assert_eq!(
            resolve(PortalKind::Student.base_url(), "stickyImg?ms=0").unwrap(),
            "https://webstream.sastra.edu/sastrapwi/stickyImg?ms=0"
        );
    }

    #[test]
    fn cookies_are_absorbed_from_set_cookie() {
        let response = HttpResponse {
            status: 200,
            headers: vec![(
                "set-cookie".into(),
                "JSESSIONID=ABC; Path=/sastrapwi; Secure; HttpOnly".into(),
            )],
            body: Vec::new(),
        };
        let mut s = Session::new(
            std::collections::BTreeMap::new(),
            chrono::Utc::now().fixed_offset(),
        );
        absorb_cookies(&response, &mut s);
        assert_eq!(s.cookie_header().as_deref(), Some("JSESSIONID=ABC"));
    }
}
