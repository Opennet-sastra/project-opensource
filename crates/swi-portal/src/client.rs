use crate::modules::profile::{self, Profile};
use crate::{auth, engine, http::ReqwestClient, http::Transport, Image, Page};
use std::sync::Arc;
use swi_core::{
    CaptchaSolver, ClientConfig, Credentials, FetchResult, HttpClient, Result, Session,
};

/// Entry point to the portal. Cheap to share behind an `Arc`.
pub struct PortalClient {
    transport: Transport,
}

impl PortalClient {
    /// Client using the default `reqwest` transport.
    pub fn new(config: ClientConfig) -> Result<Self> {
        let http = ReqwestClient::new(
            config.connect_timeout,
            config.request_timeout,
            &config.user_agent,
        )?;
        Ok(Self::with_http(Arc::new(http), config))
    }

    /// Client using a custom transport (tests, proxies). The host pin and read-only guard still apply.
    pub fn with_http(http: Arc<dyn HttpClient>, config: ClientConfig) -> Self {
        Self {
            transport: Transport::new(http, config),
        }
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

    /// Fetch one portal page (read-only GET) and validate it: expired sessions become
    /// `Error::SessionExpired`. Page modules build on this.
    pub async fn fetch_page(&self, session: &mut Session, path: &str) -> Result<Page> {
        engine::fetch_page(&self.transport, session, path).await
    }

    /// Fetch the student profile. `Err` only for call-level failures; page problems come back
    /// as `FetchResult::Failed`.
    pub async fn profile(&self, session: &mut Session) -> Result<FetchResult<Profile>> {
        match self.fetch_page(session, profile::PATH).await {
            Ok(page) => Ok(profile::parse(&page)),
            Err(e) if e.is_call_level() => Err(e),
            Err(e) => Ok(FetchResult::failed(e)),
        }
    }

    /// Download an image (such as `Profile::photo_url`) with the session. The URL must be on the
    /// portal host.
    pub async fn fetch_image(&self, session: &mut Session, url: &str) -> Result<Image> {
        engine::fetch_image(&self.transport, session, url).await
    }
}
