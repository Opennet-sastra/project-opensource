/// Result alias for the facade.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors returned by [`Sastrakit`](crate::Sastrakit) calls.
///
/// Sync failures of single resources are not errors: they are reported per resource through
/// [`Event::ResourceFailed`](crate::Event::ResourceFailed) and the
/// [`SyncReport`](crate::SyncReport).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The portal rejected or failed the call (wrong password, network, portal down, ...).
    #[error(transparent)]
    Portal(#[from] swi_core::Error),
    /// The local database failed.
    #[error(transparent)]
    Storage(#[from] sastrakit_storage::Error),
    /// The call needs a signed-in account; call [`login`](crate::Sastrakit::login) first.
    #[error("not logged in")]
    NotLoggedIn,
    /// Creating the data directory or the account marker failed.
    #[error("data directory: {0}")]
    Io(#[from] std::io::Error),
}
