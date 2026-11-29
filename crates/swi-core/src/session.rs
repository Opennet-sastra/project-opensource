use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

/// An authenticated portal session.
///
/// Opaque and serializable so an app may keep it (in secure storage) and restore it later.
/// The cookie values are credentials: treat the serialized form as a secret.
#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    cookies: BTreeMap<String, String>,
    issued_at: DateTime<FixedOffset>,
}

impl Session {
    /// Build a session from cookies. Used by the auth flow.
    pub fn new(cookies: BTreeMap<String, String>, issued_at: DateTime<FixedOffset>) -> Self {
        Self { cookies, issued_at }
    }

    /// When the login completed (IST).
    pub fn issued_at(&self) -> DateTime<FixedOffset> {
        self.issued_at
    }

    /// Record that the login completed now (IST).
    pub fn mark_issued(&mut self, at: DateTime<FixedOffset>) {
        self.issued_at = at;
    }

    /// Cookie name/value pairs to send with requests.
    pub fn cookies(&self) -> impl Iterator<Item = (&str, &str)> {
        self.cookies.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Replace or add a cookie the portal rotated.
    pub fn set_cookie(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.cookies.insert(name.into(), value.into());
    }

    /// `Cookie` header value, or `None` when empty.
    pub fn cookie_header(&self) -> Option<String> {
        if self.cookies.is_empty() {
            return None;
        }
        Some(
            self.cookies
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field(
                "cookies",
                &format_args!("<{} redacted>", self.cookies.len()),
            )
            .field("issued_at", &self.issued_at)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ist;
    use chrono::TimeZone;

    fn sample() -> Session {
        let mut c = BTreeMap::new();
        c.insert("JSESSIONID".to_string(), "SECRETVALUE".to_string());
        Session::new(c, ist().with_ymd_and_hms(2026, 1, 1, 9, 0, 0).unwrap())
    }

    #[test]
    fn debug_redacts_cookies() {
        assert!(!format!("{:?}", sample()).contains("SECRETVALUE"));
    }

    #[test]
    fn header_and_roundtrip() {
        let s = sample();
        assert_eq!(s.cookie_header().unwrap(), "JSESSIONID=SECRETVALUE");
        let json = serde_json_roundtrip(&s);
        assert_eq!(json.cookie_header(), s.cookie_header());
    }

    fn serde_json_roundtrip(s: &Session) -> Session {
        let text = serde_json::to_string(s).unwrap();
        serde_json::from_str(&text).unwrap()
    }
}
