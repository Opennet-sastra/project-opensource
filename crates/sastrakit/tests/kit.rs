//! Facade tests against a fake portal (no network).

use async_trait::async_trait;
use sastrakit::{
    content_hash, CaptchaImage, CaptchaSolver, ChangeSet, ClientConfig, ErrorKind, Event,
    FetchResult, Freshness, HttpClient, HttpMethod, HttpRequest, HttpResponse, InternalMarkRow,
    KitConfig, PortalClient, PortalError, PortalResource, PublicResource, Registry, Resource,
    RetryPolicy, Sastrakit, Sealed, Session, Store, StudentId, SyncOptions, Vault, VaultError,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::broadcast;

const BASE: &str = "https://webstream.sastra.edu/sastrapwi/";
const MARKS_PAGE: &str = "marks.jsp";
const BROKEN_PAGE: &str = "broken.jsp";

// ── fake portal ─────────────────────────────────────────────────────────────

#[derive(Default)]
struct PortalState {
    password: String,
    next_cookie: u32,
    valid: HashSet<String>,
    logins: u32,
    logouts: u32,
    /// Page path → body served to a live session.
    pages: HashMap<String, String>,
    /// Every request URL is answered with a network error.
    offline: bool,
}

/// A student portal good enough for login, expiry, pages and logout.
#[derive(Default)]
struct FakePortal(Mutex<PortalState>);

impl FakePortal {
    fn new(password: &str) -> Arc<Self> {
        let fake = Self::default();
        fake.0.lock().unwrap().password = password.into();
        Arc::new(fake)
    }
    fn page(&self, path: &str, body: &str) {
        self.0
            .lock()
            .unwrap()
            .pages
            .insert(path.into(), body.into());
    }
    fn expire_sessions(&self) {
        self.0.lock().unwrap().valid.clear();
    }
    fn set_password(&self, pw: &str) {
        self.0.lock().unwrap().password = pw.into();
    }
    fn set_offline(&self, offline: bool) {
        self.0.lock().unwrap().offline = offline;
    }
    fn logins(&self) -> u32 {
        self.0.lock().unwrap().logins
    }
    fn logouts(&self) -> u32 {
        self.0.lock().unwrap().logouts
    }
}

fn response(status: u16, headers: &[(&str, &str)], body: &[u8]) -> HttpResponse {
    HttpResponse {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        body: body.to_vec(),
    }
}

const LOGIN_FORM: &str = r#"<form id="frmLogin"><input name="txtRegNumber"></form>"#;
const LOGIN_REJECTED: &str = r#"<form id="frmLogin"></form><div class="ui-state-error msg-box">Invalid Register Number or Password!</div>"#;

#[async_trait]
impl HttpClient for FakePortal {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, PortalError> {
        let mut st = self.0.lock().unwrap();
        if st.offline {
            return Err(PortalError::Network {
                context: "test".into(),
                detail: "offline".into(),
            });
        }
        let cookie = request
            .headers
            .iter()
            .find(|(k, _)| k == "cookie")
            .and_then(|(_, v)| v.strip_prefix("JSESSIONID="))
            .map(str::to_owned);
        let path = request.url.strip_prefix(BASE).unwrap_or("?").to_owned();
        let live = cookie.as_ref().is_some_and(|c| st.valid.contains(c));
        Ok(match (request.method, path.as_str()) {
            (HttpMethod::Get, "") => {
                st.next_cookie += 1;
                let set = format!("JSESSIONID=c{}; Path=/sastrapwi", st.next_cookie);
                response(200, &[("set-cookie", &set)], LOGIN_FORM.as_bytes())
            }
            (HttpMethod::Get, p) if p.starts_with("stickyImg") => {
                response(200, &[], b"\x89PNG fake")
            }
            (HttpMethod::Post, "") => {
                let field = |name: &str| {
                    request
                        .form
                        .iter()
                        .find(|(k, _)| k == name)
                        .map(|(_, v)| v.clone())
                };
                if field("txtPwd").as_deref() == Some(st.password.as_str()) {
                    st.logins += 1;
                    if let Some(c) = cookie {
                        st.valid.insert(c);
                    }
                    response(302, &[("location", "usermanager/home.jsp")], b"")
                } else {
                    response(200, &[], LOGIN_REJECTED.as_bytes())
                }
            }
            (HttpMethod::Get, "usermanager/Logout.jsp") => {
                st.logouts += 1;
                response(302, &[("location", BASE)], b"")
            }
            (HttpMethod::Get | HttpMethod::Post, _) if !live => response(404, &[], b""),
            (HttpMethod::Get, "usermanager/home.jsp") => response(200, &[], b"<html>home</html>"),
            (HttpMethod::Get, p) => match st.pages.get(p) {
                Some(body) => response(200, &[], body.as_bytes()),
                None => response(404, &[], b"<h1>Not Found</h1>"),
            },
            // Read-only form POSTs are served from `pages` under "POST <path>", keyed with
            // the form appended as `?k=v&...` so tests can check what was sent.
            (HttpMethod::Post, p) => {
                let query: Vec<String> = request
                    .form
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                let key = format!("POST {p}?{}", query.join("&"));
                match st.pages.get(&key) {
                    Some(body) => response(200, &[], body.as_bytes()),
                    None => response(405, &[], b""),
                }
            }
        })
    }
}

// ── test resources ──────────────────────────────────────────────────────────

/// Internal marks from a page whose body is `CODE|component|marks` lines.
struct TestMarks;

#[async_trait]
impl PortalResource for TestMarks {
    type Output = Vec<InternalMarkRow>;
    type Rows = Vec<InternalMarkRow>;

    fn resource(&self) -> Resource {
        Resource::InternalMarks
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> Result<FetchResult<Self::Output>, PortalError> {
        client
            .fetch_path(session, "marks", MARKS_PAGE, |html| {
                if !html.contains("MARKS") {
                    return FetchResult::failed(PortalError::LayoutChanged {
                        page: "marks".into(),
                        detail: "marker".into(),
                    });
                }
                let rows: Vec<_> = html
                    .lines()
                    .filter_map(|l| {
                        let mut it = l.split('|');
                        let (code, comp, raw) = (it.next()?, it.next()?, it.next()?);
                        Some(InternalMarkRow {
                            course_code: code.into(),
                            course_title: None,
                            component: comp.into(),
                            raw_text: raw.into(),
                            marks_obtained: raw.parse().ok(),
                            max_marks: Some(20.0),
                        })
                    })
                    .collect();
                if rows.is_empty() {
                    FetchResult::Empty
                } else {
                    FetchResult::Fresh(rows)
                }
            })
            .await
    }

    fn to_rows(&self, output: Self::Output) -> Self::Rows {
        output
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Self::Rows,
        hash: &str,
    ) -> sastrakit::storage::Result<ChangeSet> {
        store.replace_internal_marks(student, None, rows, hash)
    }
}

/// A resource whose page always has the wrong layout.
struct Broken(Resource);

#[async_trait]
impl PortalResource for Broken {
    type Output = ();
    type Rows = Vec<InternalMarkRow>;

    fn resource(&self) -> Resource {
        self.0
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> Result<FetchResult<()>, PortalError> {
        client
            .fetch_path(session, "broken", BROKEN_PAGE, |_| {
                FetchResult::failed(PortalError::LayoutChanged {
                    page: "broken".into(),
                    detail: "marker".into(),
                })
            })
            .await
    }

    fn to_rows(&self, (): ()) -> Self::Rows {
        Vec::new()
    }

    fn write(
        &self,
        _: &Store,
        _: StudentId,
        _: &Self::Rows,
        _: &str,
    ) -> sastrakit::storage::Result<ChangeSet> {
        unreachable!("never fetched successfully")
    }
}

/// A public resource that counts its fetches and stores nothing.
struct CountingPublic(Arc<AtomicU32>);

#[async_trait]
impl PublicResource for CountingPublic {
    type Output = ();
    type Rows = Vec<sastrakit::AnnouncementRow>;

    fn resource(&self) -> Resource {
        Resource::Announcements
    }

    async fn fetch(&self) -> Result<FetchResult<()>, PortalError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(FetchResult::Empty)
    }

    fn to_rows(&self, (): ()) -> Self::Rows {
        Vec::new()
    }

    fn write(
        &self,
        store: &Store,
        rows: &Self::Rows,
        hash: &str,
    ) -> sastrakit::storage::Result<ChangeSet> {
        store.replace_announcements(rows, hash)
    }
}

// ── harness ─────────────────────────────────────────────────────────────────

/// Identity "vault" (tests only).
struct TestVault;
impl Vault for TestVault {
    fn encrypt(&self, plaintext: &[u8]) -> Result<Sealed, VaultError> {
        Ok(Sealed {
            ciphertext: plaintext.to_vec(),
            nonce: Vec::new(),
            key_alias: "test".into(),
        })
    }
    fn decrypt(&self, sealed: &Sealed) -> Result<Vec<u8>, VaultError> {
        Ok(sealed.ciphertext.clone())
    }
}

struct TestSolver;
#[async_trait]
impl CaptchaSolver for TestSolver {
    async fn solve(&self, _: &CaptchaImage, _: u32) -> Result<String, PortalError> {
        Ok("abcde".into())
    }
}

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sastrakit-test-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(dir: &TempDir, http: Arc<FakePortal>, registry: Registry) -> KitConfig {
    KitConfig {
        portal: ClientConfig {
            min_request_interval: Duration::ZERO,
            jitter: Duration::ZERO,
            retry: RetryPolicy {
                max_attempts: 1,
                base_delay: Duration::ZERO,
            },
            ..ClientConfig::default()
        },
        http: Some(http),
        relogin_attempts: 2,
        registry,
        ..KitConfig::new(&dir.0)
    }
}

fn open(dir: &TempDir, http: Arc<FakePortal>, registry: Registry) -> Sastrakit {
    Sastrakit::open(
        config(dir, http, registry),
        Arc::new(TestVault),
        Arc::new(TestSolver),
    )
    .unwrap()
}

fn marks_registry() -> Registry {
    Registry::empty()
        .with_portal(Broken(Resource::AttendanceSummary))
        .with_portal(TestMarks)
}

fn drain(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn marks_sync() -> SyncOptions {
    SyncOptions::only([Resource::AttendanceSummary, Resource::InternalMarks])
}

// ── tests ───────────────────────────────────────────────────────────────────

#[tokio::test]
async fn one_failure_does_not_stop_the_others() {
    let dir = TempDir::new("isolation");
    let portal = FakePortal::new("pw");
    portal.page(MARKS_PAGE, "MARKS\nCSE307R01|Mid-term 1|17");
    let kit = open(&dir, portal.clone(), marks_registry());
    kit.login("123456789", "pw").await.unwrap();
    let mut rx = kit.subscribe();

    // Attendance (broken) runs first, marks still sync; Timetable has no impl.
    let report = kit
        .sync(SyncOptions::only([
            Resource::AttendanceSummary,
            Resource::Timetable,
            Resource::InternalMarks,
        ]))
        .await
        .unwrap();
    assert_eq!(report.updated, [Resource::InternalMarks]);
    assert_eq!(
        report.failed,
        [
            (Resource::AttendanceSummary, ErrorKind::LayoutChanged),
            (Resource::Timetable, ErrorKind::Unsupported),
        ]
    );
    assert_eq!(kit.internal_marks().unwrap().len(), 1);

    let events = drain(&mut rx);
    assert!(matches!(events.first(), Some(Event::SyncStarted { .. })));
    assert!(events.iter().any(|e| matches!(
        e,
        Event::ResourceUpdated { resource: Resource::InternalMarks, changes, .. } if changes.baseline
    )));
    assert!(matches!(events.last(), Some(Event::SyncFinished(r)) if *r == report));

    // Failure is recorded; unsupported stays "never".
    let status = kit.sync_status().unwrap();
    let of = |r| status.iter().find(|s| s.resource == r).unwrap().freshness;
    assert_eq!(of(Resource::AttendanceSummary), Freshness::Failed);
    assert_eq!(of(Resource::Timetable), Freshness::Never);
    assert_eq!(of(Resource::InternalMarks), Freshness::Fresh);
}

#[tokio::test]
async fn expired_session_relogs_in_silently_and_retries_once() {
    let dir = TempDir::new("expiry");
    let portal = FakePortal::new("pw");
    portal.page(MARKS_PAGE, "MARKS\nCSE307R01|Mid-term 1|17");
    let kit = open(&dir, portal.clone(), marks_registry());
    kit.login("123456789", "pw").await.unwrap();
    assert_eq!(portal.logins(), 1);

    portal.expire_sessions();
    let report = kit
        .sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();
    assert_eq!(report.updated, [Resource::InternalMarks]);
    assert_eq!(portal.logins(), 2, "one silent re-login");

    // App restart: account and sealed session are restored, so no new login.
    drop(kit);
    let kit = open(&dir, portal.clone(), marks_registry());
    assert!(kit.is_logged_in(), "account restored at open");
    assert_eq!(
        kit.internal_marks().unwrap().len(),
        1,
        "cached data offline"
    );
    kit.sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();
    assert_eq!(portal.logins(), 2, "restored session reused");

    // If the restored session has died meanwhile, one silent login renews it.
    drop(kit);
    portal.expire_sessions();
    let kit = open(&dir, portal.clone(), marks_registry());
    kit.sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();
    assert_eq!(portal.logins(), 3);
}

#[tokio::test]
async fn unsupported_resources_are_recorded_as_never() {
    let dir = TempDir::new("unsupported");
    let portal = FakePortal::new("pw");
    let kit = open(&dir, portal, marks_registry());
    kit.login("123456789", "pw").await.unwrap();
    kit.sync(SyncOptions::only([Resource::Timetable]))
        .await
        .unwrap();
    let st = kit
        .sync_status()
        .unwrap()
        .into_iter()
        .find(|s| s.resource == Resource::Timetable)
        .unwrap();
    assert_eq!(st.last_status.as_deref(), Some("unsupported"));
    assert_eq!(st.freshness, Freshness::Never);
}

#[tokio::test]
async fn changed_password_emits_credentials_invalid_and_stops() {
    let dir = TempDir::new("invalid");
    let portal = FakePortal::new("pw");
    portal.page(MARKS_PAGE, "MARKS\nCSE307R01|Mid-term 1|17");
    let kit = open(&dir, portal.clone(), marks_registry());
    kit.login("123456789", "pw").await.unwrap();
    kit.sync(marks_sync()).await.unwrap();

    portal.set_password("changed");
    portal.expire_sessions();
    let mut rx = kit.subscribe();
    let report = kit.sync(marks_sync()).await.unwrap();
    assert!(kit.credentials_invalid());
    assert_eq!(
        report.failed,
        [(Resource::AttendanceSummary, ErrorKind::InvalidCredentials)]
    );
    assert_eq!(report.skipped, [Resource::InternalMarks], "lane stopped");
    let events = drain(&mut rx);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::CredentialsInvalid))
            .count(),
        1
    );
    // Old data is kept.
    assert_eq!(kit.internal_marks().unwrap().len(), 1);

    // Later syncs do not hammer the portal (lockout risk) until login succeeds.
    let logins_before = portal.logins();
    let report = kit.sync(marks_sync()).await.unwrap();
    assert_eq!(report.failed.len(), 0);
    assert_eq!(report.skipped.len(), 2);
    assert_eq!(portal.logins(), logins_before);

    kit.login("123456789", "changed").await.unwrap();
    assert!(!kit.credentials_invalid());
    assert_eq!(kit.sync(marks_sync()).await.unwrap().updated.len(), 1);
}

#[tokio::test]
async fn failure_keeps_old_data() {
    let dir = TempDir::new("keep");
    let portal = FakePortal::new("pw");
    portal.page(MARKS_PAGE, "MARKS\nCSE307R01|Mid-term 1|17");
    let kit = open(&dir, portal.clone(), marks_registry());
    kit.login("123456789", "pw").await.unwrap();
    kit.sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();

    portal.page(MARKS_PAGE, "<div>maintenance</div>");
    let report = kit
        .sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();
    assert_eq!(
        report.failed,
        [(Resource::InternalMarks, ErrorKind::LayoutChanged)]
    );
    let marks = kit.internal_marks().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].raw_text, "17");
}

#[tokio::test]
async fn network_failure_goes_offline_and_fails_fast() {
    let dir = TempDir::new("offline");
    let portal = FakePortal::new("pw");
    portal.page(MARKS_PAGE, "MARKS\nCSE307R01|Mid-term 1|17");
    let kit = open(&dir, portal.clone(), marks_registry());
    kit.login("123456789", "pw").await.unwrap();
    assert_eq!(kit.online(), Some(true));
    let mut rx = kit.subscribe();

    portal.set_offline(true);
    let report = kit.sync(marks_sync()).await.unwrap();
    assert_eq!(
        report.failed,
        [
            (Resource::AttendanceSummary, ErrorKind::Network),
            (Resource::InternalMarks, ErrorKind::Network),
        ]
    );
    assert_eq!(kit.online(), Some(false));
    assert!(drain(&mut rx).contains(&Event::Offline));

    portal.set_offline(false);
    kit.sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();
    assert!(drain(&mut rx).contains(&Event::Online));
}

#[tokio::test]
async fn unchanged_content_is_reported_and_fresh_data_skipped() {
    let dir = TempDir::new("fresh");
    let portal = FakePortal::new("pw");
    portal.page(MARKS_PAGE, "MARKS\nCSE307R01|Mid-term 1|17");
    let kit = open(&dir, portal.clone(), marks_registry());
    kit.login("123456789", "pw").await.unwrap();
    kit.sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();

    let mut rx = kit.subscribe();
    kit.sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();
    assert!(drain(&mut rx).iter().any(|e| matches!(
        e,
        Event::ResourceUpdated { changes, .. } if changes.unchanged
    )));

    // Not forced: fresh data is not fetched again.
    let report = kit
        .sync(SyncOptions {
            resources: Some(vec![Resource::InternalMarks]),
            force: false,
        })
        .await
        .unwrap();
    assert_eq!(report.skipped, [Resource::InternalMarks]);

    // A new mark is a change event.
    portal.page(
        MARKS_PAGE,
        "MARKS\nCSE307R01|Mid-term 1|17\nCSE307R01|Mid-term 2|19",
    );
    kit.sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();
    let changes = kit.unseen_changes().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].item_key, "CSE307R01::Mid-term 2");
    assert_eq!(kit.mark_changes_seen(&[changes[0].id]).unwrap(), 1);
}

#[tokio::test]
async fn public_resources_run_without_login() {
    let dir = TempDir::new("public");
    let portal = FakePortal::new("pw");
    let count = Arc::new(AtomicU32::new(0));
    let registry = marks_registry().with_public(CountingPublic(count.clone()));
    let kit = open(&dir, portal.clone(), registry);
    let report = kit
        .sync(SyncOptions {
            resources: None,
            force: true,
        })
        .await
        .unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 1);
    assert!(report.updated.contains(&Resource::Announcements));
    assert!(report.skipped.contains(&Resource::InternalMarks));
    assert_eq!(portal.logins(), 0);
}

#[tokio::test]
async fn logout_wipes_everything() {
    let dir = TempDir::new("logout");
    let portal = FakePortal::new("pw");
    portal.page(MARKS_PAGE, "MARKS\nCSE307R01|Mid-term 1|17");
    let kit = open(&dir, portal.clone(), marks_registry());
    let id = kit.login("123456789", "pw").await.unwrap();
    kit.set_parent_dob(sastrakit::NaiveDate::from_ymd_opt(2004, 3, 5).unwrap())
        .unwrap();
    kit.sync(SyncOptions::only([Resource::InternalMarks]))
        .await
        .unwrap();

    kit.logout().await.unwrap();
    assert_eq!(portal.logouts(), 1);
    assert!(!kit.is_logged_in());
    assert!(matches!(
        kit.internal_marks(),
        Err(sastrakit::Error::NotLoggedIn)
    ));
    assert!(kit.store().student("123456789").unwrap().is_none());
    assert!(kit
        .store()
        .load_credential(id, sastrakit::CredentialKind::StudentPassword, &TestVault)
        .unwrap()
        .is_none());

    // Nothing to restore after a restart either.
    drop(kit);
    let kit = open(&dir, portal, marks_registry());
    assert!(!kit.is_logged_in());
}

#[tokio::test]
async fn wrong_password_at_login_is_an_error_and_stores_nothing() {
    let dir = TempDir::new("badlogin");
    let portal = FakePortal::new("pw");
    let kit = open(&dir, portal, marks_registry());
    let err = kit.login("123456789", "nope").await.unwrap_err();
    assert!(matches!(
        err,
        sastrakit::Error::Portal(PortalError::InvalidCredentials)
    ));
    assert!(!kit.is_logged_in());
    // The content hash helper is re-exported for impls.
    assert!(content_hash(&Vec::<InternalMarkRow>::new()).is_ok());
}

#[test]
fn handle_is_send_sync_clone() {
    fn assert_traits<T: Send + Sync + Clone + 'static>() {}
    assert_traits::<Sastrakit>();
}

// ── fee-due tabs and hostel logs (built-in resources, synthetic pages) ─────

fn fee_due_page(title: &str) -> String {
    format!(
        r#"<form id="frmFeeDue" name="frmFeeDue" method=post>
        <table border="1"><TR><TD colspan='5'>FEE DUE</TD></TR>
        <TR><TD>&nbsp;</TD><TD>Sem.</TD><TD>Fee Details</TD><TD>Due Date</TD><TD>Due Amount</TD></TR>
        <TR><TD><input type=checkbox value='100,7,1'></TD><TD> 3</TD><TD> {title} </TD>
            <TD>15-01-2031</TD><TD> 1,000.00</TD></TR>
        <TR><TD colspan="4"><B>Total :</B></TD><TD><B> 1,000.00</B></TD></TR>
        </TABLE></form>"#
    )
}

fn due_keys(kit: &Sastrakit) -> Vec<String> {
    let mut keys: Vec<String> = kit
        .fees()
        .unwrap()
        .dues
        .into_iter()
        .map(|d| d.demand_key)
        .collect();
    keys.sort();
    keys
}

#[tokio::test]
async fn fee_tabs_fail_independently_and_hostel_logs_use_the_range() {
    let dir = TempDir::new("fee-tabs");
    let portal = FakePortal::new("pw");
    portal.page("accounts/Feedue.jsp?arg=1", &fee_due_page("Tuition Fees"));
    portal.page("accounts/Feedue.jsp?arg=2", &fee_due_page("Mess Fee"));
    portal.page(
        "POST academy/HostelAttendanceInner.jsp?iden=1&hdnFromDate=2030-07-01&hdnToDate=2030-12-31",
        r#"<table id="tblInbox"><tr><th>Date</th><th>Log Time</th><th>Status</th></tr>
        <tr><td>03-07-2030</td><td>21:05:10</td><td>IN</td></tr>
        <tr><td>03-07-2030</td><td>21:05:40</td><td>IN</td></tr>
        <tr><td>04-07-2030</td><td>07:00</td><td>OUT</td></tr></table>"#,
    );
    let mut cfg = config(&dir, portal.clone(), Registry::builtin());
    cfg.hostel_log_range = sastrakit::HostelLogRange::Fixed {
        from: sastrakit::NaiveDate::from_ymd_opt(2030, 7, 1).unwrap(),
        to: sastrakit::NaiveDate::from_ymd_opt(2030, 12, 31).unwrap(),
    };
    let kit = Sastrakit::open(cfg, Arc::new(TestVault), Arc::new(TestSolver)).unwrap();
    kit.login("123456789", "pw").await.unwrap();
    let wanted = [
        Resource::FeeDuesSastra,
        Resource::FeeDuesHostel,
        Resource::HostelLogs,
    ];
    let report = kit.sync(SyncOptions::only(wanted)).await.unwrap();
    assert_eq!(report.updated, wanted);
    assert_eq!(
        due_keys(&kit),
        ["hostel:mess fee:s3:0", "sastra:tuition fees:s3:0"]
    );
    // Two entries in the same minute are stored once.
    assert_eq!(kit.hostel_logs().unwrap().len(), 2);

    // The hostel tab breaks: only it fails, and its stored dues are kept.
    portal.page("accounts/Feedue.jsp?arg=2", "<div>maintenance</div>");
    portal.page("accounts/Feedue.jsp?arg=1", &fee_due_page("Exam Fee"));
    let report = kit
        .sync(SyncOptions::only([
            Resource::FeeDuesSastra,
            Resource::FeeDuesHostel,
        ]))
        .await
        .unwrap();
    assert_eq!(report.updated, [Resource::FeeDuesSastra]);
    assert_eq!(
        report.failed,
        [(Resource::FeeDuesHostel, ErrorKind::LayoutChanged)]
    );
    assert_eq!(
        due_keys(&kit),
        ["hostel:mess fee:s3:0", "sastra:exam fee:s3:0"]
    );
    let status = kit.sync_status().unwrap();
    let of = |r| status.iter().find(|s| s.resource == r).unwrap().freshness;
    assert_eq!(of(Resource::FeeDuesSastra), Freshness::Fresh);
    assert_eq!(of(Resource::FeeDuesHostel), Freshness::Failed);
}
