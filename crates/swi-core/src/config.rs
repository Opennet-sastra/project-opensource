use std::time::Duration;

/// Retry rules for transient failures on read-only requests. Login is never retried by this
/// policy: a wrong password must not be repeated (account lockout), and captcha retries are
/// governed by [`ClientConfig::captcha_attempts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total tries including the first (1 = no retry).
    pub max_attempts: u32,
    /// Delay before the first retry; doubles each time.
    pub base_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(800),
        }
    }
}

/// Behaviour knobs. Defaults are polite: one request at a time, spaced out, honest User-Agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientConfig {
    /// Time allowed to establish a connection.
    pub connect_timeout: Duration,
    /// Time allowed for one whole request.
    pub request_timeout: Duration,
    /// Minimum gap between two requests to the portal.
    pub min_request_interval: Duration,
    /// Extra random delay (0..=jitter) added to the gap.
    pub jitter: Duration,
    /// `User-Agent` header. Keep it honest; identify the library, not a browser.
    pub user_agent: String,
    /// Retry rules for read-only requests.
    pub retry: RetryPolicy,
    /// How many login submissions one call may make before giving up (default 1).
    ///
    /// The portal reports a wrong captcha as "Invalid Register Number or Password", so a rejected
    /// attempt cannot be blamed on either. Every extra attempt may count toward an account
    /// lockout (rule unknown), so raise this only if your solver is unreliable and tell the user.
    pub captcha_attempts: u32,
    /// Re-login automatically when the session expires. Off by default; needs stored credentials.
    pub auto_relogin: bool,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(25),
            min_request_interval: Duration::from_millis(500),
            jitter: Duration::from_millis(300),
            user_agent: format!(
                "swi-portal/{} (open-source student-data client)",
                env!("CARGO_PKG_VERSION")
            ),
            retry: RetryPolicy::default(),
            captcha_attempts: 1,
            auto_relogin: false,
        }
    }
}
