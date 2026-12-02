//! The sync engine: priority order, per-resource isolation, silent re-login, parent fallback.

use crate::{
    kit::Account,
    registry::{ErasedPortal, Prepared},
    ErrorKind, Event, Result, Sastrakit, SyncReport,
};
use sastrakit_storage::{ChangeSet, Freshness, Resource, StudentId};
use std::sync::{atomic::Ordering, Arc};
use swi_core::{Error as PortalError, PortalKind};

/// Order in which a sync visits resources: what the home screen shows first (attendance), then
/// the rest by how often students look at it; public-site resources (no login) last.
pub const SYNC_PRIORITY: [Resource; 23] = [
    // First: it stores `current_semester`, which every current-semester resource is written for.
    Resource::Profile,
    Resource::AttendanceSummary,
    Resource::Timetable,
    Resource::InternalMarks,
    Resource::ExamSchedule,
    Resource::FeeDuesSastra,
    Resource::FeeDuesHostel,
    Resource::Grades,
    Resource::SemesterResults,
    Resource::Hostel,
    Resource::Courses,
    Resource::AttendanceLogs,
    Resource::AttendanceMonthly,
    Resource::HostelLogs,
    Resource::PaymentReceipts,
    // ── academics extras: rarely change, after the main pages ──
    Resource::Arrears,
    Resource::EndSemAssessment,
    Resource::Mentor,
    // ── end academics extras ──
    Resource::Announcements,
    Resource::Calendar,
    Resource::PeriodTimes,
    Resource::MessMenu,
    Resource::Curriculum,
];

/// What [`Sastrakit::sync`] should do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncOptions {
    /// Only these resources (still in [`SYNC_PRIORITY`] order). `None` = all.
    pub resources: Option<Vec<Resource>>,
    /// Also refresh resources whose data is still fresh (pull-to-refresh).
    pub force: bool,
}

impl SyncOptions {
    /// Force-refresh just these resources (e.g. pull-to-refresh on one screen).
    pub fn only(resources: impl IntoIterator<Item = Resource>) -> Self {
        Self {
            resources: Some(resources.into_iter().collect()),
            force: true,
        }
    }
}

/// Why one attempt on a portal failed.
enum Attempt {
    /// Getting a session failed.
    Login(PortalError),
    /// The page fetch failed (after the one re-login retry, if it expired).
    Fetch(PortalError),
}

/// Per-sync state of the portal lane.
#[derive(Default)]
struct Lane {
    /// A network failure happened: remaining portal resources fail fast.
    offline: bool,
    /// The stored password was rejected: stop the portal lane.
    stop: bool,
    /// Why the student portal is unusable this sync (login or portal down), if it is.
    student_down: Option<PortalError>,
    /// The parent portal failed to log in this sync.
    parent_down: bool,
}

impl Sastrakit {
    /// Refresh data from the portals and the public site.
    ///
    /// * Resources run in [`SYNC_PRIORITY`] order, one request at a time (portal politeness):
    ///   all portal resources first, then the public-site ones (which need no login and also
    ///   run when nobody is signed in).
    /// * Each resource fails on its own and keeps its old data; the others continue. A network
    ///   failure makes the remaining portal resources fail fast as `Network`.
    /// * A session that expired is renewed silently with the stored password and the fetch is
    ///   retried once. If the portal rejects the password, [`Event::CredentialsInvalid`] is sent
    ///   and portal syncs stop until [`login`](Self::login) succeeds.
    /// * If the student portal is down or its login fails, resources listed in
    ///   [`KitConfig::parent_resources`](crate::KitConfig::parent_resources) come from the
    ///   parent portal, when a DOB is stored.
    /// * Without a signed-in account only public resources run.
    ///
    /// Progress is reported through [`subscribe`](Self::subscribe); the report is also returned.
    /// Concurrent calls run one after another.
    pub async fn sync(&self, options: SyncOptions) -> Result<SyncReport> {
        let _running = self.inner.sync_lock.lock().await;
        let account = self.account();
        let mut report = SyncReport::default();

        let wanted: Vec<Resource> = SYNC_PRIORITY
            .into_iter()
            .filter(|r| options.resources.as_ref().is_none_or(|w| w.contains(r)))
            .collect();
        // A non-existent id makes `sync_status` return the public rows only.
        let status = self
            .inner
            .store
            .sync_status(account.as_ref().map_or(StudentId(0), |a| a.student))?;
        let is_fresh = |r: Resource| {
            status
                .iter()
                .any(|s| s.resource == r && s.freshness == Freshness::Fresh)
        };
        let blocked = self.credentials_invalid();
        let (mut portal, mut public) = (Vec::new(), Vec::new());
        for r in wanted {
            if (!options.force && is_fresh(r)) || (!r.is_public() && (account.is_none() || blocked))
            {
                report.skipped.push(r);
            } else if r.is_public() {
                public.push(r);
            } else {
                portal.push(r);
            }
        }
        if blocked && account.is_some() && report.skipped.iter().any(|r| !r.is_public()) {
            self.emit(Event::CredentialsInvalid);
        }

        self.emit(Event::SyncStarted {
            resources: portal.iter().chain(&public).copied().collect(),
        });
        // Portal first (what the student is waiting for), then the public site. Both lanes
        // are sequential: one request at a time per host.
        let portal_report = self.portal_lane(&portal, account.as_ref()).await;
        report.merge(portal_report);
        let public_report = self.public_lane(&public).await;
        report.merge(public_report);
        self.emit(Event::SyncFinished(report.clone()));
        Ok(report)
    }

    async fn portal_lane(&self, resources: &[Resource], account: Option<&Account>) -> SyncReport {
        let mut report = SyncReport::default();
        let Some(account) = account else {
            return report;
        };
        let student = account.student;
        let mut lane = Lane::default();
        for &resource in resources {
            if lane.stop {
                report.skipped.push(resource);
                continue;
            }
            let Some(entry) = self.inner.registry.portal(resource).cloned() else {
                let error = PortalError::Unsupported(format!("no sync for {resource} yet"));
                self.fail(Some(student), resource, &error, &mut report);
                continue;
            };
            if lane.offline {
                let error = PortalError::Network {
                    context: format!("syncing {resource}"),
                    detail: "skipped: offline".into(),
                };
                self.fail(Some(student), resource, &error, &mut report);
                continue;
            }
            match self
                .sync_portal_resource(&entry, resource, student, &mut lane)
                .await
            {
                Ok((kind, prepared)) => {
                    self.write(Some(student), resource, Some(kind), prepared, &mut report);
                }
                Err(error) => self.fail(Some(student), resource, &error, &mut report),
            }
        }
        report
    }

    /// Fetch one resource, choosing the portal and falling back to the parent portal.
    async fn sync_portal_resource(
        &self,
        entry: &Arc<dyn ErasedPortal>,
        resource: Resource,
        student: StudentId,
        lane: &mut Lane,
    ) -> Result<(PortalKind, Prepared), PortalError> {
        let parent_ok = !lane.parent_down
            && self.inner.parent_resources.contains(&resource)
            && self.has_parent_dob(student);
        let mut candidates = Vec::with_capacity(2);
        if lane.student_down.is_none() {
            candidates.push(PortalKind::Student);
        }
        if parent_ok {
            candidates.push(PortalKind::Parent);
        }
        let mut last = lane
            .student_down
            .clone()
            .unwrap_or(PortalError::PortalDown { status: None });
        for kind in candidates {
            let error = match self.attempt(entry, kind, student).await {
                Ok(prepared) => return Ok((kind, prepared)),
                Err(Attempt::Login(e)) => {
                    if is_network(&e) {
                        lane.offline = true;
                        return Err(e);
                    }
                    match (kind, &e) {
                        (PortalKind::Student, PortalError::InvalidCredentials) => {
                            self.inner
                                .credentials_invalid
                                .store(true, Ordering::Relaxed);
                            self.emit(Event::CredentialsInvalid);
                            lane.stop = true;
                            return Err(e);
                        }
                        (PortalKind::Student, _) => lane.student_down = Some(e.clone()),
                        (PortalKind::Parent, _) => lane.parent_down = true,
                    }
                    e
                }
                Err(Attempt::Fetch(e)) => {
                    if is_network(&e) {
                        lane.offline = true;
                        return Err(e);
                    }
                    if kind == PortalKind::Student
                        && matches!(e, PortalError::PortalDown { .. })
                        && parent_ok
                    {
                        lane.student_down = Some(e.clone());
                        e
                    } else {
                        return Err(e);
                    }
                }
            };
            last = error;
        }
        Err(last)
    }

    /// One portal: get a session, fetch; on expiry re-login silently and retry once.
    async fn attempt(
        &self,
        entry: &Arc<dyn ErasedPortal>,
        kind: PortalKind,
        student: StudentId,
    ) -> std::result::Result<Prepared, Attempt> {
        let client = self.client(kind);
        let session = self.session_for(kind).await.map_err(Attempt::Login)?;
        let result = match entry.fetch(client, &session, student).await {
            Err(PortalError::SessionExpired) => {
                log::info!("{kind} session expired, logging in again");
                self.drop_session(kind);
                let session = self.session_for(kind).await.map_err(Attempt::Login)?;
                entry.fetch(client, &session, student).await
            }
            other => other,
        };
        match result {
            Ok(prepared) => {
                self.note_online();
                Ok(prepared)
            }
            Err(e) => {
                self.note_error(&e);
                if e == PortalError::SessionExpired {
                    self.drop_session(kind);
                }
                Err(Attempt::Fetch(e))
            }
        }
    }

    async fn public_lane(&self, resources: &[Resource]) -> SyncReport {
        let mut report = SyncReport::default();
        for &resource in resources {
            let Some(entry) = self.inner.registry.public(resource).cloned() else {
                let error = PortalError::Unsupported(format!("no sync for {resource} yet"));
                self.fail(None, resource, &error, &mut report);
                continue;
            };
            match entry.fetch().await {
                Ok(prepared) => self.write(None, resource, None, prepared, &mut report),
                Err(error) => {
                    self.note_error(&error);
                    self.fail(None, resource, &error, &mut report);
                }
            }
        }
        report
    }

    fn write(
        &self,
        student: Option<StudentId>,
        resource: Resource,
        portal: Option<PortalKind>,
        prepared: Prepared,
        report: &mut SyncReport,
    ) {
        match prepared(&self.inner.store) {
            Ok(changes) => {
                let changes = ChangeSet {
                    resource: Some(resource),
                    ..changes
                };
                report.updated.push(resource);
                self.emit(Event::ResourceUpdated {
                    resource,
                    portal,
                    changes,
                });
            }
            Err(e) => {
                log::warn!("storing {resource} failed: {e}");
                self.record(student, resource, ErrorKind::Storage, &e.to_string());
                report.failed.push((resource, ErrorKind::Storage));
                self.emit(Event::ResourceFailed {
                    resource,
                    kind: ErrorKind::Storage,
                    message: e.to_string(),
                });
            }
        }
    }

    fn fail(
        &self,
        student: Option<StudentId>,
        resource: Resource,
        error: &PortalError,
        report: &mut SyncReport,
    ) {
        let kind = ErrorKind::of(error);
        let message = error.to_string();
        log::info!("sync of {resource} failed: {message}");
        self.record(student, resource, kind, &message);
        report.failed.push((resource, kind));
        self.emit(Event::ResourceFailed {
            resource,
            kind,
            message,
        });
    }

    fn record(&self, student: Option<StudentId>, resource: Resource, kind: ErrorKind, msg: &str) {
        let failure = kind.sync_failure();
        if let Err(e) = self
            .inner
            .store
            .record_sync_failure(student, resource, failure, msg)
        {
            log::warn!("could not record sync failure of {resource}: {e}");
        }
    }
}

fn is_network(e: &PortalError) -> bool {
    matches!(e, PortalError::Network { .. } | PortalError::Timeout { .. })
}
