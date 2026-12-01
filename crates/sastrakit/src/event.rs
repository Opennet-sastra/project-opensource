use sastrakit_storage::{ChangeSet, Resource, SyncFailure};
use serde::Serialize;
use swi_core::{Error as PortalError, PortalKind};

/// What happened, for the app's UI. Received through
/// [`Sastrakit::subscribe`](crate::Sastrakit::subscribe).
///
/// Serializes externally tagged (`{"ResourceUpdated":{...}}`), so it can be logged as JSON.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub enum Event {
    /// A sync began. `resources` is the planned order (fresh ones skipped unless forced).
    SyncStarted {
        /// Resources that will be attempted.
        resources: Vec<Resource>,
    },
    /// A resource was fetched and stored. `changes.unchanged` means the content hash matched
    /// and nothing was rewritten; `changes.baseline` marks the first successful sync.
    ResourceUpdated {
        /// Which resource.
        resource: Resource,
        /// Which portal served it (`None` for public-site resources).
        portal: Option<PortalKind>,
        /// What changed, by natural key.
        changes: ChangeSet,
    },
    /// A resource could not be refreshed. Its previously stored data is kept.
    ResourceFailed {
        /// Which resource.
        resource: Resource,
        /// Category, for choosing a message.
        kind: ErrorKind,
        /// Developer-facing description (never contains secrets).
        message: String,
    },
    /// A sync ended. Carries the same report `sync` returns.
    SyncFinished(SyncReport),
    /// The portal rejected the stored password (it was probably changed). Background syncs of
    /// portal resources stop until [`login`](crate::Sastrakit::login) succeeds again; the app
    /// should offer "Log out" / "Sign in again".
    CredentialsInvalid,
    /// A request reached the portal after a network failure (or for the first time).
    Online,
    /// A request failed at the network level (no connection, DNS, timeout).
    Offline,
}

/// Coarse failure category of a resource sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ErrorKind {
    /// No connection, DNS or timeout.
    Network,
    /// The portal answered with a server error, maintenance page or rate limit.
    PortalDown,
    /// The session expired and could not be renewed.
    SessionExpired,
    /// The stored password (or parent DOB) was rejected.
    InvalidCredentials,
    /// Logging in failed for another reason (captcha cancelled, access denied, ...).
    Auth,
    /// The page no longer has the expected structure.
    LayoutChanged,
    /// A value on the page could not be parsed.
    Parse,
    /// No implementation exists for this resource yet (see [`Registry`](crate::Registry)).
    Unsupported,
    /// Writing to the local database failed.
    Storage,
    /// Anything else.
    Other,
}

impl ErrorKind {
    /// Category of a portal error.
    pub fn of(error: &PortalError) -> Self {
        match error {
            PortalError::Network { .. } | PortalError::Timeout { .. } => Self::Network,
            PortalError::PortalDown { .. } | PortalError::RateLimited { .. } => Self::PortalDown,
            PortalError::SessionExpired => Self::SessionExpired,
            PortalError::InvalidCredentials => Self::InvalidCredentials,
            PortalError::WrongCaptcha
            | PortalError::AccessDenied { .. }
            | PortalError::AuthenticationRequired
            | PortalError::Cancelled => Self::Auth,
            PortalError::LayoutChanged { .. } => Self::LayoutChanged,
            PortalError::Parse { .. } => Self::Parse,
            PortalError::Unsupported(_) => Self::Unsupported,
            _ => Self::Other,
        }
    }

    /// The `sync_state.last_status` value to record, or `None` when the attempt should not be
    /// recorded at all (unsupported resources keep `Freshness::Never` rather than `Failed`).
    pub(crate) fn sync_failure(self) -> Option<SyncFailure> {
        Some(match self {
            Self::Network => SyncFailure::NetworkError,
            Self::PortalDown => SyncFailure::PortalDown,
            Self::SessionExpired | Self::InvalidCredentials | Self::Auth => SyncFailure::AuthError,
            Self::LayoutChanged => SyncFailure::LayoutChanged,
            Self::Parse | Self::Storage | Self::Other => SyncFailure::ParseError,
            // TODO(storage): record as `unsupported` once `SyncFailure` has that variant.
            Self::Unsupported => return None,
        })
    }
}

/// Outcome of one [`Sastrakit::sync`](crate::Sastrakit::sync) call.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SyncReport {
    /// Fetched and stored (including unchanged content).
    pub updated: Vec<Resource>,
    /// Attempted and failed; old data kept.
    pub failed: Vec<(Resource, ErrorKind)>,
    /// Not attempted: still fresh (without `force`), not logged in, or stopped after
    /// [`Event::CredentialsInvalid`].
    pub skipped: Vec<Resource>,
}

impl SyncReport {
    pub(crate) fn merge(&mut self, other: SyncReport) {
        self.updated.extend(other.updated);
        self.failed.extend(other.failed);
        self.skipped.extend(other.skipped);
    }
}
