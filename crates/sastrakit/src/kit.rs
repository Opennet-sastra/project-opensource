use crate::{attendance::HostelLogRange, registry::Registry, Error, Event, Result};
use sastrakit_storage::{CredentialKind, Resource, Store, StudentId, StudentRecord, Vault};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex, PoisonError, RwLock,
    },
};
use swi_core::{
    CaptchaSolver, ClientConfig, Credentials, Error as PortalError, HttpClient, PortalKind, Session,
};
use swi_portal::PortalClient;
use tokio::sync::broadcast;

/// File name of the database inside [`KitConfig::data_dir`].
pub const DB_FILE: &str = "sastrakit.db";
const EVENT_CAPACITY: usize = 256;

const NET_UNKNOWN: u8 = 0;
const NET_ONLINE: u8 = 1;
const NET_OFFLINE: u8 = 2;

/// Resources the parent portal serves with the same page layout as the student portal (checked
/// against captures of both portals), so the same page modules parse them. Each page group adds
/// its own block.
pub const DEFAULT_PARENT_RESOURCES: &[Resource] = &[
    // ── attendance + hostel: resources 7, 25, 3; hour-wise grid (same layout on both portals) ──
    Resource::AttendanceSummary,
    Resource::AttendanceMonthly,
    Resource::AttendanceLogs,
    Resource::Hostel,
    // `HostelLogs` is not listed: the hostel attendance pages exist on the student portal only
    // (`academy/HostelAttendance.jsp` is a 404 on the parent portal).
    // ── end attendance + hostel ──
    // ── fees: resource 12 (same layout); dues via resource 20 on the parent portal (each
    //    `fees::FeeDuesTab` keeps its own institution's rows, picked by `client.kind()`);
    //    receipts (resource 39) are student-only, so `fees::PaymentReceipts` skips them there
    //    by `client.kind()` ──
    Resource::FeeDuesSastra,
    Resource::FeeDuesHostel,
    Resource::PaymentReceipts,
    // ── end fees ──
    // ── academics: home, resources 4, 22, 23, 28, 29, timetable ──
    Resource::Profile,
    Resource::Courses,
    Resource::Timetable,
    Resource::InternalMarks,
    Resource::Grades,
    Resource::SemesterResults,
    Resource::ExamSchedule,
    // ── end academics ──
    // ── academics extras: resources 57, 61 (same layout on both portals) and 41 (the parent
    //    portal's mentor id, picked by `client.kind()`); resource 40 is part of `Courses` ──
    Resource::EndSemAssessment,
    Resource::Arrears,
    Resource::Mentor,
    // ── end academics extras ──
];

/// Settings for [`Sastrakit::open`].
#[derive(Clone)]
pub struct KitConfig {
    /// Private app data directory. Holds [`DB_FILE`]; created (owner-only) if missing.
    pub data_dir: PathBuf,
    /// Portal client behaviour (timeouts, pacing, retries). Shared by both portals.
    pub portal: ClientConfig,
    /// Custom transport (tests, proxies). `None` uses the built-in `reqwest` client.
    pub http: Option<Arc<dyn HttpClient>>,
    /// Resources the parent portal may serve when the student portal is down or its login
    /// fails (and a parent DOB is stored). Default: [`DEFAULT_PARENT_RESOURCES`].
    pub parent_resources: Vec<Resource>,
    /// Silent logins (no UI) try at most this many fresh captchas before a rejection is treated
    /// as "password changed". The portal reports a wrong captcha exactly like a wrong password,
    /// so 1 would turn every OCR miss into a "Log out" prompt; each attempt may count toward an
    /// account lockout (rule unknown), hence a small default of 3.
    pub relogin_attempts: u32,
    /// Dates the built-in [`Resource::HostelLogs`] sync asks for. Default: the current
    /// semester (IST). Applied at [`Sastrakit::open`] to the built-in entry of `registry` (a
    /// custom `HostelLogs` impl is left alone).
    pub hostel_log_range: HostelLogRange,
    /// Implemented resources. Default: [`Registry::builtin`].
    pub registry: Registry,
}

impl KitConfig {
    /// Defaults for everything but the data directory.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            portal: ClientConfig::default(),
            http: None,
            parent_resources: DEFAULT_PARENT_RESOURCES.to_vec(),
            relogin_attempts: 3,
            hostel_log_range: HostelLogRange::default(),
            registry: Registry::builtin(),
        }
    }
}

impl std::fmt::Debug for KitConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KitConfig")
            .field("data_dir", &self.data_dir)
            .field("portal", &self.portal)
            .field("custom_http", &self.http.is_some())
            .field("parent_resources", &self.parent_resources)
            .field("relogin_attempts", &self.relogin_attempts)
            .field("hostel_log_range", &self.hostel_log_range)
            .field("registry", &self.registry)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Account {
    pub(crate) student: StudentId,
    pub(crate) reg_no: String,
}

/// The app's handle to sastrakit. Cheap to clone (one `Arc`), `Send + Sync`, so it can live in
/// a Dioxus context and be moved into spawned tasks.
#[derive(Clone)]
pub struct Sastrakit {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    data_dir: PathBuf,
    pub(crate) store: Store,
    vault: Arc<dyn Vault>,
    solver: Arc<dyn CaptchaSolver>,
    student_client: PortalClient,
    parent_client: PortalClient,
    pub(crate) registry: Registry,
    pub(crate) parent_resources: Vec<Resource>,
    relogin_attempts: u32,
    account: RwLock<Option<Account>>,
    /// Live sessions; each is also stored sealed by the vault (`*_session` credentials), so a
    /// restart reuses it instead of logging in again.
    sessions: Mutex<HashMap<PortalKind, Session>>,
    pub(crate) credentials_invalid: AtomicBool,
    online: AtomicU8,
    events: broadcast::Sender<Event>,
    pub(crate) sync_lock: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for Sastrakit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sastrakit")
            .field("data_dir", &self.inner.data_dir)
            .field("logged_in", &self.is_logged_in())
            .finish_non_exhaustive()
    }
}

impl Sastrakit {
    /// Open (or create) the database at `config.data_dir/`[`DB_FILE`] and restore the account
    /// that was signed in, so reads work immediately and offline.
    ///
    /// `vault` encrypts stored secrets (Android Keystore, OS keyring); `solver` answers login
    /// captchas without UI (on-device OCR) for silent re-login.
    pub fn open(
        config: KitConfig,
        vault: Arc<dyn Vault>,
        solver: Arc<dyn CaptchaSolver>,
    ) -> Result<Self> {
        create_private_dir(&config.data_dir)?;
        let store = Store::open(config.data_dir.join(DB_FILE))?;
        let (student_client, parent_client) = match config.http {
            Some(http) => (
                PortalClient::with_http_for(
                    PortalKind::Student,
                    Arc::clone(&http),
                    config.portal.clone(),
                ),
                PortalClient::with_http_for(PortalKind::Parent, http, config.portal),
            ),
            None => (
                PortalClient::new_for(PortalKind::Student, config.portal.clone())?,
                PortalClient::new_for(PortalKind::Parent, config.portal)?,
            ),
        };
        let account = store.current_student()?.map(|s| Account {
            student: s.id,
            reg_no: s.reg_number,
        });
        let sessions = account.as_ref().map_or_else(HashMap::new, |a| {
            restore_sessions(&store, a.student, &*vault)
        });
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Ok(Self {
            inner: Arc::new(Inner {
                data_dir: config.data_dir,
                store,
                vault,
                solver,
                student_client,
                parent_client,
                registry: config
                    .registry
                    .with_hostel_log_range(config.hostel_log_range),
                parent_resources: config.parent_resources,
                relogin_attempts: config.relogin_attempts.max(1),
                account: RwLock::new(account),
                sessions: Mutex::new(sessions),
                credentials_invalid: AtomicBool::new(false),
                online: AtomicU8::new(NET_UNKNOWN),
                events,
                sync_lock: tokio::sync::Mutex::new(()),
            }),
        })
    }

    /// Receive [`Event`]s. Each receiver sees events sent after it subscribed; a slow receiver
    /// gets `RecvError::Lagged` rather than blocking the sync.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    /// The underlying store, for APIs without a delegate here (user data, settings, files,
    /// scenarios). Pair it with [`student_id`](Self::student_id). Section A–F writes are the
    /// sync engine's job; the app should only write section G (`user_*`, settings).
    pub fn store(&self) -> &Store {
        &self.inner.store
    }

    /// The signed-in student, if any.
    pub fn student_id(&self) -> Option<StudentId> {
        self.account().map(|a| a.student)
    }

    /// True when an account is signed in (possibly restored at `open`).
    pub fn is_logged_in(&self) -> bool {
        self.account().is_some()
    }

    /// True after the portal rejected the stored password during a silent re-login; portal
    /// syncs are paused until [`login`](Self::login) succeeds.
    pub fn credentials_invalid(&self) -> bool {
        self.inner.credentials_invalid.load(Ordering::Relaxed)
    }

    /// Last known connectivity: `Some(true)` online, `Some(false)` offline, `None` unknown.
    pub fn online(&self) -> Option<bool> {
        match self.inner.online.load(Ordering::Relaxed) {
            NET_ONLINE => Some(true),
            NET_OFFLINE => Some(false),
            _ => None,
        }
    }

    /// Sign in to the student portal.
    ///
    /// On success the password is stored encrypted (for silent re-login) and the student row is
    /// created. Signing in as a different register number first wipes the previous account's
    /// data. Errors are the portal's: `InvalidCredentials` (wrong password *or* captcha),
    /// network, portal down, ...
    pub async fn login(&self, reg_no: &str, password: &str) -> Result<StudentId> {
        let creds = Credentials::new(reg_no.trim(), password);
        let session = self
            .inner
            .student_client
            .login(&creds, &*self.inner.solver)
            .await
            .inspect_err(|e| self.note_error(e))?;
        self.note_online();
        let inner = &self.inner;
        let reg = creds.reg_no().to_owned();
        if inner
            .store
            .current_student()?
            .is_some_and(|s| s.reg_number != reg)
        {
            inner.store.wipe()?;
        }
        // `name: None` keeps a stored name; the real one arrives with the profile sync.
        let student = inner.store.upsert_student(&StudentRecord {
            reg_number: reg.clone(),
            ..StudentRecord::default()
        })?;
        inner.store.store_credential(
            student,
            CredentialKind::StudentPassword,
            creds.password().expose().as_bytes(),
            &*inner.vault,
        )?;
        *write_lock(&inner.account) = Some(Account {
            student,
            reg_no: reg,
        });
        lock(&inner.sessions).clear();
        self.drop_session(PortalKind::Parent);
        self.keep_session(PortalKind::Student, session);
        inner.credentials_invalid.store(false, Ordering::Relaxed);
        Ok(student)
    }

    /// Store the date of birth (encrypted) so the parent portal can serve as a fallback source.
    pub fn set_parent_dob(&self, date_of_birth: chrono::NaiveDate) -> Result<()> {
        let account = self.account().ok_or(Error::NotLoggedIn)?;
        let secret = date_of_birth.format("%d%m%Y").to_string();
        self.inner.store.store_credential(
            account.student,
            CredentialKind::ParentDob,
            secret.as_bytes(),
            &*self.inner.vault,
        )?;
        self.drop_session(PortalKind::Parent);
        Ok(())
    }

    /// Sign out: wipe everything stored locally (data, credentials, user data), forget the
    /// sessions, then end them on the portal (best effort, errors ignored).
    pub async fn logout(&self) -> Result<()> {
        let inner = &self.inner;
        *write_lock(&inner.account) = None;
        let sessions: Vec<(PortalKind, Session)> = lock(&inner.sessions).drain().collect();
        inner.credentials_invalid.store(false, Ordering::Relaxed);
        inner.store.wipe()?;
        for (kind, session) in sessions {
            if let Err(e) = self.client(kind).logout(&session).await {
                log::debug!("{kind} portal logout failed (ignored): {e}");
            }
        }
        Ok(())
    }

    // ── internals used by the sync engine ───────────────────────────────────

    pub(crate) fn account(&self) -> Option<Account> {
        self.inner
            .account
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn client(&self, kind: PortalKind) -> &PortalClient {
        match kind {
            PortalKind::Student => &self.inner.student_client,
            PortalKind::Parent => &self.inner.parent_client,
        }
    }

    pub(crate) fn emit(&self, event: Event) {
        // No receivers is fine.
        let _ = self.inner.events.send(event);
    }

    pub(crate) fn note_online(&self) {
        if self.inner.online.swap(NET_ONLINE, Ordering::Relaxed) != NET_ONLINE {
            self.emit(Event::Online);
        }
    }

    /// Update connectivity from an error: network-level failures mean offline; anything the
    /// portal answered (even an error page) means online.
    pub(crate) fn note_error(&self, error: &PortalError) {
        match error {
            PortalError::Network { .. } | PortalError::Timeout { .. } => {
                if self.inner.online.swap(NET_OFFLINE, Ordering::Relaxed) != NET_OFFLINE {
                    self.emit(Event::Offline);
                }
            }
            PortalError::Cancelled
            | PortalError::Configuration(_)
            | PortalError::Unsupported(_) => {}
            _ => self.note_online(),
        }
    }

    pub(crate) fn has_parent_dob(&self, student: StudentId) -> bool {
        // Existence check only; the plaintext is zeroed on drop.
        matches!(
            self.inner.store.load_credential(
                student,
                CredentialKind::ParentDob,
                &*self.inner.vault
            ),
            Ok(Some(_))
        )
    }

    /// Forget a session, in memory and in the store.
    pub(crate) fn drop_session(&self, kind: PortalKind) {
        lock(&self.inner.sessions).remove(&kind);
        if let Some(account) = self.account() {
            if let Err(e) = self
                .inner
                .store
                .delete_credential(account.student, session_kind(kind))
            {
                log::warn!("could not delete the stored {kind} session: {e}");
            }
        }
    }

    /// Use `session` from now on and store it sealed. A failed store only costs a login on
    /// the next launch, so it is logged, not returned.
    fn keep_session(&self, kind: PortalKind, session: Session) {
        if let Some(account) = self.account() {
            let stored = serde_json::to_vec(&session)
                .map_err(|e| e.to_string())
                .and_then(|json| {
                    let json = sastrakit_storage::Zeroizing::new(json);
                    self.inner
                        .store
                        .store_credential(
                            account.student,
                            session_kind(kind),
                            &json,
                            &*self.inner.vault,
                        )
                        .map_err(|e| e.to_string())
                });
            if let Err(e) = stored {
                log::warn!("could not store the {kind} session: {e}");
            }
        }
        lock(&self.inner.sessions).insert(kind, session);
    }

    /// The live session for `kind`, logging in silently with the stored secret if needed.
    pub(crate) async fn session_for(&self, kind: PortalKind) -> Result<Session, PortalError> {
        if let Some(s) = lock(&self.inner.sessions).get(&kind).cloned() {
            return Ok(s);
        }
        let session = self.silent_login(kind).await?;
        self.keep_session(kind, session.clone());
        Ok(session)
    }

    /// Log in with stored credentials, never asking the user. Rejections are retried with a
    /// fresh captcha up to `relogin_attempts` times, since a wrong captcha looks the same.
    async fn silent_login(&self, kind: PortalKind) -> Result<Session, PortalError> {
        let account = self.account().ok_or(PortalError::AuthenticationRequired)?;
        let cred_kind = match kind {
            PortalKind::Student => CredentialKind::StudentPassword,
            PortalKind::Parent => CredentialKind::ParentDob,
        };
        let secret = self
            .inner
            .store
            .load_credential(account.student, cred_kind, &*self.inner.vault)
            .map_err(|e| PortalError::Configuration(format!("stored credential unusable: {e}")))?
            .ok_or(PortalError::AuthenticationRequired)?;
        let password = std::str::from_utf8(&secret)
            .map_err(|_| PortalError::Configuration("stored credential is not UTF-8".into()))?;
        let creds = Credentials::new(account.reg_no, password);
        let mut last = PortalError::InvalidCredentials;
        for attempt in 1..=self.inner.relogin_attempts {
            match self.client(kind).login(&creds, &*self.inner.solver).await {
                Ok(session) => {
                    self.note_online();
                    return Ok(session);
                }
                Err(e @ (PortalError::InvalidCredentials | PortalError::WrongCaptcha)) => {
                    log::info!("silent {kind} login rejected (attempt {attempt})");
                    self.note_online();
                    last = e;
                }
                Err(e) => {
                    self.note_error(&e);
                    return Err(e);
                }
            }
        }
        Err(last)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write_lock<T>(m: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    m.write().unwrap_or_else(PoisonError::into_inner)
}

const fn session_kind(kind: PortalKind) -> CredentialKind {
    match kind {
        PortalKind::Student => CredentialKind::StudentSession,
        PortalKind::Parent => CredentialKind::ParentSession,
    }
}

/// Load the sealed sessions of `student`. Anything unreadable is dropped (and deleted): the
/// worst case is one silent login.
fn restore_sessions(
    store: &Store,
    student: StudentId,
    vault: &dyn Vault,
) -> HashMap<PortalKind, Session> {
    let mut sessions = HashMap::new();
    for kind in PortalKind::ALL {
        let cred = session_kind(kind);
        match store.load_credential(student, cred, vault) {
            Ok(Some(json)) => match serde_json::from_slice::<Session>(&json) {
                Ok(session) => {
                    sessions.insert(kind, session);
                }
                Err(_) => {
                    let _ = store.delete_credential(student, cred);
                }
            },
            Ok(None) => {}
            Err(e) => {
                log::warn!("stored {kind} session unreadable, dropping it: {e}");
                let _ = store.delete_credential(student, cred);
            }
        }
    }
    sessions
}

/// Create `dir` (owner-only on Unix: it holds student data).
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}
