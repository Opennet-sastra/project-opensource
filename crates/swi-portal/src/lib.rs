//! Read-only client for the SASTRA Web Interface (SWI): the student portal (`/sastrapwi/`) and
//! the parent portal (`/sastraparentweb/`), chosen with [`PortalKind`].
//!
//! Everything runs on the caller's machine and talks only to `webstream.sastra.edu`.
//!
//! * [`PortalClient`]: login, [`Session`] handling, expiry detection, logout, and page fetches.
//! * [`engine`]: the fetch → validate → parse → [`FetchResult`] pipeline and its rules.
//! * [`parse`]: pure HTML/text/date/money/course-code helpers for parsers.
//! * [`modules`]: the [`Page`] trait, the [`PageId`] registry, and the page-module template.
//!
//! ```no_run
//! # async fn demo(solver: &dyn swi_portal::CaptchaSolver) -> swi_portal::Result<()> {
//! use swi_portal::{ClientConfig, Credentials, PortalClient};
//!
//! let client = PortalClient::new(ClientConfig::default())?;
//! let session = client.login(&Credentials::new("REG_NO", "PASSWORD"), solver).await?;
//! client.check_session(&session).await?;
//! client.logout(&session).await?;
//!
//! // Parent portal: same API, password is the date of birth (DDMMYYYY).
//! let parent = PortalClient::new_for(swi_portal::PortalKind::Parent, ClientConfig::default())?;
//! # let _ = parent;
//! # Ok(()) }
//! ```

mod auth;
mod client;
pub mod engine;
pub mod http;
pub mod modules;
pub mod parse;

pub use client::{PortalClient, RawPage};
pub use engine::PageState;
pub use modules::{Page, PageId};
pub use swi_core::{
    CaptchaImage, CaptchaSolver, ClientConfig, Credentials, Error, FetchResult, HttpClient,
    HttpMethod, HttpRequest, HttpResponse, PortalKind, Raw, Result, RetryPolicy, Secret, Session,
};
