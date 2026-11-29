//! Login, session validation and logout.
//!
//! Flow (confirmed against the live portal, see `docs/scraper-roadmap.md` section 9):
//! 1. `GET /sastrapwi/` creates a `JSESSIONID`.
//! 2. `GET stickyImg` returns the captcha PNG for that session. The first call after the cookie
//!    rotates can return an empty body; ask again with the new cookie.
//! 3. `POST /sastrapwi/` with `txtRegNumber`, `txtPwd`, `txtPA=1`, `answer`. Success is a redirect.
//! 4. `GET Logout.jsp` ends the session.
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
/// Page used to confirm a session is alive.
pub(crate) const HOME_PATH: &str = "usermanager/home.jsp";

fn blank_session() -> Session {
    Session::new(BTreeMap::new(), chrono::Utc::now().with_timezone(&ist()))
}

/// Run the full login, retrying only wrong-captcha answers (up to `captcha_attempts`).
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
            Err(Error::WrongCaptcha) if attempt < attempts => {
                log::info!("captcha rejected (attempt {attempt}/{attempts}), trying again");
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
    for n in 0..CAPTCHA_FETCH_TRIES {
        let response = transport.get(&format!("stickyImg?ms={n}"), session).await?;
        if response.body.starts_with(PNG_MAGIC) {
            return Ok(CaptchaImage {
                bytes: response.body,
            });
        }
        log::debug!("captcha response was not an image yet (try {})", n + 1);
    }
    Err(Error::PortalDown { status: None })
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
            let target = response.header("location").unwrap_or(HOME_PATH).to_owned();
            let landed = transport.get(&target, session).await?;
            if is_login_page(&landed.text()) {
                return Err(Error::LayoutChanged {
                    page: "login".into(),
                    detail: "redirected back to the login page".into(),
                });
            }
            Ok(())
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
    let response = transport.get(HOME_PATH, &mut working).await?;
    ensure_logged_in(&response)
}

/// Fail with [`Error::SessionExpired`] when a response is really the login page.
pub(crate) fn ensure_logged_in(response: &HttpResponse) -> Result<()> {
    if is_login_page(&response.text()) {
        Err(Error::SessionExpired)
    } else {
        Ok(())
    }
}

/// End the session on the server. The only session action the crate performs besides login.
pub(crate) async fn logout(transport: &Transport, session: &Session) -> Result<()> {
    let mut working = session.clone();
    transport.get("Logout.jsp", &mut working).await?;
    Ok(())
}
