//! Which resources can be synced, and how: one small impl per resource.
//!
//! A resource sync is **fetch → map to storage rows → content hash → `Store::replace_*`**. The
//! sync engine owns everything around it (login, silent re-login, retry on expiry, portal
//! fallback, failure bookkeeping, events), so an impl only describes the resource itself.
//!
//! # Wiring in a page (exact steps)
//!
//! 1. Write the page module in `swi-portal` (`Page` impl + parser; see `swi_portal::modules`).
//! 2. Add an impl here (or in a `resources/` module) — usually ~20 lines:
//!
//! ```ignore
//! pub(crate) struct InternalMarks;
//!
//! #[async_trait::async_trait]
//! impl PortalResource for InternalMarks {
//!     type Output = Vec<swi_portal::modules::internal_marks::Mark>;
//!     type Rows = Vec<InternalMarkRow>;
//!     fn resource(&self) -> Resource { Resource::InternalMarks }
//!     async fn fetch(&self, client: &PortalClient, session: &Session)
//!         -> swi_core::Result<FetchResult<Self::Output>> {
//!         client.fetch::<swi_portal::modules::internal_marks::InternalMarks>(session).await
//!     }
//!     fn to_rows(&self, page: Self::Output) -> Self::Rows {
//!         page.into_iter().map(|m| InternalMarkRow { /* field mapping */ }).collect()
//!     }
//!     fn write(&self, store: &Store, student: StudentId, rows: &Self::Rows, hash: &str)
//!         -> sastrakit_storage::Result<ChangeSet> {
//!         store.replace_internal_marks(student, None, rows, hash)
//!     }
//! }
//! ```
//!
//! 3. Add one line to [`Registry::builtin`]: `.with_portal(InternalMarks)`.
//!
//! The resource's position in the sync order comes from [`SYNC_PRIORITY`](crate::SYNC_PRIORITY);
//! whether the parent portal may serve it comes from
//! [`KitConfig::parent_resources`](crate::KitConfig::parent_resources).
//!
//! Until a resource has an impl, a sync reports it as
//! [`ErrorKind::Unsupported`](crate::ErrorKind::Unsupported) without any network request.

use async_trait::async_trait;
use sastrakit_storage::{content_hash, ChangeSet, Resource, Store, StudentId};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};
use swi_core::{Error as PortalError, FetchResult, Session};
use swi_portal::PortalClient;

/// A resource scraped from a portal (student or parent) and stored per student.
#[async_trait]
pub trait PortalResource: Send + Sync + 'static {
    /// What the page parser produces.
    type Output: Send + 'static;
    /// The storage rows. `Default` is what an empty page ([`FetchResult::Empty`]) stores.
    type Rows: Serialize + Default + Send + Sync + 'static;

    /// Which storage resource this fills.
    fn resource(&self) -> Resource;

    /// Fetch and parse the page(s), usually `client.fetch::<SomePage>(session).await`.
    /// Report session expiry as `FetchResult::Failed(SessionExpired)` (the engine does), so the
    /// sync engine can re-login and retry once.
    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Self::Output>>;

    /// Map parsed output to storage rows. Pure.
    fn to_rows(&self, output: Self::Output) -> Self::Rows;

    /// Store the rows with the matching `Store::replace_*`.
    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet>;
}

/// A resource from the public site (`sastra.edu`), not tied to a student or a login.
#[async_trait]
pub trait PublicResource: Send + Sync + 'static {
    /// What the scraper produces.
    type Output: Send + 'static;
    /// The storage rows. `Default` is what an empty page stores.
    type Rows: Serialize + Default + Send + Sync + 'static;

    /// Which storage resource this fills (must be [`Resource::is_public`]).
    fn resource(&self) -> Resource;

    /// Fetch and parse. Map scraper errors onto the portal error type (network, layout, ...).
    async fn fetch(&self) -> swi_core::Result<FetchResult<Self::Output>>;

    /// Map parsed output to storage rows. Pure.
    fn to_rows(&self, output: Self::Output) -> Self::Rows;

    /// Store the rows with the matching `Store::replace_*`.
    fn write(
        &self,
        store: &Store,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet>;
}

/// The table of implemented resources. [`Registry::builtin`] is what
/// [`KitConfig::new`](crate::KitConfig::new) uses; apps and tests can add their own.
#[derive(Clone, Default)]
pub struct Registry {
    portal: BTreeMap<Resource, Arc<dyn ErasedPortal>>,
    public: BTreeMap<Resource, Arc<dyn ErasedPublic>>,
    /// The `HostelLogs` entry is the built-in one (its range follows `KitConfig`).
    builtin_hostel_logs: bool,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("portal", &self.portal.keys().collect::<Vec<_>>())
            .field("public", &self.public.keys().collect::<Vec<_>>())
            .field("builtin_hostel_logs", &self.builtin_hostel_logs)
            .finish()
    }
}

impl Registry {
    /// No resources at all.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Every resource this crate implements. **Add one line per new page here.**
    ///
    /// Portal resources without an impl here are reported as `Unsupported` by a sync, without
    /// network traffic.
    pub fn builtin() -> Self {
        let site = sastrakit_scraper::SastraPublicSource::new();
        Self::empty()
            // Portal pages: `.with_portal(resources::InternalMarks)` etc.
            // ── attendance + hostel (resources 7, 25, 3) ──
            .with_portal(crate::attendance::AttendanceSummary)
            .with_portal(crate::attendance::AttendanceMonthly)
            .with_portal(crate::attendance::AttendanceLogs)
            .with_portal(crate::attendance::Hostel)
            .with_builtin_hostel_logs(crate::attendance::HostelLogRange::default())
            // ── end attendance + hostel ──
            // ── fees (phases 13, 14) ──
            .with_fee_dues()
            .with_portal(crate::fees::PaymentReceipts)
            // ── end fees ──
            // ── academics (home, resources 4, 22, 23, 27, 28, 29, timetable) ──
            .with_portal(crate::academics::Profile)
            .with_portal(crate::academics::Courses)
            .with_portal(crate::academics::Timetable)
            .with_portal(crate::academics::InternalMarks)
            .with_portal(crate::academics::Grades)
            .with_portal(crate::academics::SemesterResults)
            .with_portal(crate::academics::ExamSchedule)
            // ── end academics ──
            // ── academics extras (resources 57, 61, 41/43; 40 is part of Courses) ──
            .with_portal(crate::academics_extra::EndSemAssessment)
            .with_portal(crate::academics_extra::Arrears)
            .with_portal(crate::academics_extra::Mentor)
            // ── end academics extras ──
            .with_public(crate::public::Announcements(site.clone()))
            .with_public(crate::public::Calendar(site))
    }

    /// The per-institution fee-due resources (SASTRA, Hostel).
    fn with_fee_dues(self) -> Self {
        crate::fees::FeeDuesTab::all().fold(self, Self::with_portal)
    }

    /// The built-in [`Resource::HostelLogs`] for `range`, marked as built-in so
    /// [`KitConfig::hostel_log_range`](crate::KitConfig::hostel_log_range) can re-range it.
    fn with_builtin_hostel_logs(mut self, range: crate::attendance::HostelLogRange) -> Self {
        self = self.with_portal(crate::attendance::HostelLogs { range });
        self.builtin_hostel_logs = true;
        self
    }

    /// Apply [`KitConfig::hostel_log_range`](crate::KitConfig::hostel_log_range): replaces the
    /// built-in hostel-log entry; a custom one (added with [`with_portal`](Self::with_portal))
    /// or a registry without it is left alone.
    pub(crate) fn with_hostel_log_range(self, range: crate::attendance::HostelLogRange) -> Self {
        if self.builtin_hostel_logs {
            self.with_builtin_hostel_logs(range)
        } else {
            self
        }
    }

    /// Add (or replace) the implementation of a portal resource.
    #[must_use]
    pub fn with_portal(mut self, resource: impl PortalResource) -> Self {
        if resource.resource() == Resource::HostelLogs {
            self.builtin_hostel_logs = false;
        }
        self.portal.insert(
            resource.resource(),
            Arc::new(PortalEntry(Arc::new(resource))),
        );
        self
    }

    /// Add (or replace) the implementation of a public-site resource.
    #[must_use]
    pub fn with_public(mut self, resource: impl PublicResource) -> Self {
        self.public.insert(
            resource.resource(),
            Arc::new(PublicEntry(Arc::new(resource))),
        );
        self
    }

    /// True when a sync can fetch `resource`.
    pub fn is_supported(&self, resource: Resource) -> bool {
        self.portal.contains_key(&resource) || self.public.contains_key(&resource)
    }

    pub(crate) fn portal(&self, resource: Resource) -> Option<&Arc<dyn ErasedPortal>> {
        self.portal.get(&resource)
    }

    pub(crate) fn public(&self, resource: Resource) -> Option<&Arc<dyn ErasedPublic>> {
        self.public.get(&resource)
    }
}

// ── type erasure: the engine works with `dyn` entries ─────────────────────

/// Parsed, mapped and hashed data, ready to be written.
pub(crate) type Prepared = Box<dyn FnOnce(&Store) -> sastrakit_storage::Result<ChangeSet> + Send>;

#[async_trait]
pub(crate) trait ErasedPortal: Send + Sync {
    /// Fetch, map and hash. `Err` is any failure (including `Failed` results; partial data is
    /// deliberately dropped so a failure never overwrites stored data).
    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
        student: StudentId,
    ) -> Result<Prepared, PortalError>;
}

#[async_trait]
pub(crate) trait ErasedPublic: Send + Sync {
    async fn fetch(&self) -> Result<Prepared, PortalError>;
}

struct PortalEntry<T>(Arc<T>);
struct PublicEntry<T>(Arc<T>);

fn hash_rows<R: Serialize>(resource: Resource, rows: &R) -> Result<String, PortalError> {
    content_hash(rows).map_err(|e| PortalError::Parse {
        page: resource.as_str().to_owned(),
        detail: format!("rows could not be hashed: {e}"),
    })
}

fn rows_of<O, R: Default>(
    result: swi_core::Result<FetchResult<O>>,
    to_rows: impl FnOnce(O) -> R,
) -> Result<R, PortalError> {
    match result? {
        FetchResult::Fresh(output) => Ok(to_rows(output)),
        FetchResult::Empty => Ok(R::default()),
        FetchResult::Failed { error, .. } => Err(error),
    }
}

#[async_trait]
impl<T: PortalResource> ErasedPortal for PortalEntry<T> {
    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
        student: StudentId,
    ) -> Result<Prepared, PortalError> {
        let this = Arc::clone(&self.0);
        let rows = rows_of(this.fetch(client, session).await, |o| this.to_rows(o))?;
        let hash = hash_rows(this.resource(), &rows)?;
        Ok(Box::new(move |store: &Store| {
            this.write(store, student, &rows, &hash)
        }))
    }
}

#[async_trait]
impl<T: PublicResource> ErasedPublic for PublicEntry<T> {
    async fn fetch(&self) -> Result<Prepared, PortalError> {
        let this = Arc::clone(&self.0);
        let rows = rows_of(this.fetch().await, |o| this.to_rows(o))?;
        let hash = hash_rows(this.resource(), &rows)?;
        Ok(Box::new(move |store: &Store| {
            this.write(store, &rows, &hash)
        }))
    }
}
