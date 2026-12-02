//! Public SASTRA website scrapers (sastra.edu — no login required).
//!
//! Every module follows the same shape: pure `parse_*(html) -> Result<Vec<T>, DomainError>`
//! functions that are unit-tested against `fixtures/public/`, plus thin async
//! `fetch_*` wrappers that download the page with [`public_client`].
//!
//! Modules:
//! - [`announcements`] — "Academic Updates" and "News / Events" feeds
//! - [`curriculum`]    — curriculum & syllabus (course-directory) links
//! - [`faculty`]       — faculty directory across all schools
//! - [`calendar`]      — academic calendar PDFs
//!
//! The mess menu is not published on the public site (the only "mess" link,
//! `apps.sastra.edu/messmodule/`, is a staff request form behind a login), so
//! there is no scraper for it.

pub mod announcements;
pub mod calendar;
pub mod curriculum;
pub(crate) mod dates;
pub mod faculty;

#[cfg(test)]
mod tests;

use domain::{DomainError, PublicData, PublicSource};
use html_scraper::{ElementRef, Selector};
use reqwest::{
    header::{HeaderMap, HeaderValue},
    redirect::Policy,
    Certificate, Client, Url,
};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

pub const SASTRA_BASE: &str = "https://www.sastra.edu";
pub const APPS_BASE: &str = "https://apps.sastra.edu";
pub const PUBLIC_UA: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 9) \
                             AppleWebKit/537.36 (KHTML, like Gecko) \
                             Chrome/135.0.0.0 Mobile Safari/537.36 \
                             NUTS/1.0 (sastra student app)";

/// Root CA of the `*.sastra.edu` certificate chain
/// (leaf → `GeoTrust TLS RSA CA G1` → `DigiCert Global Root G2`).
///
/// Added as an *extra* trust anchor on top of the platform store: on Android,
/// OpenSSL (native-tls) does not find the system CA directory, so without it
/// every handshake would fail verification there. Verification stays on.
/// SHA-256 fingerprint:
/// `CB:3C:CB:B7:60:31:E5:E0:13:8F:8D:D3:9A:23:F9:DE:47:FF:C3:5E:43:C1:14:4C:EA:27:D4:6A:5A:B1:CB:5F`
/// (valid until 2038-01-15).
const SASTRA_ROOT_CA_PEM: &[u8] = include_bytes!("../../certs/digicert-global-root-g2.pem");

/// Build a lightweight HTTP client for public (unauthenticated) requests.
pub fn public_client() -> Client {
    let mut headers = HeaderMap::new();
    headers.insert(
        "accept",
        HeaderValue::from_static("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
    );
    headers.insert(
        "accept-language",
        HeaderValue::from_static("en-US,en;q=0.9"),
    );

    let root = Certificate::from_pem(SASTRA_ROOT_CA_PEM).expect("bundled root CA is valid PEM");

    Client::builder()
        // TLS backend split (docs/tasks/01-public-site-tls.md):
        // www.sastra.edu only negotiates TLS 1.2 with RSA key exchange or
        // ECDHE+CBC suites, none of which rustls implements, so the handshake
        // fails with "tls handshake eof". The public site carries no
        // credentials, so it uses native-tls (vendored OpenSSL on
        // Linux/Android). Certificate and hostname verification stay ON; the
        // server sends a complete chain. The portal client (`swi-portal`)
        // carries credentials and stays on rustls; because this crate compiles
        // native-tls into the same build, it must select rustls explicitly
        // with `.use_rustls_tls()` (reqwest otherwise defaults to native-tls).
        .use_native_tls()
        .add_root_certificate(root)
        // 1. Force IPv4 to avoid broken AAAA routes
        .local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        // 2. Limit idle/active pool pressure on sastra.edu's server
        .pool_max_idle_per_host(2)
        .http1_only()
        .redirect(Policy::limited(5))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .default_headers(headers)
        .user_agent(PUBLIC_UA)
        .build()
        .expect("failed to build public HTTP client")
}

/// Concrete implementation of [`PublicSource`] for the SASTRA public website.
#[derive(Clone)]
pub struct SastraPublicSource {
    client: Client,
}

impl Default for SastraPublicSource {
    fn default() -> Self {
        Self::new()
    }
}

impl SastraPublicSource {
    pub fn new() -> Self {
        Self {
            client: public_client(),
        }
    }

    /// The underlying HTTP client, for calling individual `fetch_*` functions.
    pub fn client(&self) -> &Client {
        &self.client
    }

    /// Fetch all public data concurrently and return a combined [`PublicData`].
    ///
    /// Individual section failures are logged but do not abort the whole fetch —
    /// the caller always gets a (possibly partial) result.
    pub async fn fetch_public_data(&self) -> Result<PublicData, DomainError> {
        let (announcements_res, curriculum_res, faculty_res, calendar_res) = tokio::join!(
            announcements::fetch_all(&self.client),
            curriculum::fetch_curriculum(&self.client),
            faculty::fetch_all_faculty(&self.client),
            calendar::fetch_calendar(&self.client),
        );

        let (academic_updates, news_events) = announcements_res.unwrap_or_else(|e| {
            log::warn!("announcements failed: {e}");
            (Vec::new(), Vec::new())
        });

        Ok(PublicData {
            academic_updates,
            news_events,
            curriculum: or_warn("curriculum", curriculum_res),
            faculty: or_warn("faculty", faculty_res),
            calendar: or_warn("calendar", calendar_res),
        })
    }
}

impl PublicSource for SastraPublicSource {
    async fn fetch_public_data(&self) -> Result<PublicData, DomainError> {
        Self::fetch_public_data(self).await
    }
}

fn or_warn<T>(section: &str, res: Result<Vec<T>, DomainError>) -> Vec<T> {
    res.unwrap_or_else(|e| {
        log::warn!("{section} failed: {e}");
        Vec::new()
    })
}

// ── Shared helpers ──────────────────────────────────────────────────────────

/// Fetch a page and check its HTTP status before parsing.
pub(crate) async fn fetch_page(client: &Client, url: &str) -> Result<String, DomainError> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| DomainError::Network(format!("GET {url}: {error}")))?;

    let status = response.status();
    if !status.is_success() {
        // The server answered, so this is not a connectivity problem.
        return Err(DomainError::Http {
            status: status.as_u16(),
            detail: format!("GET {url}: HTTP {status}"),
        });
    }

    let body = response
        .text()
        .await
        .map_err(|error| DomainError::Network(format!("read body {url}: {error}")))?;

    log::debug!("HTTP {status} from {url}, body size: {} bytes", body.len());
    Ok(body)
}

/// Parse a static CSS selector.
pub(crate) fn sel(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|e| panic!("invalid static selector {css:?}: {e:?}"))
}

/// Resolve `href` against `base` into an absolute URL.
///
/// Backslashes (used by some apps.sastra.edu links) become `/`, and spaces are
/// percent-encoded. Returns `None` for empty, fragment-only, `javascript:` and
/// `mailto:` links.
pub(crate) fn absolute_url(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty()
        || href.starts_with('#')
        || href.starts_with("javascript:")
        || href.starts_with("mailto:")
    {
        return None;
    }
    let href = href.replace('\\', "/");
    let base = Url::parse(base).ok()?;
    base.join(&href).ok().map(String::from)
}

/// Collapse runs of whitespace and undo the site's double HTML escaping
/// (`&amp;amp;` arrives as `&amp;` after parsing).
pub(crate) fn clean_text(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&amp;", "&")
}

/// All text inside `el`, cleaned with [`clean_text`].
pub(crate) fn element_text(el: &ElementRef<'_>) -> String {
    clean_text(&el.text().collect::<Vec<_>>().join(" "))
}
