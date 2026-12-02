use crate::Error;
use async_trait::async_trait;

/// HTTP methods the scraper may use. There is deliberately no `PUT`/`DELETE`/`PATCH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    /// Read-only fetch.
    Get,
    /// Only the login form and the read-only hostel attendance date filter use this; the portal
    /// layer refuses it anywhere else.
    Post,
}

/// A transport-agnostic request. The transport must **not** follow redirects or manage cookies:
/// the portal layer does both so it can inspect every hop and keep the host pin.
#[derive(Debug, Clone)]
pub struct HttpRequest {
    /// Method.
    pub method: HttpMethod,
    /// Absolute URL.
    pub url: String,
    /// Header name/value pairs.
    pub headers: Vec<(String, String)>,
    /// URL-encoded form fields for `Post`.
    pub form: Vec<(String, String)>,
}

/// A transport-agnostic response.
#[derive(Clone)]
pub struct HttpResponse {
    /// Status code.
    pub status: u16,
    /// Header name (lower-case) / value pairs; repeated headers appear repeatedly.
    pub headers: Vec<(String, String)>,
    /// Raw body.
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// First header value with this (case-insensitive) name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// All header values with this (case-insensitive) name.
    pub fn headers_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.headers
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Body decoded as UTF-8, lossily.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl std::fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Headers (Set-Cookie) and body (student data) are intentionally omitted.
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("body_len", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// Pluggable transport, so tests can mock the portal and apps can supply proxies.
#[async_trait]
pub trait HttpClient: Send + Sync {
    /// Send one request without following redirects. Map transport failures to
    /// [`Error::Network`] / [`Error::Timeout`].
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error>;
}
