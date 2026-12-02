//! Typed writes: `replace_<resource>` for every scraped resource.
//!
//! Every write runs in one transaction:
//! 1. If `sync_state.content_hash` equals the given hash, only `sync_state`
//!    is touched and [`ChangeSet::unchanged`] is returned.
//! 2. Otherwise the stored rows in scope are loaded and diffed against the
//!    input by natural key, the scope is cleared and the input inserted.
//! 3. For resources where [`Resource::emits_changes`] is true, added /
//!    changed / removed items are recorded in `change_events`, except on the
//!    first successful sync (the baseline).
//! 4. `sync_state` gets `last_attempt_at`, `last_success_at`, `last_status`
//!    (`ok`, or `empty` for zero rows), `row_count` and `content_hash`.
//!
//! Scope: course-keyed resources marked *semester-scoped* replace only the
//! rows of the given semester (`None` → the student's `current_semester`).
//! Fee dues replace only the rows of one `source` (one resource per portal
//! tab, so one tab's write never deletes another tab's dues), hostel logs only
//! the rows inside the fetched date range. Other student resources replace all
//! of the student's rows; public resources replace the whole table.

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::error::{Error, Result};
use crate::records::{
    AnnouncementRow, AttendanceLogRow, AttendanceMonthlyRow, AttendanceSummaryRow,
    CalendarEventRow, CourseRow, CurriculumRow, ExamRow, FeeDueRow, GradeRow, HostelLogRow,
    HostelRow, InternalMarkRow, MessMenuRow, PeriodTimeRow, ReceiptRow, Residence,
    SemesterResultRow, StudentRecord, TimetableSlotRow,
};
use crate::resource::{ChangeKind, ChangeSet, Resource};
use crate::store::{ensure_student, Store};
use crate::util::{
    base_code, col_date, col_opt_date, col_opt_time, col_time, date_sql, now, opt_date_sql,
    opt_time_sql, query_vec, rupees, time_sql,
};
use crate::views::StudentId;

/// Where a write applies.
pub(crate) struct Scope {
    student: Option<i64>,
    semester: Option<u8>,
    filter: Filter,
}

/// A narrower slice of a student's rows than "all of them".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Filter {
    /// Every row of the student (or of the semester, for semester-scoped rows).
    All,
    /// Fee dues of one `source` (`sastra`, `hostel`, ...).
    Source(&'static str),
    /// Hostel logs dated within `from..=to`.
    Dates(NaiveDate, NaiveDate),
}

impl Filter {
    /// The source, or `None` (SQL `NULL`: no filter).
    fn source(self) -> Option<&'static str> {
        match self {
            Filter::Source(s) => Some(s),
            _ => None,
        }
    }

    /// The date range as SQL text, or `(None, None)` (SQL `NULL`: no filter).
    fn dates(self) -> (Option<String>, Option<String>) {
        match self {
            Filter::Dates(from, to) => (Some(date_sql(from)), Some(date_sql(to))),
            _ => (None, None),
        }
    }
}

impl Scope {
    /// Whole-student scope (no semester), for reads that reuse a row's `load`.
    pub(crate) fn student(student: StudentId) -> Self {
        Self {
            student: Some(student.0),
            semester: None,
            filter: Filter::All,
        }
    }

    pub(crate) fn sid(&self) -> Result<i64> {
        self.student.ok_or(Error::UnknownStudent(0))
    }
}

/// Catalogue fields ignored by change detection (they live in shared tables).
const CATALOG_FIELDS: &[&str] = &[
    "course_title",
    "credits",
    "category",
    "faculty_name",
    "section",
];

/// One storable row of a resource.
pub(crate) trait Row: Serialize + Sized {
    const RESOURCE: Resource;
    /// Replace only the given semester's rows (course-keyed, current-semester pages).
    const SEMESTER_SCOPED: bool = false;

    /// Natural key, stable across syncs; also the change-event `item_key`.
    fn key(&self) -> String;
    /// One-line human summary for change events.
    fn describe(&self) -> String {
        self.key()
    }
    /// The value compared to detect a "changed" row.
    fn comparable(&self) -> Result<serde_json::Value> {
        let mut v = serde_json::to_value(self)?;
        if let Some(map) = v.as_object_mut() {
            for f in CATALOG_FIELDS {
                map.remove(*f);
            }
        }
        Ok(v)
    }
    /// False when the row falls outside a [`Filter`] the row type supports. A write rejects
    /// such a row: the next write of that scope would never clear it.
    fn in_scope(&self, _filter: Filter) -> bool {
        true
    }
    fn load(conn: &Connection, scope: &Scope) -> Result<Vec<Self>>;
    fn clear(conn: &Connection, scope: &Scope) -> Result<()>;
    fn insert(&self, conn: &Connection, scope: &Scope) -> Result<()>;
}

fn title_or_code<'a>(title: Option<&'a String>, code: &'a str) -> &'a str {
    title.map_or(code, String::as_str)
}

// ------------------------------------------------------------------ catalog

/// Find or create the course row; non-`None` catalogue fields overwrite.
fn ensure_course(
    conn: &Connection,
    code: &str,
    title: Option<&str>,
    credits: Option<u32>,
    category: Option<&str>,
) -> Result<i64> {
    Ok(conn.query_row(
        "INSERT INTO courses (code, base_code, title, credits, category) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (code) DO UPDATE SET
             title    = coalesce(excluded.title, title),
             credits  = coalesce(excluded.credits, credits),
             category = coalesce(excluded.category, category),
             updated_at = unixepoch()
         RETURNING id",
        params![code, base_code(code), title, credits, category],
        |r| r.get(0),
    )?)
}

fn ensure_enrollment(
    conn: &Connection,
    student: i64,
    course_id: i64,
    semester: Option<u8>,
) -> Result<i64> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT id FROM enrollments WHERE student_id = ?1 AND course_id = ?2 AND semester_no IS ?3",
            params![student, course_id, semester],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = found {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO enrollments (student_id, course_id, semester_no) VALUES (?1, ?2, ?3)",
        params![student, course_id, semester],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Faculty row for a staff code (academics extras, migration 0006): by code first, then an
/// uncoded row with the same name (which gets the code), else a new row. The name is refreshed.
fn ensure_coded_faculty(conn: &Connection, code: &str, name: &str) -> Result<i64> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT id FROM faculty
             WHERE staff_code = ?1 OR (staff_code IS NULL AND name = ?2)
             ORDER BY staff_code IS NULL, id LIMIT 1",
            params![code, name],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = found {
        conn.execute(
            "UPDATE faculty SET staff_code = ?2, name = ?3, updated_at = unixepoch() WHERE id = ?1",
            params![id, code, name],
        )?;
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO faculty (name, staff_code) VALUES (?1, ?2)",
        params![name, code],
    )?;
    Ok(conn.last_insert_rowid())
}

fn ensure_faculty(conn: &Connection, name: &str) -> Result<i64> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT id FROM faculty WHERE name = ?1 ORDER BY id LIMIT 1",
            [name],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = found {
        return Ok(id);
    }
    conn.execute("INSERT INTO faculty (name) VALUES (?1)", [name])?;
    Ok(conn.last_insert_rowid())
}

/// Course + enrollment for a course-keyed row in `semester`.
fn enroll(
    conn: &Connection,
    student: i64,
    semester: Option<u8>,
    code: &str,
    title: Option<&String>,
) -> Result<i64> {
    let course = ensure_course(conn, code, title.map(String::as_str), None, None)?;
    ensure_enrollment(conn, student, course, semester)
}

/// Best existing enrollment for a code (exact code first, then base code;
/// latest semester first). Never creates rows.
pub(crate) fn find_enrollment(conn: &Connection, student: i64, code: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT e.id FROM enrollments e JOIN courses c ON c.id = e.course_id
             WHERE e.student_id = ?1 AND (c.code = ?2 OR c.base_code = ?3)
             ORDER BY (c.code = ?2) DESC, ifnull(e.semester_no, 0) DESC LIMIT 1",
            params![student, code, base_code(code)],
            |r| r.get(0),
        )
        .optional()?)
}

/// `semester_no IS ?` filter for semester-scoped resources.
const IN_SCOPE: &str = "SELECT id FROM enrollments WHERE student_id = ?1 AND semester_no IS ?2";

// ------------------------------------------------------------------- driver

impl Store {
    pub(crate) fn replace<R: Row>(
        &self,
        student: Option<StudentId>,
        semester: Option<u8>,
        rows: &[R],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace_scoped(
            R::RESOURCE,
            student,
            semester,
            Filter::All,
            rows,
            content_hash,
        )
    }

    /// [`replace`](Self::replace) of the `filter` slice only, bookkept (`sync_state`,
    /// `change_events`) as `resource`.
    pub(crate) fn replace_scoped<R: Row>(
        &self,
        resource: Resource,
        student: Option<StudentId>,
        semester: Option<u8>,
        filter: Filter,
        rows: &[R],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        debug_assert_eq!(resource.is_public(), student.is_none());
        if let Some(row) = rows.iter().find(|r| !r.in_scope(filter)) {
            return Err(Error::OutOfScope {
                resource: resource.as_str(),
                key: row.key(),
            });
        }
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let sid = student.map(|s| s.0);
        if let Some(s) = student {
            ensure_student(&tx, s)?;
        }
        let semester = match (R::SEMESTER_SCOPED, semester) {
            (false, _) => None,
            (true, Some(s)) => Some(s),
            (true, None) => tx.query_row(
                "SELECT current_semester FROM students WHERE id = ?1",
                [sid],
                |r| r.get(0),
            )?,
        };
        let scope = Scope {
            student: sid,
            semester,
            filter,
        };

        let state: Option<(Option<String>, Option<i64>)> = tx
            .query_row(
                "SELECT content_hash, last_success_at FROM sync_state
                 WHERE student_id IS ?1 AND resource = ?2",
                params![sid, resource.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (old_hash, last_success) = state.clone().unwrap_or((None, None));
        let t = now();
        let status = if rows.is_empty() { "empty" } else { "ok" };
        let row_count = i64::try_from(rows.len()).unwrap_or(i64::MAX);

        if old_hash.as_deref() == Some(content_hash) {
            write_sync_success(
                &tx,
                sid,
                resource,
                status,
                row_count,
                content_hash,
                t,
                state.is_some(),
            )?;
            tx.commit()?;
            return Ok(ChangeSet::unchanged(resource));
        }

        let old: Vec<R> = R::load(&tx, &scope)?;
        let (mut set, events) = diff(resource, rows, &old)?;
        set.baseline = last_success.is_none();

        R::clear(&tx, &scope)?;
        for row in rows {
            row.insert(&tx, &scope)?;
        }

        if resource.emits_changes() && !set.baseline {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO change_events (student_id, resource, kind, item_key, summary, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (kind, key, summary) in events {
                stmt.execute(params![
                    sid,
                    resource.as_str(),
                    kind.as_str(),
                    key,
                    summary,
                    t
                ])?;
            }
        }

        write_sync_success(
            &tx,
            sid,
            resource,
            status,
            row_count,
            content_hash,
            t,
            state.is_some(),
        )?;
        tx.commit()?;
        Ok(set)
    }
}

/// A change event to record: (kind, item key, summary).
type Event = (ChangeKind, String, String);

/// Diff `new` against `old` by natural key (input order, then removed in
/// stored order). Fails on duplicate keys in `new`.
fn diff<R: Row>(resource: Resource, new: &[R], old: &[R]) -> Result<(ChangeSet, Vec<Event>)> {
    let mut seen = HashSet::with_capacity(new.len());
    let mut new_rows = Vec::with_capacity(new.len());
    for row in new {
        let key = row.key();
        if !seen.insert(key.clone()) {
            return Err(Error::DuplicateKey {
                resource: resource.as_str(),
                key,
            });
        }
        new_rows.push((key, row.comparable()?, row));
    }
    let mut old_map: HashMap<String, (serde_json::Value, String)> = HashMap::new();
    let mut old_order = Vec::with_capacity(old.len());
    for row in old {
        let key = row.key();
        old_order.push(key.clone());
        old_map.insert(key, (row.comparable()?, row.describe()));
    }

    let mut set = ChangeSet {
        resource: Some(resource),
        ..ChangeSet::default()
    };
    let mut events = Vec::new();
    for (key, cmp, row) in new_rows {
        match old_map.get(&key) {
            None => {
                events.push((ChangeKind::Added, key.clone(), row.describe()));
                set.inserted.push(key);
            }
            Some((old_cmp, _)) if *old_cmp != cmp => {
                events.push((ChangeKind::Changed, key.clone(), row.describe()));
                set.changed.push(key);
            }
            Some(_) => {}
        }
    }
    for key in old_order {
        if !seen.contains(&key) {
            let summary = old_map.get(&key).map_or_else(String::new, |o| o.1.clone());
            events.push((ChangeKind::Removed, key.clone(), summary));
            set.removed.push(key);
        }
    }
    Ok((set, events))
}

#[allow(clippy::too_many_arguments)]
fn write_sync_success(
    conn: &Connection,
    sid: Option<i64>,
    resource: Resource,
    status: &str,
    row_count: i64,
    hash: &str,
    t: i64,
    exists: bool,
) -> Result<()> {
    let sql = if exists {
        "UPDATE sync_state SET last_attempt_at = ?3, last_success_at = ?3, last_status = ?4,
             last_error = NULL, row_count = ?5, content_hash = ?6
         WHERE student_id IS ?1 AND resource = ?2"
    } else {
        "INSERT INTO sync_state (student_id, resource, last_attempt_at, last_success_at, last_status, row_count, content_hash)
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6)"
    };
    conn.execute(
        sql,
        params![sid, resource.as_str(), t, status, row_count, hash],
    )?;
    Ok(())
}

// ------------------------------------------------------------ public writes

/// Typed `replace_*` writes. `content_hash` is usually
/// [`content_hash(&rows)`](crate::content_hash) of the parsed page.
impl Store {
    /// Course registration for a semester (credits, category, section, faculty).
    /// Courses missing from `rows` are marked unregistered, never deleted,
    /// because other resources hang off their enrollments.
    pub fn replace_courses(
        &self,
        student: StudentId,
        semester: Option<u8>,
        rows: &[CourseRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), semester, rows, content_hash)
    }

    /// The profile page(s) → the student's own row, with `sync_state` bookkeeping (unlike
    /// [`upsert_student`](Store::upsert_student)). Fields that are `None` keep their stored
    /// value; `reg_number` is the change key and is not rewritten.
    pub fn replace_profile(
        &self,
        student: StudentId,
        profile: &StudentRecord,
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(
            Some(student),
            None,
            std::slice::from_ref(profile),
            content_hash,
        )
    }

    pub fn replace_attendance_summary(
        &self,
        student: StudentId,
        semester: Option<u8>,
        rows: &[AttendanceSummaryRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), semester, rows, content_hash)
    }

    /// Hour-wise grid / absent hours. Replaces all of the student's logs.
    pub fn replace_attendance_logs(
        &self,
        student: StudentId,
        rows: &[AttendanceLogRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), None, rows, content_hash)
    }

    pub fn replace_attendance_monthly(
        &self,
        student: StudentId,
        rows: &[AttendanceMonthlyRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), None, rows, content_hash)
    }

    pub fn replace_internal_marks(
        &self,
        student: StudentId,
        semester: Option<u8>,
        rows: &[InternalMarkRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), semester, rows, content_hash)
    }

    /// All grade attempts of all semesters (each row carries its semester).
    pub fn replace_grades(
        &self,
        student: StudentId,
        rows: &[GradeRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), None, rows, content_hash)
    }

    pub fn replace_semester_results(
        &self,
        student: StudentId,
        rows: &[SemesterResultRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), None, rows, content_hash)
    }

    pub fn replace_timetable(
        &self,
        student: StudentId,
        semester: Option<u8>,
        rows: &[TimetableSlotRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), semester, rows, content_hash)
    }

    pub fn replace_exam_schedule(
        &self,
        student: StudentId,
        semester: Option<u8>,
        rows: &[ExamRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), semester, rows, content_hash)
    }

    /// `None` = no allocation (day scholar, or vacated).
    pub fn replace_hostel(
        &self,
        student: StudentId,
        row: Option<&HostelRow>,
        content_hash: &str,
    ) -> Result<ChangeSet> {
        let rows: Vec<HostelRow> = row.cloned().into_iter().collect();
        self.replace(Some(student), None, &rows, content_hash)
    }

    /// Replace every stored hostel log of the student.
    pub fn replace_hostel_logs(
        &self,
        student: StudentId,
        rows: &[HostelLogRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), None, rows, content_hash)
    }

    /// Replace the hostel logs dated `from..=to` (the range the portal was asked for); logs
    /// outside it are kept, so earlier ranges (past semesters) stay. Every row must lie in the
    /// range ([`Error::OutOfScope`] otherwise). `sync_state.row_count` counts this range only.
    pub fn replace_hostel_logs_in_range(
        &self,
        student: StudentId,
        from: NaiveDate,
        to: NaiveDate,
        rows: &[HostelLogRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace_scoped(
            Resource::HostelLogs,
            Some(student),
            None,
            Filter::Dates(from, to),
            rows,
            content_hash,
        )
    }

    /// Replace the fee dues of one portal tab: `resource` is one of the per-source fee-due
    /// resources ([`Resource::fee_due_source`]); only rows with that `source` are deleted, so
    /// one tab's write never touches another tab's dues. Every row must carry that `source`
    /// ([`Error::OutOfScope`] otherwise).
    ///
    /// # Panics
    ///
    /// If `resource` is not a fee-due resource (a caller bug).
    pub fn replace_fee_dues(
        &self,
        student: StudentId,
        resource: Resource,
        rows: &[FeeDueRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        let source = resource
            .fee_due_source()
            .unwrap_or_else(|| panic!("{resource} is not a fee-due resource"));
        self.replace_scoped(
            resource,
            Some(student),
            None,
            Filter::Source(source),
            rows,
            content_hash,
        )
    }

    pub fn replace_payment_receipts(
        &self,
        student: StudentId,
        rows: &[ReceiptRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), None, rows, content_hash)
    }

    pub fn replace_announcements(
        &self,
        rows: &[AnnouncementRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(None, None, rows, content_hash)
    }

    pub fn replace_calendar(
        &self,
        rows: &[CalendarEventRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(None, None, rows, content_hash)
    }

    pub fn replace_mess_menu(&self, rows: &[MessMenuRow], content_hash: &str) -> Result<ChangeSet> {
        self.replace(None, None, rows, content_hash)
    }

    pub fn replace_period_times(
        &self,
        rows: &[PeriodTimeRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(None, None, rows, content_hash)
    }

    pub fn replace_curriculum(
        &self,
        rows: &[CurriculumRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(None, None, rows, content_hash)
    }
}

// ------------------------------------------------------------ row impls

impl Row for CourseRow {
    const RESOURCE: Resource = Resource::Courses;
    const SEMESTER_SCOPED: bool = true;

    fn key(&self) -> String {
        self.course_code.clone()
    }
    fn describe(&self) -> String {
        title_or_code(self.course_title.as_ref(), &self.course_code).to_owned()
    }
    fn comparable(&self) -> Result<serde_json::Value> {
        Ok(serde_json::to_value(self)?)
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT c.code, c.title, c.credits, c.category, e.section, f.name, f.staff_code,
                    e.gcr_code
             FROM enrollments e JOIN courses c ON c.id = e.course_id
             LEFT JOIN faculty f ON f.id = e.faculty_id
             WHERE e.student_id = ?1 AND e.semester_no IS ?2 AND e.registered = 1 ORDER BY e.id",
            params![s.sid()?, s.semester],
            |r| {
                Ok(CourseRow {
                    course_code: r.get(0)?,
                    course_title: r.get(1)?,
                    credits: r.get(2)?,
                    category: r.get(3)?,
                    section: r.get(4)?,
                    faculty_name: r.get(5)?,
                    faculty_code: r.get(6)?,
                    gcr_code: r.get(7)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "UPDATE enrollments SET registered = 0 WHERE student_id = ?1 AND semester_no IS ?2",
            params![s.sid()?, s.semester],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let course = ensure_course(
            conn,
            &self.course_code,
            self.course_title.as_deref(),
            self.credits,
            self.category.as_deref(),
        )?;
        let e = ensure_enrollment(conn, s.sid()?, course, s.semester)?;
        let faculty = match (self.faculty_code.as_deref(), self.faculty_name.as_deref()) {
            (Some(code), Some(name)) => Some(ensure_coded_faculty(conn, code, name)?),
            (_, Some(name)) => Some(ensure_faculty(conn, name)?),
            _ => None,
        };
        conn.execute(
            "UPDATE enrollments SET registered = 1, section = ?2,
                 faculty_id = coalesce(?3, faculty_id), gcr_code = ?4, updated_at = unixepoch()
             WHERE id = ?1",
            params![e, self.section, faculty, self.gcr_code],
        )?;
        Ok(())
    }
}

impl Row for AttendanceSummaryRow {
    const RESOURCE: Resource = Resource::AttendanceSummary;
    const SEMESTER_SCOPED: bool = true;

    fn key(&self) -> String {
        self.course_code.clone()
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT c.code, c.title, a.total_hours, a.present_hours, a.absent_hours, a.portal_percentage
             FROM attendance_summary a JOIN enrollments e ON e.id = a.enrollment_id
             JOIN courses c ON c.id = e.course_id
             WHERE e.student_id = ?1 AND e.semester_no IS ?2",
            params![s.sid()?, s.semester],
            |r| {
                Ok(AttendanceSummaryRow {
                    course_code: r.get(0)?,
                    course_title: r.get(1)?,
                    total_hours: r.get(2)?,
                    present_hours: r.get(3)?,
                    absent_hours: r.get(4)?,
                    portal_percentage: r.get(5)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            &format!("DELETE FROM attendance_summary WHERE enrollment_id IN ({IN_SCOPE})"),
            params![s.sid()?, s.semester],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let e = enroll(
            conn,
            s.sid()?,
            s.semester,
            &self.course_code,
            self.course_title.as_ref(),
        )?;
        conn.execute(
            "INSERT INTO attendance_summary (enrollment_id, total_hours, present_hours, absent_hours, portal_percentage)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![e, self.total_hours, self.present_hours, self.absent_hours, self.portal_percentage],
        )?;
        Ok(())
    }
}

impl Row for AttendanceLogRow {
    const RESOURCE: Resource = Resource::AttendanceLogs;

    fn key(&self) -> String {
        format!("{}#{}", date_sql(self.log_date), self.period_no)
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT log_date, period_no, course_code, status FROM attendance_logs WHERE student_id = ?1",
            [s.sid()?],
            |r| {
                Ok(AttendanceLogRow {
                    log_date: col_date(r, 0)?,
                    period_no: r.get(1)?,
                    course_code: r.get(2)?,
                    status: r.get(3)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "DELETE FROM attendance_logs WHERE student_id = ?1",
            [s.sid()?],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let sid = s.sid()?;
        let e = match &self.course_code {
            Some(code) => find_enrollment(conn, sid, code)?,
            None => None,
        };
        conn.execute(
            "INSERT INTO attendance_logs (student_id, enrollment_id, course_code, log_date, period_no, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![sid, e, self.course_code, date_sql(self.log_date), self.period_no, self.status],
        )?;
        Ok(())
    }
}

impl Row for AttendanceMonthlyRow {
    const RESOURCE: Resource = Resource::AttendanceMonthly;

    fn key(&self) -> String {
        self.month.clone()
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT month, present_hours, absent_hours, od_present_hours, od_absent_hours, medical_hours
             FROM attendance_monthly WHERE student_id = ?1",
            [s.sid()?],
            |r| {
                Ok(AttendanceMonthlyRow {
                    month: r.get(0)?,
                    present_hours: r.get(1)?,
                    absent_hours: r.get(2)?,
                    od_present_hours: r.get(3)?,
                    od_absent_hours: r.get(4)?,
                    medical_hours: r.get(5)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "DELETE FROM attendance_monthly WHERE student_id = ?1",
            [s.sid()?],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO attendance_monthly (student_id, month, present_hours, absent_hours,
                 od_present_hours, od_absent_hours, medical_hours)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                s.sid()?,
                self.month,
                self.present_hours,
                self.absent_hours,
                self.od_present_hours,
                self.od_absent_hours,
                self.medical_hours
            ],
        )?;
        Ok(())
    }
}

impl Row for InternalMarkRow {
    const RESOURCE: Resource = Resource::InternalMarks;
    const SEMESTER_SCOPED: bool = true;

    /// `<CODE>::<raw label>`, the id opennet's marks feature expects.
    fn key(&self) -> String {
        format!("{}::{}", self.course_code, self.component)
    }
    fn describe(&self) -> String {
        format!(
            "{} in {}",
            self.component,
            title_or_code(self.course_title.as_ref(), &self.course_code)
        )
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT c.code, c.title, m.component, m.raw_text, m.marks_obtained, m.max_marks
             FROM internal_marks m JOIN enrollments e ON e.id = m.enrollment_id
             JOIN courses c ON c.id = e.course_id
             WHERE e.student_id = ?1 AND e.semester_no IS ?2 ORDER BY m.id",
            params![s.sid()?, s.semester],
            |r| {
                Ok(InternalMarkRow {
                    course_code: r.get(0)?,
                    course_title: r.get(1)?,
                    component: r.get(2)?,
                    raw_text: r.get(3)?,
                    marks_obtained: r.get(4)?,
                    max_marks: r.get(5)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            &format!("DELETE FROM internal_marks WHERE enrollment_id IN ({IN_SCOPE})"),
            params![s.sid()?, s.semester],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let e = enroll(
            conn,
            s.sid()?,
            s.semester,
            &self.course_code,
            self.course_title.as_ref(),
        )?;
        conn.execute(
            "INSERT INTO internal_marks (enrollment_id, component, raw_text, marks_obtained, max_marks)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![e, self.component, self.raw_text, self.marks_obtained, self.max_marks],
        )?;
        Ok(())
    }
}

impl Row for GradeRow {
    const RESOURCE: Resource = Resource::Grades;

    fn key(&self) -> String {
        format!("{}@{}", self.course_code, self.exam_session)
    }
    fn describe(&self) -> String {
        format!(
            "{} in {}",
            self.grade,
            title_or_code(self.course_title.as_ref(), &self.course_code)
        )
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT c.code, c.title, e.semester_no, g.exam_session, g.grade, c.credits, g.cia_marks
             FROM grades g JOIN enrollments e ON e.id = g.enrollment_id
             JOIN courses c ON c.id = e.course_id
             WHERE e.student_id = ?1 ORDER BY g.id",
            [s.sid()?],
            |r| {
                Ok(GradeRow {
                    course_code: r.get(0)?,
                    course_title: r.get(1)?,
                    semester_no: r.get(2)?,
                    exam_session: r.get(3)?,
                    grade: r.get(4)?,
                    credits: r.get(5)?,
                    cia_marks: r.get(6)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "DELETE FROM grades WHERE enrollment_id IN (SELECT id FROM enrollments WHERE student_id = ?1)",
            [s.sid()?],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let course = ensure_course(
            conn,
            &self.course_code,
            self.course_title.as_deref(),
            self.credits,
            None,
        )?;
        let e = ensure_enrollment(conn, s.sid()?, course, Some(self.semester_no))?;
        conn.execute(
            "INSERT INTO grades (enrollment_id, exam_session, grade, cia_marks) VALUES (?1, ?2, ?3, ?4)",
            params![e, self.exam_session, self.grade, self.cia_marks],
        )?;
        Ok(())
    }
}

/// The profile page: one row, the student's own `students` row. `clear` is a no-op and
/// `insert` updates in place with the same `None`-keeps-stored rule as
/// [`Store::upsert_student`]; `reg_number` is the key and is never rewritten.
impl Row for StudentRecord {
    const RESOURCE: Resource = Resource::Profile;

    fn key(&self) -> String {
        self.reg_number.clone()
    }
    fn comparable(&self) -> Result<serde_json::Value> {
        Ok(serde_json::to_value(self)?)
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT reg_number, name, program, school, department, current_semester, residence
             FROM students WHERE id = ?1",
            [s.sid()?],
            |r| {
                let name: String = r.get(1)?;
                let residence: Option<String> = r.get(6)?;
                Ok(StudentRecord {
                    reg_number: r.get(0)?,
                    name: (!name.is_empty()).then_some(name),
                    program: r.get(2)?,
                    school: r.get(3)?,
                    department: r.get(4)?,
                    current_semester: r.get(5)?,
                    residence: residence.as_deref().and_then(Residence::from_name),
                })
            },
        )
    }
    fn clear(_conn: &Connection, _s: &Scope) -> Result<()> {
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "UPDATE students SET
                 name             = coalesce(?2, name),
                 program          = coalesce(?3, program),
                 school           = coalesce(?4, school),
                 department       = coalesce(?5, department),
                 current_semester = coalesce(?6, current_semester),
                 residence        = coalesce(?7, residence),
                 updated_at       = unixepoch()
             WHERE id = ?1",
            params![
                s.sid()?,
                self.name,
                self.program,
                self.school,
                self.department,
                self.current_semester,
                self.residence.map(Residence::as_str),
            ],
        )?;
        Ok(())
    }
}

impl Row for SemesterResultRow {
    const RESOURCE: Resource = Resource::SemesterResults;

    fn key(&self) -> String {
        self.semester_no.to_string()
    }
    fn describe(&self) -> String {
        format!("Semester {} results", self.semester_no)
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT semester_no, sgpa, cgpa FROM semester_results WHERE student_id = ?1",
            [s.sid()?],
            |r| {
                Ok(SemesterResultRow {
                    semester_no: r.get(0)?,
                    sgpa: r.get(1)?,
                    cgpa: r.get(2)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "DELETE FROM semester_results WHERE student_id = ?1",
            [s.sid()?],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO semester_results (student_id, semester_no, sgpa, cgpa) VALUES (?1, ?2, ?3, ?4)",
            params![s.sid()?, self.semester_no, self.sgpa, self.cgpa],
        )?;
        Ok(())
    }
}

impl Row for TimetableSlotRow {
    const RESOURCE: Resource = Resource::Timetable;
    const SEMESTER_SCOPED: bool = true;

    fn key(&self) -> String {
        format!(
            "{}@{}#{}",
            self.course_code, self.day_of_week, self.period_no
        )
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT c.code, c.title, t.day_of_week, t.period_no, t.venue, f.name
             FROM timetable_slots t JOIN enrollments e ON e.id = t.enrollment_id
             JOIN courses c ON c.id = e.course_id LEFT JOIN faculty f ON f.id = e.faculty_id
             WHERE e.student_id = ?1 AND e.semester_no IS ?2",
            params![s.sid()?, s.semester],
            |r| {
                Ok(TimetableSlotRow {
                    course_code: r.get(0)?,
                    course_title: r.get(1)?,
                    day_of_week: r.get(2)?,
                    period_no: r.get(3)?,
                    venue: r.get(4)?,
                    faculty_name: r.get(5)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            &format!("DELETE FROM timetable_slots WHERE enrollment_id IN ({IN_SCOPE})"),
            params![s.sid()?, s.semester],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let e = enroll(
            conn,
            s.sid()?,
            s.semester,
            &self.course_code,
            self.course_title.as_ref(),
        )?;
        if let Some(name) = &self.faculty_name {
            let f = ensure_faculty(conn, name)?;
            conn.execute(
                "UPDATE enrollments SET faculty_id = ?2 WHERE id = ?1",
                params![e, f],
            )?;
        }
        conn.execute(
            "INSERT INTO timetable_slots (enrollment_id, day_of_week, period_no, venue) VALUES (?1, ?2, ?3, ?4)",
            params![e, self.day_of_week, self.period_no, self.venue],
        )?;
        Ok(())
    }
}

impl Row for ExamRow {
    const RESOURCE: Resource = Resource::ExamSchedule;
    const SEMESTER_SCOPED: bool = true;

    fn key(&self) -> String {
        format!("{}::{}", self.course_code, self.exam_type)
    }
    fn describe(&self) -> String {
        let what = if self.exam_type.is_empty() {
            "Exam"
        } else {
            &self.exam_type
        };
        let when = self.exam_date.map_or_else(|| "TBA".to_owned(), date_sql);
        format!(
            "{what} for {} on {when}",
            title_or_code(self.course_title.as_ref(), &self.course_code)
        )
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT c.code, c.title, x.exam_type, x.exam_date, x.start_time, x.end_time,
                    x.session_label, x.venue, x.seat, x.status_note
             FROM exam_schedules x JOIN enrollments e ON e.id = x.enrollment_id
             JOIN courses c ON c.id = e.course_id
             WHERE e.student_id = ?1 AND e.semester_no IS ?2",
            params![s.sid()?, s.semester],
            |r| {
                Ok(ExamRow {
                    course_code: r.get(0)?,
                    course_title: r.get(1)?,
                    exam_type: r.get(2)?,
                    exam_date: col_opt_date(r, 3)?,
                    start_time: col_opt_time(r, 4)?,
                    end_time: col_opt_time(r, 5)?,
                    session_label: r.get(6)?,
                    venue: r.get(7)?,
                    seat: r.get(8)?,
                    status_note: r.get(9)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            &format!("DELETE FROM exam_schedules WHERE enrollment_id IN ({IN_SCOPE})"),
            params![s.sid()?, s.semester],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let e = enroll(
            conn,
            s.sid()?,
            s.semester,
            &self.course_code,
            self.course_title.as_ref(),
        )?;
        conn.execute(
            "INSERT INTO exam_schedules (enrollment_id, exam_type, exam_date, start_time, end_time,
                 session_label, venue, seat, status_note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                e,
                self.exam_type,
                opt_date_sql(self.exam_date),
                opt_time_sql(self.start_time),
                opt_time_sql(self.end_time),
                self.session_label,
                self.venue,
                self.seat,
                self.status_note
            ],
        )?;
        Ok(())
    }
}

impl Row for HostelRow {
    const RESOURCE: Resource = Resource::Hostel;

    fn key(&self) -> String {
        "hostel".to_owned()
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT hostel_name, room_no, mess_name, allocated_on FROM hostel_allocations WHERE student_id = ?1",
            [s.sid()?],
            |r| {
                Ok(HostelRow {
                    hostel_name: r.get(0)?,
                    room_no: r.get(1)?,
                    mess_name: r.get(2)?,
                    allocated_on: col_opt_date(r, 3)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "DELETE FROM hostel_allocations WHERE student_id = ?1",
            [s.sid()?],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO hostel_allocations (student_id, hostel_name, room_no, mess_name, allocated_on)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                s.sid()?,
                self.hostel_name,
                self.room_no,
                self.mess_name,
                opt_date_sql(self.allocated_on)
            ],
        )?;
        Ok(())
    }
}

impl Row for HostelLogRow {
    const RESOURCE: Resource = Resource::HostelLogs;

    fn key(&self) -> String {
        format!(
            "{}T{}",
            date_sql(self.log_date),
            self.log_time.map_or_else(String::new, time_sql)
        )
    }
    fn in_scope(&self, filter: Filter) -> bool {
        match filter {
            Filter::Dates(from, to) => (from..=to).contains(&self.log_date),
            _ => true,
        }
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        let (from, to) = s.filter.dates();
        query_vec(
            conn,
            "SELECT log_date, log_time, direction FROM hostel_logs WHERE student_id = ?1
               AND (?2 IS NULL OR log_date BETWEEN ?2 AND ?3)",
            params![s.sid()?, from, to],
            |r| {
                Ok(HostelLogRow {
                    log_date: col_date(r, 0)?,
                    log_time: col_opt_time(r, 1)?,
                    direction: r.get(2)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        let (from, to) = s.filter.dates();
        conn.execute(
            "DELETE FROM hostel_logs WHERE student_id = ?1
               AND (?2 IS NULL OR log_date BETWEEN ?2 AND ?3)",
            params![s.sid()?, from, to],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO hostel_logs (student_id, log_date, log_time, direction) VALUES (?1, ?2, ?3, ?4)",
            params![
                s.sid()?,
                date_sql(self.log_date),
                opt_time_sql(self.log_time),
                self.direction
            ],
        )?;
        Ok(())
    }
}

impl Row for FeeDueRow {
    /// Unused: fee dues are always written per source by `replace_fee_dues`, which names the
    /// resource.
    const RESOURCE: Resource = Resource::FeeDuesSastra;

    fn key(&self) -> String {
        self.demand_key.clone()
    }
    fn describe(&self) -> String {
        match self.due_date {
            Some(d) => format!(
                "{}: {} due {}",
                self.fee_type,
                rupees(self.amount_paise),
                date_sql(d)
            ),
            None => format!("{}: {}", self.fee_type, rupees(self.amount_paise)),
        }
    }
    fn comparable(&self) -> Result<serde_json::Value> {
        // Title/whitespace edits are not changes (opennet fees spec).
        let mut v = serde_json::to_value(self)?;
        if let Some(map) = v.as_object_mut() {
            map.remove("fee_type");
        }
        Ok(v)
    }
    fn in_scope(&self, filter: Filter) -> bool {
        match filter {
            Filter::Source(source) => self.source.as_deref() == Some(source),
            _ => true,
        }
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT demand_key, source, category, fee_type, academic_year, amount_paise, paid_paise, due_date, status,
                    semester
             FROM fee_dues WHERE student_id = ?1 AND (?2 IS NULL OR source = ?2) ORDER BY id",
            params![s.sid()?, s.filter.source()],
            |r| {
                Ok(FeeDueRow {
                    demand_key: r.get(0)?,
                    source: r.get(1)?,
                    category: r.get(2)?,
                    fee_type: r.get(3)?,
                    academic_year: r.get(4)?,
                    amount_paise: r.get(5)?,
                    paid_paise: r.get(6)?,
                    due_date: col_opt_date(r, 7)?,
                    status: r.get(8)?,
                    semester: r.get(9)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "DELETE FROM fee_dues WHERE student_id = ?1 AND (?2 IS NULL OR source = ?2)",
            params![s.sid()?, s.filter.source()],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO fee_dues (student_id, demand_key, source, category, fee_type, academic_year,
                 amount_paise, paid_paise, due_date, status, semester)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                s.sid()?,
                self.demand_key,
                self.source,
                self.category,
                self.fee_type,
                self.academic_year,
                self.amount_paise,
                self.paid_paise,
                opt_date_sql(self.due_date),
                self.status,
                self.semester
            ],
        )?;
        Ok(())
    }
}

impl Row for ReceiptRow {
    const RESOURCE: Resource = Resource::PaymentReceipts;

    fn key(&self) -> String {
        self.receipt_no.clone()
    }
    fn describe(&self) -> String {
        format!("Receipt {}: {}", self.receipt_no, rupees(self.amount_paise))
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT receipt_no, paid_on, fee_type, mode, amount_paise, source, category, semester
             FROM payment_receipts WHERE student_id = ?1 ORDER BY id",
            [s.sid()?],
            |r| {
                Ok(ReceiptRow {
                    receipt_no: r.get(0)?,
                    paid_on: col_opt_date(r, 1)?,
                    fee_type: r.get(2)?,
                    mode: r.get(3)?,
                    amount_paise: r.get(4)?,
                    source: r.get(5)?,
                    category: r.get(6)?,
                    semester: r.get(7)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "DELETE FROM payment_receipts WHERE student_id = ?1",
            [s.sid()?],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO payment_receipts (student_id, receipt_no, paid_on, fee_type, mode, amount_paise,
                 source, category, semester)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                s.sid()?,
                self.receipt_no,
                opt_date_sql(self.paid_on),
                self.fee_type,
                self.mode,
                self.amount_paise,
                self.source,
                self.category,
                self.semester
            ],
        )?;
        Ok(())
    }
}

impl Row for AnnouncementRow {
    const RESOURCE: Resource = Resource::Announcements;

    fn key(&self) -> String {
        self.url.clone()
    }
    fn describe(&self) -> String {
        self.title.clone()
    }
    fn load(conn: &Connection, _: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT url, kind, title, published_on FROM announcements ORDER BY id",
            [],
            |r| {
                Ok(AnnouncementRow {
                    url: r.get(0)?,
                    kind: r.get(1)?,
                    title: r.get(2)?,
                    published_on: col_opt_date(r, 3)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute("DELETE FROM announcements", [])?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO announcements (url, kind, title, published_on) VALUES (?1, ?2, ?3, ?4)",
            params![
                self.url,
                self.kind,
                self.title,
                opt_date_sql(self.published_on)
            ],
        )?;
        Ok(())
    }
}

impl Row for CalendarEventRow {
    const RESOURCE: Resource = Resource::Calendar;

    fn key(&self) -> String {
        format!(
            "{}@{}",
            self.event,
            self.start_date.map_or_else(String::new, date_sql)
        )
    }
    fn describe(&self) -> String {
        self.event.clone()
    }
    fn load(conn: &Connection, _: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT event, start_date, end_date, pdf_url FROM calendar_events ORDER BY id",
            [],
            |r| {
                Ok(CalendarEventRow {
                    event: r.get(0)?,
                    start_date: col_opt_date(r, 1)?,
                    end_date: col_opt_date(r, 2)?,
                    pdf_url: r.get(3)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute("DELETE FROM calendar_events", [])?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO calendar_events (event, start_date, end_date, pdf_url) VALUES (?1, ?2, ?3, ?4)",
            params![
                self.event,
                opt_date_sql(self.start_date),
                opt_date_sql(self.end_date),
                self.pdf_url
            ],
        )?;
        Ok(())
    }
}

impl Row for MessMenuRow {
    const RESOURCE: Resource = Resource::MessMenu;

    fn key(&self) -> String {
        format!(
            "{}@{}@{}",
            self.mess_name,
            date_sql(self.menu_date),
            self.meal
        )
    }
    fn load(conn: &Connection, _: &Scope) -> Result<Vec<Self>> {
        let raw = query_vec(
            conn,
            "SELECT mess_name, menu_date, meal, items FROM mess_menu ORDER BY id",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    col_date(r, 1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )?;
        raw.into_iter()
            .map(|(mess_name, menu_date, meal, items)| {
                Ok(MessMenuRow {
                    mess_name,
                    menu_date,
                    meal,
                    items: serde_json::from_str(&items)?,
                })
            })
            .collect()
    }
    fn clear(conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute("DELETE FROM mess_menu", [])?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO mess_menu (mess_name, menu_date, meal, items) VALUES (?1, ?2, ?3, ?4)",
            params![
                self.mess_name,
                date_sql(self.menu_date),
                self.meal,
                serde_json::to_string(&self.items)?
            ],
        )?;
        Ok(())
    }
}

impl Row for PeriodTimeRow {
    const RESOURCE: Resource = Resource::PeriodTimes;

    fn key(&self) -> String {
        self.period_no.to_string()
    }
    fn load(conn: &Connection, _: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT period_no, start_time, end_time FROM period_times",
            [],
            |r| {
                Ok(PeriodTimeRow {
                    period_no: r.get(0)?,
                    start_time: col_time(r, 1)?,
                    end_time: col_time(r, 2)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute("DELETE FROM period_times", [])?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO period_times (period_no, start_time, end_time) VALUES (?1, ?2, ?3)",
            params![
                self.period_no,
                time_sql(self.start_time),
                time_sql(self.end_time)
            ],
        )?;
        Ok(())
    }
}

impl Row for CurriculumRow {
    const RESOURCE: Resource = Resource::Curriculum;

    fn key(&self) -> String {
        format!(
            "{}/{}/{}/{}/{}",
            self.school,
            self.program,
            self.batch.as_deref().unwrap_or_default(),
            self.semester_no,
            self.course_code
        )
    }
    fn comparable(&self) -> Result<serde_json::Value> {
        Ok(serde_json::to_value(self)?)
    }
    fn load(conn: &Connection, _: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT p.school, p.program, p.batch, c.semester_no, c.course_code, c.course_title, c.credits, c.pdf_url
             FROM curriculum_courses c JOIN programs p ON p.id = c.program_id",
            [],
            |r| {
                Ok(CurriculumRow {
                    school: r.get(0)?,
                    program: r.get(1)?,
                    batch: r.get(2)?,
                    semester_no: r.get(3)?,
                    course_code: r.get(4)?,
                    course_title: r.get(5)?,
                    credits: r.get(6)?,
                    pdf_url: r.get(7)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, _: &Scope) -> Result<()> {
        conn.execute("DELETE FROM programs", [])?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, _: &Scope) -> Result<()> {
        let found: Option<i64> = conn
            .query_row(
                "SELECT id FROM programs WHERE school = ?1 AND program = ?2 AND batch IS ?3",
                params![self.school, self.program, self.batch],
                |r| r.get(0),
            )
            .optional()?;
        let program = if let Some(id) = found {
            id
        } else {
            conn.execute(
                "INSERT INTO programs (school, program, batch) VALUES (?1, ?2, ?3)",
                params![self.school, self.program, self.batch],
            )?;
            conn.last_insert_rowid()
        };
        conn.execute(
            "INSERT INTO curriculum_courses (program_id, semester_no, course_code, course_title, credits, pdf_url)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                program,
                self.semester_no,
                self.course_code,
                self.course_title,
                self.credits,
                self.pdf_url
            ],
        )?;
        Ok(())
    }
}
