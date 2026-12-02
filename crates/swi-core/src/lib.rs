//! Shared contracts for the SWI portal scraper.
//!
//! This crate has no networking and no HTML parsing. It defines the types every other crate
//! agrees on: [`Error`], [`FetchResult`], [`Raw`], [`Session`], [`Credentials`], [`PortalKind`],
//! the transport and captcha traits, and [`ClientConfig`].
//!
//! # Logging and redaction rules
//!
//! * Library crates log through the `log` facade only.
//! * Passwords, cookies, captcha answers and student data are never logged. [`Secret`],
//!   [`Credentials`] and [`Session`] implement `Debug` without their contents.
//! * Credentials live in memory only and are zeroed when dropped.
//!
//! # Time
//!
//! The portal shows Indian Standard Time without a zone. Parsed timestamps use
//! [`ist()`] (`+05:30`) so the zone is explicit; dates without a time are plain `NaiveDate`s.

mod captcha;
mod config;
mod error;
mod fetch;
mod http;
mod portal;
mod secret;
mod session;
mod time;

pub use captcha::{CaptchaImage, CaptchaSolver};
pub use config::{ClientConfig, RetryPolicy};
pub use error::{Error, Result};
pub use fetch::{FetchResult, Raw};
pub use http::{HttpClient, HttpMethod, HttpRequest, HttpResponse};
pub use portal::PortalKind;
pub use secret::{Credentials, Secret};
pub use session::Session;
pub use time::{ist, IST_OFFSET_SECS};
