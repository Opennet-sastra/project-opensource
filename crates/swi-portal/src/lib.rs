//! Read-only client for the SASTRA Web Interface (SWI) student portal.
//!
//! Everything runs on the caller's machine and talks only to `webstream.sastra.edu`.
//! Phase 1 provides the login flow, [`Session`] handling, expiry detection and logout.
//!
//! ```no_run
//! # async fn demo(solver: &dyn swi_portal::CaptchaSolver) -> swi_portal::Result<()> {
//! use swi_portal::{ClientConfig, Credentials, PortalClient};
//!
//! let client = PortalClient::new(ClientConfig::default())?;
//! let session = client.login(&Credentials::new("REG_NO", "PASSWORD"), solver).await?;
//! client.check_session(&session).await?;
//! client.logout(&session).await?;
//! # Ok(()) }
//! ```

mod auth;
mod client;
mod engine;
pub mod http;
pub mod modules;
pub mod parse;

pub use client::PortalClient;
pub use engine::{Image, Page};
pub use swi_core::{
    CaptchaImage, CaptchaSolver, ClientConfig, Credentials, Error, FetchResult, HttpClient,
    HttpMethod, HttpRequest, HttpResponse, Raw, Result, RetryPolicy, Secret, Session,
};
