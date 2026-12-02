//! Login, session validation and logout.
//!
//! Flow (confirmed against the live student portal, see `docs/scraper-roadmap.md` section 9; the
//! parent portal serves the identical form under `/sastraparentweb/`):
//! 1. `GET <base>/` creates a `JSESSIONID`.
//! 2. `GET stickyImg` returns the captcha PNG for that session. The first call after the cookie
//!    rotates can return an empty body; ask again with the new cookie.
//! 3. `POST <base>/` with `txtRegNumber`, `txtPwd`, `txtPA=1`, `answer`. Success is a redirect.
//! 4. `GET <PortalKind::logout_path>` ends the session.
//!
//! `txtPA=2` is the *forgot password* action and is never sent.

mod detect;

pub(crate) use detect::{classify_login_failure, is_login_page};

use crate::http::Transport;
use std::collections::BTreeMap;
use swi_core::{
    ist, CaptchaImage, CaptchaSolver, Credentials, Error, HttpResponse, Result, Session,
};

const PNG_MAGIC: &[u8] = b"\x89PNG";
const CAPTCHA_FETCH_TRIES: u32 = 4;

fn blank_session() -> Session {
    Session::new(BTreeMap::new(), chrono::Utc::now().with_timezone(&ist()))
}

/// Run the full login, retrying rejected attempts only up to `captcha_attempts` (default 1).
pub(crate) async fn login(
    transport: &Transport,
    creds: &Credentials,
    solver: &dyn CaptchaSolver,
) -> Result<Session> {
    let attempts = transport.config().captcha_attempts.max(1);
    for attempt in 1..=attempts {
        let mut session = blank_session();
        let image = fetch_captcha(transport, &mut session).await?;
        let answer = solver.solve(&image, attempt).await?;
        match submit(transport, creds, &answer, &mut session).await {
            Ok(()) => return Ok(finish(session)),
            // The portal answers a wrong captcha with the same "Invalid Register Number or
            // Password" message as a wrong password, so both are retried only when the caller
            // raised `captcha_attempts` above its default of 1.
            Err(Error::WrongCaptcha | Error::InvalidCredentials) if attempt < attempts => {
                log::info!("login rejected (attempt {attempt}/{attempts}), trying a fresh captcha");
            }
            Err(e) => return Err(e),
        }
    }
    Err(Error::WrongCaptcha)
}

fn finish(mut session: Session) -> Session {
    session.mark_issued(chrono::Utc::now().with_timezone(&ist()));
    session
}

/// Load the login page (creates the cookie), then fetch the captcha image.
async fn fetch_captcha(transport: &Transport, session: &mut Session) -> Result<CaptchaImage> {
    let page = transport.get("", session).await?;
    if !is_login_page(&page.text()) {
        return Err(Error::LayoutChanged {
            page: "login".into(),
            detail: "login form not found".into(),
        });
    }
    let mut all_empty = true;
    for n in 0..CAPTCHA_FETCH_TRIES {
        let response = transport.get(&format!("stickyImg?ms={n}"), session).await?;
        if response.body.starts_with(PNG_MAGIC) {
            return Ok(CaptchaImage {
                bytes: response.body,
            });
        }
        all_empty &= response.body.is_empty();
        log::debug!("captcha response was not an image yet (try {})", n + 1);
    }
    // The portal is reachable (the login page loaded) but serves no image: an empty body is the
    // usual symptom, so say that instead of claiming the portal is down.
    if all_empty {
        Err(Error::CaptchaUnavailable)
    } else {
        Err(Error::PortalDown { status: None })
    }
}

/// Post the login form and verify the result by loading the page it redirects to.
async fn submit(
    transport: &Transport,
    creds: &Credentials,
    answer: &str,
    session: &mut Session,
) -> Result<()> {
    let form = vec![
        ("txtRegNumber".to_owned(), creds.reg_no().to_owned()),
        ("txtPwd".to_owned(), creds.password().expose().to_owned()),
        ("txtPA".to_owned(), "1".to_owned()),
        ("answer".to_owned(), answer.trim().to_owned()),
    ];
    let response = transport.post_login(form, session).await?;
    match response.status {
        301 | 302 | 303 | 307 | 308 => {
            let target = response
                .header("location")
                .unwrap_or(transport.kind().home_path())
                .to_owned();
            let landed = transport.get(&target, session).await?;
            match ensure_logged_in(&landed) {
                Ok(()) => Ok(()),
                Err(_) => Err(Error::LayoutChanged {
                    page: "login".into(),
                    detail: "landing page after login did not load as a logged-in page".into(),
                }),
            }
        }
        200 => Err(classify_login_failure(&response.text())),
        status if status >= 500 => Err(Error::PortalDown {
            status: Some(status),
        }),
        status => Err(Error::LayoutChanged {
            page: "login".into(),
            detail: format!("unexpected status {status}"),
        }),
    }
}

/// Confirm a session still works. `Err(SessionExpired)` means log in again.
pub(crate) async fn check_session(transport: &Transport, session: &Session) -> Result<()> {
    let mut working = session.clone();
    let response = transport
        .get(transport.kind().home_path(), &mut working)
        .await?;
    ensure_logged_in(&response)
}

/// Fail with [`Error::SessionExpired`] when a response shows the session is not accepted.
///
/// Observed on the live portal: a dead or missing session gets an **empty HTTP 404** for
/// protected pages (not a redirect or the login form). The login form is also treated as expiry.
pub(crate) fn ensure_logged_in(response: &HttpResponse) -> Result<()> {
    let empty_404 = response.status == 404 && response.body.is_empty();
    if empty_404 || is_login_page(&response.text()) {
        Err(Error::SessionExpired)
    } else {
        Ok(())
    }
}

/// End the session on the server. The only session action the crate performs besides login.
pub(crate) async fn logout(transport: &Transport, session: &Session) -> Result<()> {
    let mut working = session.clone();
    let response = transport
        .get(transport.kind().logout_path(), &mut working)
        .await?;
    // A live session is answered with a redirect to the portal root; an empty 404 means it was
    // already dead.
    match response.status {
        302 | 200 => Ok(()),
        404 => Err(Error::SessionExpired),
        status => Err(Error::PortalDown {
            status: Some(status),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn empty_404_means_expired_session() {
        assert_eq!(
            ensure_logged_in(&response(404, "")),
            Err(Error::SessionExpired)
        );
    }

    #[test]
    fn login_form_means_expired_session() {
        assert_eq!(
            ensure_logged_in(&response(200, "<form id=\"frmLogin\">")),
            Err(Error::SessionExpired)
        );
    }

    #[test]
    fn real_page_is_logged_in() {
        assert_eq!(
            ensure_logged_in(&response(200, "<html>Student Home</html>")),
            Ok(())
        );
    }
}
