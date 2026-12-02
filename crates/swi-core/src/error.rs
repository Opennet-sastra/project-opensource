use thiserror::Error;

/// Convenience alias used across the scraper crates.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong while talking to the portal.
///
/// Variants carry enough context to show a useful message without leaking credentials,
/// cookies or student data: never put those in a `context` or `detail` string.
///
/// Serializes (externally tagged) so examples and apps can print or log a result as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Error, serde::Serialize)]
#[non_exhaustive]
pub enum Error {
    /// Connection, DNS, TLS or other transport failure.
    #[error("network error while {context}: {detail}")]
    Network {
        /// What the crate was doing, e.g. `"fetching captcha"`.
        context: String,
        /// Transport-level description (no URLs with secrets).
        detail: String,
    },
    /// A request exceeded its time limit.
    #[error("request timed out while {context}")]
    Timeout {
        /// What the crate was doing.
        context: String,
    },
    /// The session cookie is no longer accepted; log in again.
    #[error("session expired")]
    SessionExpired,
    /// The portal rejected the login. It uses this same message for a wrong captcha, so it may
    /// mean the captcha answer was wrong rather than the password.
    #[error("login rejected: invalid register number or password (or wrong captcha)")]
    InvalidCredentials,
    /// The captcha answer was rejected.
    #[error("wrong captcha")]
    WrongCaptcha,
    /// The portal answered with a server error or maintenance page.
    #[error("{}", portal_down_message(*.status))]
    PortalDown {
        /// HTTP status, when there was one.
        status: Option<u16>,
    },
    /// The portal is up but did not serve a captcha image (e.g. an empty 200 response).
    #[error("the portal isn't serving captcha images right now; try again later")]
    CaptchaUnavailable,
    /// The page no longer has the structure the parser expects.
    #[error("page layout changed in {page}: {detail}")]
    LayoutChanged {
        /// Module / page name.
        page: String,
        /// Which marker was missing.
        detail: String,
    },
    /// The layout looked right but a value could not be parsed.
    #[error("could not parse {page}: {detail}")]
    Parse {
        /// Module / page name.
        page: String,
        /// What failed (field name, not the field value).
        detail: String,
    },
    /// The portal asked us to slow down.
    #[error("rate limited by the portal")]
    RateLimited {
        /// Seconds to wait, when the portal said.
        retry_after_secs: Option<u64>,
    },
    /// The portal refused access to a page for a logged-in session.
    #[error("access denied to {page}")]
    AccessDenied {
        /// Module / page name.
        page: String,
    },
    /// A login is required before this call.
    #[error("authentication required")]
    AuthenticationRequired,
    /// The caller cancelled the operation (e.g. the captcha solver gave up).
    #[error("operation cancelled")]
    Cancelled,
    /// The crate was configured incorrectly, or a request violated a safety rule
    /// (wrong host, non-HTTPS, state-changing method).
    #[error("configuration error: {0}")]
    Configuration(String),
    /// The portal returned something this crate deliberately does not handle.
    #[error("unsupported: {0}")]
    Unsupported(String),
}

fn portal_down_message(status: Option<u16>) -> String {
    match status {
        Some(code) => format!("portal is down or unavailable (status {code})"),
        None => "portal is down or unavailable".to_owned(),
    }
}

impl Error {
    /// True for failures worth retrying on an idempotent request (never for login).
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Network { .. }
                | Self::Timeout { .. }
                | Self::PortalDown { .. }
                | Self::CaptchaUnavailable
        )
    }
}
