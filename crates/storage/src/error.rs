//! Error type for the storage crate.

/// Result alias used throughout the crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong in the store.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// SQLite reported an error (constraint violation, I/O, ...).
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// JSON (de)serialisation failed.
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),

    /// The database was written by a newer build of this crate.
    #[error("database schema version {found} is newer than supported version {supported}")]
    SchemaTooNew { found: i64, supported: i64 },

    /// Two input rows of one write share the same natural key (a parser bug).
    #[error("duplicate key {key:?} in {resource} input")]
    DuplicateKey { resource: &'static str, key: String },

    /// An input row lies outside the slice a scoped write replaces (a fee due of another
    /// `source`, a hostel log outside the date range): a caller bug.
    #[error("row {key:?} is outside the scope of the {resource} write")]
    OutOfScope { resource: &'static str, key: String },

    /// The student id does not exist (e.g. after `wipe`).
    #[error("unknown student id {0}")]
    UnknownStudent(i64),

    /// A stored value could not be decoded (e.g. a malformed date).
    #[error("corrupt stored value: {0}")]
    Corrupt(String),

    /// The app-supplied [`Vault`](crate::Vault) failed. The message never contains the secret.
    #[error("vault: {0}")]
    Vault(String),
}
