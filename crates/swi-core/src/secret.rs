use std::fmt;
use zeroize::Zeroizing;

/// A string that is zeroed on drop and never printed.
#[derive(Clone)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// Wrap a secret value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    /// Reveal the value. Call only at the point of use (building a request).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Register number and password. Held in memory only; the app owns any persistence.
///
/// For the student portal the password is the student's own password ([`Credentials::new`]).
/// For the parent portal it is the student's date of birth as `DDMMYYYY`; build those with
/// [`Credentials::parent`].
#[derive(Clone)]
pub struct Credentials {
    reg_no: String,
    password: Secret,
}

impl Credentials {
    /// Build credentials from the register number and password.
    pub fn new(reg_no: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            reg_no: reg_no.into(),
            password: Secret::new(password),
        }
    }

    /// Parent-portal credentials: register number plus the student's date of birth, sent as
    /// `DDMMYYYY` (e.g. 5 March 2004 becomes `05032004`).
    pub fn parent(reg_no: impl Into<String>, date_of_birth: chrono::NaiveDate) -> Self {
        Self::new(reg_no, date_of_birth.format("%d%m%Y").to_string())
    }

    /// Register number.
    pub fn reg_no(&self) -> &str {
        &self.reg_no
    }

    /// Password, for building the login request only.
    pub fn password(&self) -> &Secret {
        &self.password
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("reg_no", &"<redacted>")
            .field("password", &self.password)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_contains_values() {
        let c = Credentials::new("123456789", "hunter2");
        let shown = format!("{c:?}");
        assert!(!shown.contains("hunter2"));
        assert!(!shown.contains("123456789"));
    }

    #[test]
    fn parent_password_is_dob_ddmmyyyy() {
        let dob = chrono::NaiveDate::from_ymd_opt(2004, 3, 5).unwrap();
        let c = Credentials::parent("123456789", dob);
        assert_eq!(c.password().expose(), "05032004");
        assert_eq!(c.reg_no(), "123456789");
    }
}
