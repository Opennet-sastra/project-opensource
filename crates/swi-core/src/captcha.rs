use crate::Error;
use async_trait::async_trait;

/// A captcha image as served by the portal.
#[derive(Clone)]
pub struct CaptchaImage {
    /// Raw image bytes (PNG).
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for CaptchaImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CaptchaImage({} bytes)", self.bytes.len())
    }
}

/// Solves a captcha. Implemented by the separate captcha track (OCR) or by an app asking the user.
///
/// `attempt` starts at 1 and lets a solver switch strategy (e.g. fall back to manual entry).
/// Return [`Error::Cancelled`] to abort the login.
#[async_trait]
pub trait CaptchaSolver: Send + Sync {
    /// Return the text shown in the image.
    async fn solve(&self, image: &CaptchaImage, attempt: u32) -> Result<String, Error>;
}
