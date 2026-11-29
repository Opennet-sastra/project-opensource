use crate::{auth, http::ReqwestClient, http::Transport};
use std::sync::Arc;
use swi_core::{CaptchaSolver, ClientConfig, Credentials, HttpClient, Result, Session};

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
    /// Wrong captcha answers are retried up to [`ClientConfig::captcha_attempts`] times with a
    /// fresh captcha. A rejected register number or password is **never** retried.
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
}
