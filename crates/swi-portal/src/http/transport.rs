use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use swi_core::{
    ClientConfig, Error, HttpClient, HttpMethod, HttpRequest, HttpResponse, Result, Session,
};
use tokio::sync::Mutex;

/// The only host credentials and cookies are ever sent to.
pub const HOST: &str = "webstream.sastra.edu";
/// Root of the student portal.
pub const BASE_URL: &str = "https://webstream.sastra.edu/sastrapwi/";

const MAX_REDIRECTS: usize = 5;

/// Page names that change server state. `get` refuses them even if a caller asks.
const FORBIDDEN_PATHS: &[&str] = &[
    "changepassword",
    "forgetpassword",
    "savegrievance",
    "saverequest",
];

pub(crate) struct Transport {
    http: Arc<dyn HttpClient>,
    config: ClientConfig,
    last_request: Mutex<Option<Instant>>,
}

impl Transport {
    pub(crate) fn new(http: Arc<dyn HttpClient>, config: ClientConfig) -> Self {
        Self {
            http,
            config,
            last_request: Mutex::new(None),
        }
    }

    pub(crate) fn config(&self) -> &ClientConfig {
        &self.config
    }

    /// Read-only GET of a path relative to [`BASE_URL`]. Follows redirects manually (host
    /// re-checked on every hop), stores rotated cookies in `session`, retries transient failures.
    pub(crate) async fn get(&self, path: &str, session: &mut Session) -> Result<HttpResponse> {
        let url = resolve(BASE_URL, path)?;
        let lowered = url.to_ascii_lowercase();
        if FORBIDDEN_PATHS.iter().any(|p| lowered.contains(p)) {
            return Err(Error::Configuration(
                "refusing to request a state-changing page".into(),
            ));
        }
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
        headers.push(("referer".into(), BASE_URL.into()));
        let response = self
            .send_once(HttpRequest {
                method: HttpMethod::Post,
                url: BASE_URL.into(),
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
            headers.push(("referer".into(), BASE_URL.into()));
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
