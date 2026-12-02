//! `Store`: connection setup, migrations, wipe, students, sync bookkeeping.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{Error, Result};
use crate::records::{Residence, StudentRecord};
use crate::resource::{ChangeEvent, ChangeKind, Freshness, Resource, SyncFailure, SyncStatus};
use crate::util::{now, query_vec};
use crate::views::{Student, StudentId};

/// Embedded migrations; index `i` upgrades `user_version` from `i` to `i + 1`.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_sessions_unsupported.sql"),
    // 0003 / 0004 are reserved for parallel branches; keep this list in file-name order.
    include_str!("../migrations/0005_fees.sql"),
    include_str!("../migrations/0006_academics_extra.sql"),
];

/// Schema version this build writes (`PRAGMA user_version`).
#[allow(clippy::cast_possible_wrap)]
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Every table `wipe` clears, children before parents. `grade_scale` is
/// static reference data and is kept. The `wipe_empties_every_table` test
/// fails if a new table is missing here.
const WIPE_ORDER: &[&str] = &[
    "user_scenario_items",
    "user_grade_scenarios",
    "user_attendance_overrides",
    "user_settings",
    "curriculum_courses",
    "programs",
    "calendar_events",
    "announcements",
    "payment_receipts",
    "fee_dues",
    "mess_menu",
    "hostel_logs",
    "hostel_allocations",
    "exam_schedules",
    // academics extras (0006)
    "mentors",
    "arrears",
    "end_sem_assessments",
    "timetable_slots",
    "semester_results",
    "grades",
    "internal_marks",
    "attendance_monthly",
    "attendance_logs",
    "attendance_summary",
    "enrollments",
    "files",
    "period_times",
    "faculty",
    "courses",
    "change_events",
    "sync_state",
    "credentials",
    "students",
];

/// The sastrakit database. Cheap to share (`Send + Sync`); every call takes
/// an internal lock and runs on one SQLite connection.
pub struct Store {
    conn: Mutex<Connection>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Store {
    /// Open (creating if needed) the database at `path` and apply pending migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Store> {
        Store::init(Connection::open(path)?)
    }

    /// A private in-memory database (tests, previews).
    pub fn open_in_memory() -> Result<Store> {
        Store::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Store> {
        configure(&conn)?;
        migrate(&mut conn)?;
        Ok(Store {
            conn: Mutex::new(conn),
        })
    }

    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Current `PRAGMA user_version`.
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn()
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    /// Delete everything: students, credentials, scraped data, public data,
    /// sync state, change events and user data. This is what logout calls.
    /// Only the static `grade_scale` survives. Deleted pages are zeroed
    /// (`secure_delete`) and the WAL is truncated.
    pub fn wipe(&self) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for table in WIPE_ORDER {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.commit()?;
        // In-memory databases are not in WAL mode; the checkpoint is then a no-op.
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .optional()?;
        Ok(())
    }

    // ---------------------------------------------------------------- students

    /// Insert or update a student by registration number. Fields that are
    /// `None` (including `name`) keep their stored value, so a partial profile,
    /// such as the bare register number known right after login, never erases
    /// data. A new student without a name is stored with an empty name, which
    /// reads back as `None`.
    pub fn upsert_student(&self, s: &StudentRecord) -> Result<StudentId> {
        let id = self.conn().query_row(
            "INSERT INTO students (reg_number, name, program, school, department, current_semester, residence)
             VALUES (?1, coalesce(?2, ''), ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (reg_number) DO UPDATE SET
                 name             = coalesce(?2, name),
                 program          = coalesce(excluded.program, program),
                 school           = coalesce(excluded.school, school),
                 department       = coalesce(excluded.department, department),
                 current_semester = coalesce(excluded.current_semester, current_semester),
                 residence        = coalesce(excluded.residence, residence),
                 updated_at       = unixepoch()
             RETURNING id",
            params![
                s.reg_number,
                s.name,
                s.program,
                s.school,
                s.department,
                s.current_semester,
                s.residence.map(Residence::as_str),
            ],
            |r| r.get(0),
        )?;
        Ok(StudentId(id))
    }

    /// Look a student up by registration number.
    pub fn student(&self, reg_number: &str) -> Result<Option<Student>> {
        Ok(self
            .conn()
            .query_row(
                &format!("{STUDENT_SELECT} WHERE reg_number = ?1"),
                [reg_number],
                student_from_row,
            )
            .optional()?)
    }

    /// Every stored student, most recently updated first. The app model is
    /// one account per database (logging in as someone else wipes first), so
    /// this normally has at most one entry.
    pub fn students(&self) -> Result<Vec<Student>> {
        let conn = self.conn();
        query_vec(
            &conn,
            &format!("{STUDENT_SELECT} ORDER BY updated_at DESC, id DESC"),
            [],
            student_from_row,
        )
    }

    /// The signed-in student: the most recently updated one, if any. Lets an
    /// app restore its account at launch without keeping the register number
    /// elsewhere.
    pub fn current_student(&self) -> Result<Option<Student>> {
        Ok(self.students()?.into_iter().next())
    }

    // ------------------------------------------------------------- sync state

    /// Record a failed sync attempt. Touches only `sync_state`; the previously
    /// stored data stays readable (offline-first). `error` must not contain
    /// secrets; it is truncated to 500 characters.
    pub fn record_sync_failure(
        &self,
        student: Option<StudentId>,
        resource: Resource,
        status: SyncFailure,
        error: &str,
    ) -> Result<()> {
        let conn = self.conn();
        let error: String = error.chars().take(500).collect();
        let sid = student.map(|s| s.0);
        // "Unsupported" means no sync of its own exists, which says nothing about rows another
        // sync already filled in (e.g. `period_times` comes from the timetable page). Never let
        // it overwrite the state of a resource that has synced successfully.
        let guard = if status == SyncFailure::Unsupported {
            " AND last_success_at IS NULL"
        } else {
            ""
        };
        let updated = conn.execute(
            &format!(
                "UPDATE sync_state SET last_attempt_at = ?3, last_status = ?4, last_error = ?5
                 WHERE student_id IS ?1 AND resource = ?2{guard}"
            ),
            params![sid, resource.as_str(), now(), status.as_str(), error],
        )?;
        let exists = updated > 0
            || conn
                .query_row(
                    "SELECT 1 FROM sync_state WHERE student_id IS ?1 AND resource = ?2",
                    params![sid, resource.as_str()],
                    |_| Ok(()),
                )
                .is_ok();
        if !exists {
            conn.execute(
                "INSERT INTO sync_state (student_id, resource, last_attempt_at, last_status, last_error)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![sid, resource.as_str(), now(), status.as_str(), error],
            )?;
        }
        Ok(())
    }

    /// Status of every resource for this student (student-specific and public),
    /// in [`Resource::ALL`] order. Resources never attempted are `Freshness::Never`.
    pub fn sync_status(&self, student: StudentId) -> Result<Vec<SyncStatus>> {
        self.sync_status_at(student, now())
    }

    /// [`Store::sync_status`] evaluated at `now` (unix seconds).
    pub fn sync_status_at(&self, student: StudentId, now: i64) -> Result<Vec<SyncStatus>> {
        let conn = self.conn();
        let rows = query_vec(
            &conn,
            "SELECT resource, last_attempt_at, last_success_at, last_status, last_error, row_count
             FROM sync_state WHERE student_id = ?1 OR student_id IS NULL",
            [student.0],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                ))
            },
        )?;
        Ok(Resource::ALL
            .into_iter()
            .map(|resource| {
                let row = rows.iter().find(|r| r.0 == resource.as_str());
                let Some((_, attempt, success, status, error, count)) = row.cloned() else {
                    return SyncStatus {
                        resource,
                        last_attempt_at: None,
                        last_success_at: None,
                        last_status: None,
                        last_error: None,
                        row_count: None,
                        freshness: Freshness::Never,
                    };
                };
                let ok = matches!(status.as_deref(), Some("ok" | "empty"));
                let unsupported = status.as_deref() == Some(SyncFailure::Unsupported.as_str());
                let freshness = match success {
                    // Nothing can sync it yet: that is "no data", not a failure to show.
                    None if unsupported => Freshness::Never,
                    _ if !ok && attempt.is_some() => Freshness::Failed,
                    None => Freshness::Never,
                    Some(t) if now - t > resource.stale_after_secs() => Freshness::Stale,
                    Some(_) => Freshness::Fresh,
                };
                SyncStatus {
                    resource,
                    last_attempt_at: attempt,
                    last_success_at: success,
                    last_status: status,
                    last_error: error,
                    row_count: count,
                    freshness,
                }
            })
            .collect())
    }

    // ---------------------------------------------------------- change events

    /// Unseen change events for this student plus public ones, oldest first.
    pub fn unseen_changes(&self, student: StudentId) -> Result<Vec<ChangeEvent>> {
        let conn = self.conn();
        let rows = query_vec(
            &conn,
            "SELECT id, resource, kind, item_key, summary, created_at FROM change_events
             WHERE seen_at IS NULL AND (student_id = ?1 OR student_id IS NULL)
             ORDER BY id",
            [student.0],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            },
        )?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, res, kind, item_key, summary, created_at)| {
                Some(ChangeEvent {
                    id,
                    resource: Resource::from_name(&res)?,
                    kind: ChangeKind::from_name(&kind)?,
                    item_key,
                    summary,
                    created_at,
                })
            })
            .collect())
    }

    /// Mark specific change events as seen (acknowledge). Returns how many changed.
    pub fn mark_changes_seen(&self, ids: &[i64]) -> Result<usize> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut n = 0;
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE change_events SET seen_at = ?2 WHERE id = ?1 AND seen_at IS NULL",
            )?;
            let t = now();
            for id in ids {
                n += stmt.execute(params![id, t])?;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Mark every unseen event of one resource as seen (e.g. when its screen opens).
    pub fn mark_resource_seen(&self, student: StudentId, resource: Resource) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE change_events SET seen_at = ?3
             WHERE seen_at IS NULL AND resource = ?2 AND (student_id = ?1 OR student_id IS NULL)",
            params![student.0, resource.as_str(), now()],
        )?)
    }
}

const STUDENT_SELECT: &str =
    "SELECT id, reg_number, nullif(name, ''), program, school, department, \
     current_semester, residence, updated_at FROM students";

fn student_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Student> {
    let residence: Option<String> = r.get(7)?;
    Ok(Student {
        id: StudentId(r.get(0)?),
        reg_number: r.get(1)?,
        name: r.get(2)?,
        program: r.get(3)?,
        school: r.get(4)?,
        department: r.get(5)?,
        current_semester: r.get(6)?,
        residence: residence.as_deref().and_then(Residence::from_name),
        updated_at: r.get(8)?,
    })
}

/// Per-connection settings.
fn configure(conn: &Connection) -> Result<()> {
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    // Returns the resulting mode ("wal", or "memory" for in-memory databases).
    let _mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    // Overwrite deleted content so `wipe` (logout) leaves no readable residue.
    conn.pragma_update(None, "secure_delete", "ON")?;
    Ok(())
}

/// Apply every embedded migration newer than `PRAGMA user_version`, each in
/// its own transaction together with the version bump.
fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if current > SCHEMA_VERSION {
        return Err(Error::SchemaTooNew {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }
    let start = usize::try_from(current).unwrap_or(0);
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(start) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(i + 1).unwrap_or(i64::MAX),
        )?;
        tx.commit()?;
    }
    Ok(())
}

/// Error unless the student row exists.
pub(crate) fn ensure_student(conn: &Connection, student: StudentId) -> Result<()> {
    let found: Option<i64> = conn
        .query_row("SELECT id FROM students WHERE id = ?1", [student.0], |r| {
            r.get(0)
        })
        .optional()?;
    found.map(|_| ()).ok_or(Error::UnknownStudent(student.0))
}

#[cfg(test)]
pub(crate) fn rerun_migrations(store: &Store) -> Result<()> {
    migrate(&mut store.conn())
}

#[cfg(test)]
pub(crate) fn wipe_order() -> &'static [&'static str] {
    WIPE_ORDER
}
