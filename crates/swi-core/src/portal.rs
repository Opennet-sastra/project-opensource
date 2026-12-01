use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// Which SASTRA web interface a client talks to.
///
/// Both portals live on `webstream.sastra.edu`, share the same login form (`#frmLogin` with
/// `txtRegNumber`, `txtPwd`, `txtPA`, `answer`) and the same `stickyImg?ms=N` captcha, and each
/// has its own `JSESSIONID` cookie scoped to its base path. A session from one portal is not
/// valid on the other.
///
/// | Kind | Base URL | Password |
/// |---|---|---|
/// | [`Student`](Self::Student) | `https://webstream.sastra.edu/sastrapwi/` | the student's password |
/// | [`Parent`](Self::Parent) | `https://webstream.sastra.edu/sastraparentweb/` | date of birth as `DDMMYYYY` (see [`Credentials::parent`](crate::Credentials::parent)) |
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortalKind {
    /// Student Web Interface (`/sastrapwi/`). The primary source.
    #[default]
    Student,
    /// Parent Web Interface (`/sastraparentweb/`). Used as a fallback source.
    Parent,
}

impl PortalKind {
    /// Both kinds, student first.
    pub const ALL: [PortalKind; 2] = [Self::Student, Self::Parent];

    /// Absolute root URL of the portal, with a trailing slash. Relative page paths are resolved
    /// against it.
    pub const fn base_url(self) -> &'static str {
        match self {
            Self::Student => "https://webstream.sastra.edu/sastrapwi/",
            Self::Parent => "https://webstream.sastra.edu/sastraparentweb/",
        }
    }

    /// Path component of [`base_url`](Self::base_url), e.g. `/sastrapwi/`. Also the cookie path.
    pub const fn base_path(self) -> &'static str {
        match self {
            Self::Student => "/sastrapwi/",
            Self::Parent => "/sastraparentweb/",
        }
    }

    /// Page loaded after login and used to check that a session is alive (relative to the base).
    ///
    /// Student: confirmed live (`usermanager/home.jsp`). Parent: **best guess, not yet verified**;
    /// the login flow follows the redirect the portal actually sends, so a wrong guess only
    /// affects session liveness checks.
    pub const fn home_path(self) -> &'static str {
        match self {
            Self::Student | Self::Parent => "usermanager/home.jsp",
        }
    }

    /// Logout page (relative to the base). Student: confirmed live. Parent: **best guess, not yet
    /// verified**.
    pub const fn logout_path(self) -> &'static str {
        match self {
            Self::Student | Self::Parent => "usermanager/Logout.jsp",
        }
    }

    /// Short lower-case name (`"student"` / `"parent"`), e.g. for directory names.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Student => "student",
            Self::Parent => "parent",
        }
    }
}

impl fmt::Display for PortalKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PortalKind {
    type Err = crate::Error;

    /// Accepts `student`/`swi`/`sastrapwi` and `parent`/`sastraparentweb` (case-insensitive).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "student" | "swi" | "sastrapwi" => Ok(Self::Student),
            "parent" | "sastraparentweb" => Ok(Self::Parent),
            _ => Err(crate::Error::Configuration(
                "portal kind must be `student` or `parent`".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_per_kind() {
        assert_eq!(
            PortalKind::Student.base_url(),
            "https://webstream.sastra.edu/sastrapwi/"
        );
        assert_eq!(
            PortalKind::Parent.base_url(),
            "https://webstream.sastra.edu/sastraparentweb/"
        );
        for kind in PortalKind::ALL {
            assert!(kind.base_url().ends_with(kind.base_path()));
            assert!(!kind.home_path().starts_with('/'));
            assert!(!kind.logout_path().starts_with('/'));
        }
        assert_eq!(PortalKind::default(), PortalKind::Student);
    }

    #[test]
    fn parses_names() {
        assert_eq!("Parent".parse::<PortalKind>().unwrap(), PortalKind::Parent);
        assert_eq!(
            " student ".parse::<PortalKind>().unwrap(),
            PortalKind::Student
        );
        assert!("admin".parse::<PortalKind>().is_err());
        assert_eq!(PortalKind::Parent.to_string(), "parent");
    }
}
