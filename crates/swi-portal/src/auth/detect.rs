use swi_core::Error;

/// True when HTML is the portal's login form (an expired session is served this with HTTP 200).
pub(crate) fn is_login_page(html: &str) -> bool {
    html.contains("id=\"frmLogin\"") || html.contains("name=\"txtRegNumber\"")
}

/// Text of the portal's server-side error box (`<div class="ui-state-error msg-box">`).
///
/// The login page's own JavaScript always contains strings like "Invalid captcha!", so only
/// this box may be inspected, never the whole page.
fn error_box_text(html: &str) -> Option<String> {
    let marker = html.find("class=\"ui-state-error msg-box\"")?;
    let rest = &html[marker..];
    let open_end = rest.find('>')? + 1;
    let body = &rest[open_end..];
    let close = body.find("</div>")?;
    let text = body[..close]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

/// Map the HTML the portal returns on a rejected login to an error.
///
/// Anything unrecognised is reported as a layout change rather than guessed at. The portal
/// appears to check credentials before the captcha, so a wrong password hides the captcha result.
pub(crate) fn classify_login_failure(html: &str) -> Error {
    let Some(message) = error_box_text(html) else {
        return Error::LayoutChanged {
            page: "login".into(),
            detail: "no error message in login response".into(),
        };
    };
    let lower = message.to_ascii_lowercase();
    if lower.contains("verification code") || lower.contains("captcha") {
        Error::WrongCaptcha
    } else if lower.contains("register number") || lower.contains("password") {
        Error::InvalidCredentials
    } else {
        Error::LayoutChanged {
            page: "login".into(),
            detail: "unrecognised login error message".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_login_form() {
        assert!(is_login_page("<form id=\"frmLogin\" method=\"post\">"));
        assert!(!is_login_page("<html>dashboard</html>"));
    }

    const JS_NOISE: &str =
        "<script>alert('Invalid captcha!'); alert(\"Invalid register number!\");</script>";

    fn page_with_message(msg: &str) -> String {
        format!(
            "{JS_NOISE}<div class=\"ui-state-error msg-box\">
   Login failed, {msg}
 </div>"
        )
    }

    #[test]
    fn classifies_failures_from_the_error_box_only() {
        assert_eq!(
            classify_login_failure(&page_with_message("Invalid Register Number or Password!")),
            Error::InvalidCredentials
        );
        assert_eq!(
            classify_login_failure(&page_with_message("Invalid Verification Code!")),
            Error::WrongCaptcha
        );
        // Page JavaScript alone must never be read as a failure message.
        assert!(matches!(
            classify_login_failure(JS_NOISE),
            Error::LayoutChanged { .. }
        ));
        assert!(matches!(
            classify_login_failure(&page_with_message("account locked")),
            Error::LayoutChanged { .. }
        ));
    }
}
