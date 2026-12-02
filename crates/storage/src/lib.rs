//! SQLite storage for sastrakit.
//!
//! The app never writes SQL: it calls typed writes (`replace_*`, one per
//! scraped resource), typed reads returning view structs, the user-data API
//! (section G) and the credential API.
//!
//! ```
//! use sastrakit_storage::{content_hash, InternalMarkRow, Store, StudentRecord};
//!
//! let store = Store::open_in_memory()?;
//! let me = store.upsert_student(&StudentRecord {
//!     reg_number: "123456789".into(),
//!     name: Some("A Student".into()),
//!     current_semester: Some(5),
//!     ..Default::default()
//! })?;
//! let rows = vec![InternalMarkRow {
//!     course_code: "CSE307R01".into(),
//!     course_title: Some("Data Structures".into()),
//!     component: "Mid-term 1".into(),
//!     raw_text: "17.5".into(),
//!     marks_obtained: Some(17.5),
//!     max_marks: Some(20.0),
//! }];
//! let changes = store.replace_internal_marks(me, None, &rows, &content_hash(&rows)?)?;
//! assert!(changes.baseline);
//! assert_eq!(store.internal_marks(me)?.len(), 1);
//! # Ok::<(), sastrakit_storage::Error>(())
//! ```
//!
//! Schema: `migrations/0001_init.sql`; design notes: `docs/storage-schema.md`.

mod academics_extra;
mod error;
mod read;
mod records;
mod resource;
mod store;
mod user;
mod util;
mod vault;
mod views;
mod write;

pub use error::{Error, Result};
pub use records::*;
pub use resource::{
    ChangeEvent, ChangeKind, ChangeSet, Freshness, Resource, SyncFailure, SyncStatus,
};
pub use store::{Store, SCHEMA_VERSION};
pub use user::{AttendanceOverride, GradeScenario, NewAttendanceOverride, ScenarioItem};
pub use util::{base_code, content_hash};
pub use vault::{CredentialKind, Sealed, Vault, VaultError};
pub use views::*;
pub use zeroize::Zeroizing;

#[cfg(test)]
mod tests;
