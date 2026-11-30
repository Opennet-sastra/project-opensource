//! Generic fetch -> validate pipeline shared by every page module.
//!
//! Modules never repeat these checks: status, expired-session detection, and the
//! structural-marker check that turns a changed layout into `LayoutChanged` instead of
//! silently empty data.

use crate::auth::ensure_logged_in;
use crate::http::Transport;
use swi_core::{Error, Result, Session};

/// A validated page: the user is logged in and the response is a real HTML page.
#[derive(Debug, Clone)]
pub struct Page {
    /// Path requested, relative to the portal root.
    pub path: String,
    /// Decoded body.
    pub html: String,
}

impl Page {
    /// Require every marker to be present in the HTML, otherwise `LayoutChanged`.
    pub fn require_markers(&self, markers: &[&str]) -> Result<()> {
        for marker in markers {
            if !self.html.contains(marker) {
                return Err(Error::LayoutChanged {
                    page: self.path.clone(),
                    detail: format!("expected marker `{marker}` not found"),
                });
            }
        }
        Ok(())
    }
}

/// GET `path` with `session` and validate the response.
pub(crate) async fn fetch_page(
    transport: &Transport,
    session: &mut Session,
    path: &str,
) -> Result<Page> {
    let response = transport.get(path, session).await?;
    ensure_logged_in(&response)?;
    if response.status != 200 {
        return Err(Error::PortalDown {
            status: Some(response.status),
        });
    }
    Ok(Page {
        path: path.to_owned(),
        html: response.text(),
    })
}

/// An image downloaded from the portal (for example the profile photo).
#[derive(Debug, Clone)]
pub struct Image {
    /// MIME type from the response, e.g. `image/jpeg`.
    pub mime: String,
    /// Raw bytes.
    pub bytes: Vec<u8>,
}

/// GET an image with the session. Fails with `LayoutChanged` if the response is not an image.
pub(crate) async fn fetch_image(
    transport: &Transport,
    session: &mut Session,
    path: &str,
) -> Result<Image> {
    let response = transport.get(path, session).await?;
    ensure_logged_in(&response)?;
    let mime = response
        .header("content-type")
        .and_then(|v| v.split(';').next())
        .map_or_else(String::new, |v| v.trim().to_ascii_lowercase());
    if response.status != 200 || !mime.starts_with("image/") || response.body.is_empty() {
        return Err(Error::LayoutChanged {
            page: path.to_owned(),
            detail: format!("expected an image, got status {} `{mime}`", response.status),
        });
    }
    Ok(Image {
        mime,
        bytes: response.body,
    })
}
