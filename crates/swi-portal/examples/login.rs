//! Manual verification: log in, confirm the session, log out.
//!
//! ```text
//! SWI_REG_NO=... SWI_PASSWORD=... cargo run -p swi-portal --example login
//! ```
//!
//! The captcha is solved by the local OCR crate. Credentials come from the environment only and
//! are never printed.

use async_trait::async_trait;
use swi_portal::{CaptchaImage, CaptchaSolver, ClientConfig, Credentials, Error, PortalClient};

struct OcrSolver;

#[async_trait]
impl CaptchaSolver for OcrSolver {
    async fn solve(&self, image: &CaptchaImage, attempt: u32) -> Result<String, Error> {
        let text = captcha::solve_captcha_bytes(&image.bytes).map_err(|_| Error::Cancelled)?;
        println!("captcha attempt {attempt}: solved ({} chars)", text.len());
        Ok(text)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let (Ok(reg), Ok(pw)) = (std::env::var("SWI_REG_NO"), std::env::var("SWI_PASSWORD")) else {
        eprintln!("set SWI_REG_NO and SWI_PASSWORD");
        std::process::exit(2);
    };
    let client = PortalClient::new(ClientConfig::default()).expect("client");
    let session = match client.login(&Credentials::new(reg, pw), &OcrSolver).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("login failed: {e}");
            std::process::exit(1);
        }
    };
    println!("login ok: {session:?}");
    match client.check_session(&session).await {
        Ok(()) => println!("session check: alive"),
        Err(e) => println!("session check: {e}"),
    }
    match client.logout(&session).await {
        Ok(()) => println!("logout ok"),
        Err(e) => println!("logout failed: {e}"),
    }
    match client.check_session(&session).await {
        Err(Error::SessionExpired) => println!("after logout: SessionExpired (as expected)"),
        other => println!("after logout: {other:?}"),
    }
}
