//! **sastrakit**: the one crate an app depends on.
//!
//! It ties the portal client (`swi-portal`), the SQLite store (`sastrakit-storage`) and, later,
//! the public-site scraper together behind one cheap, cloneable handle, [`Sastrakit`]:
//!
//! * [`Sastrakit::open`]: open (or create) `data_dir/sastrakit.db` and restore the signed-in
//!   account, so cached data can be shown immediately (offline-first).
//! * [`Sastrakit::login`] / [`Sastrakit::set_parent_dob`] / [`Sastrakit::logout`].
//! * [`Sastrakit::sync`]: fetch every resource in [`SYNC_PRIORITY`] order, write it to the store,
//!   and report what changed. Sources fail independently; an expired session is renewed
//!   silently with the stored password.
//! * [`Sastrakit::subscribe`]: a stream of [`Event`]s (resource updated / failed, credentials
//!   invalid, online / offline).
//! * Typed reads such as [`Sastrakit::attendance_summary`] that never touch the network.
//!
//! ```no_run
//! # async fn demo(
//! #     vault: std::sync::Arc<dyn sastrakit::Vault>,
//! #     solver: std::sync::Arc<dyn sastrakit::CaptchaSolver>,
//! # ) -> sastrakit::Result<()> {
//! use sastrakit::{KitConfig, Sastrakit, SyncOptions};
//!
//! let kit = Sastrakit::open(KitConfig::new("/data/app"), vault, solver)?;
//! let mut events = kit.subscribe();
//! if !kit.is_logged_in() {
//!     kit.login("123456789", "password").await?;
//! }
//! let shown_now = kit.attendance_summary()?; // cached, instant
//! kit.sync(SyncOptions::default()).await?; // refresh; `events` reports what changed
//! # let _ = (shown_now, events.try_recv());
//! # Ok(()) }
//! ```
//!
//! # One import root
//!
//! Everything an app needs is re-exported here: the storage views and records
//! (`AttendanceView`, `ChangeSet`, `Resource`, `StudentId`, ...), the portal types
//! (`CaptchaSolver`, `ClientConfig`, `PortalKind`, ...; the portal error is [`PortalError`]),
//! and the whole lower crates as [`storage`] and [`portal`] for anything rarer.
//!
//! # Adding a page
//!
//! See [`registry`]: implement [`PortalResource`] for the page and add one line to
//! [`Registry::builtin`].

mod academics;
mod academics_extra;
mod attendance;
mod error;
mod event;
mod fees;
mod kit;
mod public;
mod reads;
pub mod registry;
mod sync;

pub use attendance::HostelLogRange;
pub use error::{Error, Result};
pub use event::{ErrorKind, Event, SyncReport};
pub use kit::{KitConfig, Sastrakit, DB_FILE, DEFAULT_PARENT_RESOURCES};
pub use registry::{PortalResource, PublicResource, Registry};
pub use sync::{SyncOptions, SYNC_PRIORITY};

// ── re-exports: one import root for apps ────────────────────────────────────

/// The storage crate, for APIs not re-exported at the root.
pub use sastrakit_storage as storage;
/// The portal client crate, for writing [`PortalResource`] impls and other low-level use.
pub use swi_portal as portal;

pub use chrono::NaiveDate;

#[cfg(feature = "os-vault")]
pub use sastrakit_vault::{OsVault, VaultConfig};
// Views, records, `Resource`, `ChangeSet`, `Store`, `Vault`, ... (the crate's own `Error` and
// `Result` shadow the storage ones; use `storage::Error` / [`StorageError`] for those).
pub use sastrakit_storage::Error as StorageError;
pub use sastrakit_storage::*;
pub use swi_core::{
    CaptchaImage, CaptchaSolver, ClientConfig, Credentials, Error as PortalError, FetchResult,
    HttpClient, HttpMethod, HttpRequest, HttpResponse, PortalKind, Raw, RetryPolicy, Secret,
    Session,
};
pub use swi_portal::{Page, PageId, PortalClient};
