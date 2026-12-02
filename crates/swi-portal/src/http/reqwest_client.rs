use async_trait::async_trait;
use std::time::Duration;
use swi_core::{Error, HttpClient, HttpMethod, HttpRequest, HttpResponse};

/// Default [`HttpClient`] backed by `reqwest` (rustls). Does not follow redirects and keeps no
/// cookies: [`crate::http`] handles both.
#[derive(Debug, Clone)]
pub struct ReqwestClient {
    inner: reqwest::Client,
}

impl ReqwestClient {
    /// Build a client with the given timeouts and `User-Agent`.
    pub fn new(
        connect_timeout: Duration,
        request_timeout: Duration,
        user_agent: &str,
    ) -> Result<Self, Error> {
        let inner = reqwest::Client::builder()
            // Pin rustls: another crate in the build (the public-site scraper) enables
            // reqwest's native-tls, which would otherwise become the default backend.
            .use_rustls_tls()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(connect_timeout)
            .timeout(request_timeout)
            .user_agent(user_agent)
            .build()
            .map_err(|e| Error::Configuration(format!("cannot build HTTP client: {e}")))?;
        Ok(Self { inner })
    }
}

#[async_trait]
impl HttpClient for ReqwestClient {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        let mut builder = match request.method {
            HttpMethod::Get => self.inner.get(&request.url),
            HttpMethod::Post => self.inner.post(&request.url).form(&request.form),
        };
        for (k, v) in &request.headers {
            builder = builder.header(k, v);
        }
        let response = builder.send().await.map_err(map_error)?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        let body = response.bytes().await.map_err(map_error)?.to_vec();
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

fn map_error(e: reqwest::Error) -> Error {
    let e = e.without_url();
    if e.is_timeout() {
        Error::Timeout {
            context: "waiting for the portal".into(),
        }
    } else {
        Error::Network {
            context: "talking to the portal".into(),
            detail: e.to_string(),
        }
    }
}
