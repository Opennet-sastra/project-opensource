//! Academics resources: profile, courses, timetable, internal marks, grades, semester results
//! and the end-semester exam schedule.
//!
//! | Resource | Page(s) | Storage write |
//! |---|---|---|
//! | [`Profile`] | `usermanager/home.jsp` side panel | `replace_profile` |
//! | [`Courses`] | resource 4 (all semesters) + 40 (current semester: faculty, GCR code) | `replace_courses`, once per semester |
//! | [`Timetable`] | `academy/frmStudentTimetable.jsp` | `replace_timetable` (+ `replace_period_times`) |
//! | [`InternalMarks`] | resource 22 | `replace_internal_marks` |
//! | [`Grades`] | resource 28 | `replace_grades` |
//! | [`SemesterResults`] | resource 28 (SGPA table, CGPA row) | `replace_semester_results` |
//! | [`ExamSchedule`] | resources 23 + 29 (+ 27 hall plan) | `replace_exam_schedule` |
//!
//! Current-semester resources are written for the **stored** `current_semester` (set by
//! [`Profile`], which therefore runs first in [`SYNC_PRIORITY`](crate::SYNC_PRIORITY)), the same
//! value attendance uses, so all of them land on the same enrollments.

use crate::registry::PortalResource;
use async_trait::async_trait;
use sastrakit_storage::{
    ChangeSet, CourseRow, ExamRow, GradeRow, InternalMarkRow, PeriodTimeRow, Resource,
    SemesterResultRow, Store, StudentId, StudentRecord, TimetableSlotRow,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use swi_core::{FetchResult, Session};
use swi_portal::{
    modules::{
        courses::{self, Course},
        current_courses::{self, CurrentCourse},
        exam_schedule::{self, HallPlanEntry, NominalRollEntry, ScheduledExam},
        grades::{self, Grades as GradesReport},
        internal_marks::{self, InternalMarks as MarksReport},
        profile::{self, HomeInfo},
        timetable::{self, Timetable as TimetableReport},
    },
    PortalClient,
};

/// `exam_type` stored for every row of the end-semester schedule / nominal roll.
pub const END_SEMESTER: &str = "End semester";

/// Component label stored for the portal's CIA total ("CIA Marks" table), next to the
/// individual components. It is the portal's own (weighted) total, not a sum of components.
pub const CIA_TOTAL_COMPONENT: &str = "CIA Mark";

/// The stored current semester of `student` (what attendance uses too).
fn current_semester(store: &Store, student: StudentId) -> sastrakit_storage::Result<Option<u8>> {
    Ok(store
        .students()?
        .into_iter()
        .find(|s| s.id == student)
        .and_then(|s| s.current_semester))
}

fn small(v: u32) -> Option<u8> {
    u8::try_from(v).ok()
}

/// Make keys unique by appending ` (2)`, ` (3)`, ... to repeats, so one odd duplicate row on the
/// portal cannot fail the whole write with `DuplicateKey`.
fn dedup_by<T>(rows: &mut [T], key: impl Fn(&T) -> String, mut rename: impl FnMut(&mut T, u32)) {
    let mut seen = HashSet::new();
    for row in rows.iter_mut() {
        let mut n = 1;
        while !seen.insert(format!("{}#{n}", key(row))) {
            n += 1;
        }
        if n > 1 {
            rename(row, n);
        }
    }
}

// ── profile ────────────────────────────────────────────────────────────────

/// Home page side panel → the student's row (name, programme, current semester).
pub(crate) struct Profile;

#[async_trait]
impl PortalResource for Profile {
    type Output = HomeInfo;
    type Rows = StudentRecord;

    fn resource(&self) -> Resource {
        Resource::Profile
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<HomeInfo>> {
        profile::fetch_home(client, session).await
    }

    fn to_rows(&self, page: HomeInfo) -> StudentRecord {
        StudentRecord {
            reg_number: page.reg_no,
            name: page.name,
            program: page.programme,
            school: None,
            department: None,
            current_semester: page.semester.map(|s| s.value),
            residence: None,
        }
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &StudentRecord,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_profile(student, rows, content_hash)
    }
}

// ── courses ────────────────────────────────────────────────────────────────

/// One course with the semester it belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct SemesterCourse {
    pub semester: u8,
    pub row: CourseRow,
}

/// Resource 4 (every course so far) plus resource 40 (current semester: faculty, GCR code).
#[derive(Debug, Clone, Default)]
pub(crate) struct CoursePages {
    pub history: Vec<Course>,
    pub current: Vec<CurrentCourse>,
}

/// Resources 4 + 40 → `replace_courses` per semester (resource 4 lists every semester so far;
/// resource 40 adds faculty and GCR code to the current semester's courses, and any current
/// course resource 4 does not list yet). Resource 4 must succeed; a resource-40 failure other
/// than session expiry is logged and ignored (stored faculty links are kept).
pub(crate) struct Courses;

#[async_trait]
impl PortalResource for Courses {
    type Output = CoursePages;
    type Rows = Vec<SemesterCourse>;

    fn resource(&self) -> Resource {
        Resource::Courses
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<CoursePages>> {
        let history = match courses::fetch(client, session).await? {
            FetchResult::Fresh(v) => v,
            FetchResult::Empty => Vec::new(),
            FetchResult::Failed { error, .. } => return Ok(FetchResult::failed(error)),
        };
        // ── academics extras: resource 40 ──
        let current = match current_courses::fetch(client, session).await? {
            FetchResult::Fresh(v) => v,
            FetchResult::Empty => Vec::new(),
            FetchResult::Failed {
                error: e @ swi_core::Error::SessionExpired,
                ..
            } => return Ok(FetchResult::failed(e)),
            FetchResult::Failed { error, .. } => {
                log::warn!("current-semester courses ignored: {error}");
                Vec::new()
            }
        };
        Ok(if history.is_empty() && current.is_empty() {
            FetchResult::Empty
        } else {
            FetchResult::Fresh(CoursePages { history, current })
        })
    }

    fn to_rows(&self, pages: CoursePages) -> Vec<SemesterCourse> {
        let mut rows: Vec<SemesterCourse> = pages
            .history
            .into_iter()
            .filter_map(|c| {
                Some(SemesterCourse {
                    semester: c.semester.and_then(|s| small(s.value))?,
                    row: CourseRow {
                        course_code: c.code,
                        course_title: c.title,
                        credits: c.credits.map(|r| r.value),
                        ..CourseRow::default()
                    },
                })
            })
            .collect();
        // ── academics extras: merge resource 40 into its semester's rows ──
        for c in pages.current {
            let Some(semester) = c.semester.as_ref().and_then(|s| small(s.value)) else {
                continue;
            };
            let at = rows
                .iter()
                .position(|r| r.semester == semester && r.row.course_code == c.code)
                .unwrap_or_else(|| {
                    rows.push(SemesterCourse {
                        semester,
                        row: CourseRow {
                            course_code: c.code.clone(),
                            course_title: c.title.clone(),
                            ..CourseRow::default()
                        },
                    });
                    rows.len() - 1
                });
            let row = &mut rows[at].row;
            row.faculty_name = c.faculty_name;
            row.faculty_code = c.faculty_code;
            row.gcr_code = c.gcr_code;
        }
        // A code listed twice in one semester would be a duplicate key: keep the first.
        let mut seen = HashSet::new();
        rows.retain(|r| seen.insert((r.semester, r.row.course_code.clone())));
        rows
    }

    /// One `replace_courses` per semester, in ascending order. Each call gets its own derived
    /// hash (`<hash>#<semester>`), so the per-resource hash skip only applies within a semester.
    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Vec<SemesterCourse>,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        let mut by_semester: BTreeMap<u8, Vec<CourseRow>> = BTreeMap::new();
        for r in rows {
            by_semester
                .entry(r.semester)
                .or_default()
                .push(r.row.clone());
        }
        if by_semester.is_empty() {
            // Empty page: record the sync for the current semester without inventing courses.
            let semester = current_semester(store, student)?;
            return store.replace_courses(student, semester, &[], content_hash);
        }
        let mut total = ChangeSet {
            resource: Some(Resource::Courses),
            unchanged: true,
            ..ChangeSet::default()
        };
        for (semester, group) in by_semester {
            let set = store.replace_courses(
                student,
                Some(semester),
                &group,
                &format!("{content_hash}#{semester}"),
            )?;
            total.unchanged &= set.unchanged;
            total.baseline |= set.baseline;
            total.inserted.extend(set.inserted);
            total.changed.extend(set.changed);
            total.removed.extend(set.removed);
        }
        Ok(total)
    }
}

// ── timetable ──────────────────────────────────────────────────────────────

/// Timetable rows plus the bell schedule read from the same page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct TimetableRows {
    pub slots: Vec<TimetableSlotRow>,
    pub periods: Vec<PeriodTimeRow>,
}

/// Timetable page → `replace_timetable`; its bell schedule also refreshes `period_times`.
pub(crate) struct Timetable;

#[async_trait]
impl PortalResource for Timetable {
    type Output = TimetableReport;
    type Rows = TimetableRows;

    fn resource(&self) -> Resource {
        Resource::Timetable
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<TimetableReport>> {
        timetable::fetch(client, session).await
    }

    fn to_rows(&self, page: TimetableReport) -> TimetableRows {
        let detail = |code: &str, base: &str| {
            page.courses
                .iter()
                .find(|c| c.code == code)
                .or_else(|| page.courses.iter().find(|c| c.base_code == base))
        };
        let mut slots: Vec<TimetableSlotRow> = page
            .slots
            .iter()
            .map(|s| {
                let d = detail(&s.code, &s.base_code);
                TimetableSlotRow {
                    course_code: s.code.clone(),
                    course_title: d.and_then(|d| d.title.clone()),
                    day_of_week: s.day_of_week,
                    period_no: s.period_no,
                    venue: d.and_then(|d| d.venue.clone()),
                    faculty_name: d.and_then(|d| d.faculty.clone()),
                }
            })
            .collect();
        let mut seen = HashSet::new();
        slots.retain(|s| seen.insert((s.course_code.clone(), s.day_of_week, s.period_no)));
        let periods = page
            .periods
            .iter()
            .filter_map(|p| {
                Some(PeriodTimeRow {
                    period_no: p.period_no,
                    start_time: p.start?,
                    end_time: p.end?,
                })
            })
            .collect();
        TimetableRows { slots, periods }
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &TimetableRows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        let semester = current_semester(store, student)?;
        let set = store.replace_timetable(student, semester, &rows.slots, content_hash)?;
        if !rows.periods.is_empty() {
            // The bell schedule is the same for everyone; this page is its only source so far.
            store.replace_period_times(
                &rows.periods,
                &sastrakit_storage::content_hash(&rows.periods)?,
            )?;
        }
        Ok(set)
    }
}

// ── internal marks ─────────────────────────────────────────────────────────

/// Resource 22 → `replace_internal_marks` (components plus the CIA total per course).
pub(crate) struct InternalMarks;

#[async_trait]
impl PortalResource for InternalMarks {
    type Output = MarksReport;
    type Rows = Vec<InternalMarkRow>;

    fn resource(&self) -> Resource {
        Resource::InternalMarks
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<MarksReport>> {
        internal_marks::fetch(client, session).await
    }

    fn to_rows(&self, page: MarksReport) -> Vec<InternalMarkRow> {
        let mut rows: Vec<InternalMarkRow> = page
            .components
            .into_iter()
            .map(|c| InternalMarkRow {
                course_code: c.code,
                course_title: c.title,
                component: c.component,
                raw_text: c.obtained.raw,
                marks_obtained: c.obtained.value,
                max_marks: c.max.map(|m| m.value),
            })
            .collect();
        rows.extend(page.cia.into_iter().map(|c| InternalMarkRow {
            course_code: c.code,
            course_title: c.title,
            component: CIA_TOTAL_COMPONENT.to_owned(),
            raw_text: c.mark.raw,
            marks_obtained: c.mark.value,
            max_marks: None,
        }));
        dedup_by(
            &mut rows,
            |r| format!("{}::{}", r.course_code, r.component),
            |r, n| r.component = format!("{} ({n})", r.component),
        );
        rows
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Vec<InternalMarkRow>,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        let semester = current_semester(store, student)?;
        store.replace_internal_marks(student, semester, rows, content_hash)
    }
}

// ── grades + semester results ──────────────────────────────────────────────

/// Resource 28, graded courses → `replace_grades`.
pub(crate) struct Grades;

#[async_trait]
impl PortalResource for Grades {
    type Output = GradesReport;
    type Rows = Vec<GradeRow>;

    fn resource(&self) -> Resource {
        Resource::Grades
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<GradesReport>> {
        grades::fetch(client, session).await
    }

    fn to_rows(&self, page: GradesReport) -> Vec<GradeRow> {
        let mut rows: Vec<GradeRow> = page
            .grades
            .into_iter()
            .filter_map(|g| {
                Some(GradeRow {
                    semester_no: small(g.semester.value)?,
                    course_code: g.code,
                    course_title: g.title,
                    exam_session: g.exam_session,
                    grade: g.grade,
                    credits: g.credits.map(|c| c.value),
                    cia_marks: g.cia.value,
                })
            })
            .collect();
        dedup_by(
            &mut rows,
            |r| format!("{}@{}", r.course_code, r.exam_session),
            |r, n| r.exam_session = format!("{} ({n})", r.exam_session),
        );
        rows
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Vec<GradeRow>,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_grades(student, rows, content_hash)
    }
}

/// Resource 28, SGPA table + CGPA row → `replace_semester_results`. The CGPA is stored on the
/// latest semester that has a row. Fetches the page again (no response sharing yet, G54).
pub(crate) struct SemesterResults;

#[async_trait]
impl PortalResource for SemesterResults {
    type Output = GradesReport;
    type Rows = Vec<SemesterResultRow>;

    fn resource(&self) -> Resource {
        Resource::SemesterResults
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<GradesReport>> {
        grades::fetch(client, session).await
    }

    fn to_rows(&self, page: GradesReport) -> Vec<SemesterResultRow> {
        let mut by_sem: BTreeMap<u8, SemesterResultRow> = BTreeMap::new();
        for s in page.sgpa {
            if let Some(n) = small(s.semester) {
                by_sem.insert(
                    n,
                    SemesterResultRow {
                        semester_no: n,
                        sgpa: Some(s.sgpa.value),
                        cgpa: None,
                    },
                );
            }
        }
        if let Some(cgpa) = page.cgpa {
            let latest = by_sem.keys().next_back().copied().or_else(|| {
                page.grades
                    .iter()
                    .filter_map(|g| small(g.semester.value))
                    .max()
            });
            if let Some(n) = latest {
                by_sem
                    .entry(n)
                    .or_insert(SemesterResultRow {
                        semester_no: n,
                        sgpa: None,
                        cgpa: None,
                    })
                    .cgpa = Some(cgpa.value);
            }
        }
        by_sem.into_values().collect()
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Vec<SemesterResultRow>,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_semester_results(student, rows, content_hash)
    }
}

// ── exam schedule ──────────────────────────────────────────────────────────

/// The three exam pages of one sync.
#[derive(Debug, Clone, Default)]
pub(crate) struct ExamPages {
    pub schedule: Vec<ScheduledExam>,
    pub roll: Vec<NominalRollEntry>,
    pub hall_plan: Vec<HallPlanEntry>,
}

/// Fresh data, or empty for `Empty`; `Err` for a failure.
fn data_or_empty<T: Default>(r: FetchResult<T>) -> Result<T, swi_core::Error> {
    match r {
        FetchResult::Fresh(v) => Ok(v),
        FetchResult::Empty => Ok(T::default()),
        FetchResult::Failed { error, .. } => Err(error),
    }
}

/// Resources 23 (schedule) + 29 (nominal roll, subjects without a date yet) + 27 (hall plan:
/// venue/seat, best effort) → `replace_exam_schedule`. The schedule and roll must succeed; a
/// hall-plan failure is logged and ignored (its published layout is not captured yet).
pub(crate) struct ExamSchedule;

#[async_trait]
impl PortalResource for ExamSchedule {
    type Output = ExamPages;
    type Rows = Vec<ExamRow>;

    fn resource(&self) -> Resource {
        Resource::ExamSchedule
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<ExamPages>> {
        let pages = async {
            let schedule = data_or_empty(exam_schedule::fetch(client, session).await?)?;
            let roll = data_or_empty(exam_schedule::fetch_nominal_roll(client, session).await?)?;
            let hall_plan = match exam_schedule::fetch_hall_plan(client, session).await? {
                FetchResult::Fresh(v) => v,
                FetchResult::Empty => Vec::new(),
                FetchResult::Failed { error, .. } => {
                    log::warn!("hall plan ignored: {error}");
                    Vec::new()
                }
            };
            Ok::<_, swi_core::Error>(ExamPages {
                schedule,
                roll,
                hall_plan,
            })
        };
        Ok(match pages.await {
            Ok(p) if p.schedule.is_empty() && p.roll.is_empty() => FetchResult::Empty,
            Ok(p) => FetchResult::Fresh(p),
            // Call-level errors stay the outer `Err`, like a single-page fetch.
            Err(e @ (swi_core::Error::Cancelled | swi_core::Error::Configuration(_))) => {
                return Err(e)
            }
            Err(e) => FetchResult::failed(e),
        })
    }

    fn to_rows(&self, pages: ExamPages) -> Vec<ExamRow> {
        exam_rows(&pages)
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Vec<ExamRow>,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        let semester = current_semester(store, student)?;
        store.replace_exam_schedule(student, semester, rows, content_hash)
    }
}

fn exam_rows(pages: &ExamPages) -> Vec<ExamRow> {
    let hall = |code: &str| {
        pages
            .hall_plan
            .iter()
            .find(|h| h.code.as_deref() == Some(code))
    };
    let mut rows: Vec<ExamRow> = Vec::new();
    for e in &pages.schedule {
        if rows.iter().any(|r| r.course_code == e.code) {
            continue;
        }
        let h = hall(&e.code);
        rows.push(ExamRow {
            course_code: e.code.clone(),
            course_title: e.title.clone(),
            exam_type: END_SEMESTER.to_owned(),
            exam_date: e
                .date
                .as_ref()
                .map(|d| d.value)
                .or_else(|| h.and_then(|h| h.date.as_ref().map(|d| d.value))),
            start_time: e.start,
            end_time: e.end,
            session_label: None,
            venue: h.and_then(|h| h.venue.clone()),
            seat: h.and_then(|h| h.seat.clone()),
            status_note: e.status.clone(),
        });
    }
    // Subjects on the nominal roll without a scheduled date yet (practicals, projects, or a
    // schedule not published) are kept as TBA.
    for r in &pages.roll {
        if rows.iter().any(|x| x.course_code == r.code) {
            continue;
        }
        let h = hall(&r.code);
        rows.push(ExamRow {
            course_code: r.code.clone(),
            course_title: r.title.clone(),
            exam_type: END_SEMESTER.to_owned(),
            exam_date: h.and_then(|h| h.date.as_ref().map(|d| d.value)),
            venue: h.and_then(|h| h.venue.clone()),
            seat: h.and_then(|h| h.seat.clone()),
            ..ExamRow::default()
        });
    }
    rows
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chrono::{NaiveDate, NaiveTime};
    use swi_core::Raw;

    pub(crate) fn store_with_student(semester: Option<u8>) -> (Store, StudentId) {
        let store = Store::open_in_memory().unwrap();
        let id = store
            .upsert_student(&StudentRecord {
                reg_number: "000000001".into(),
                current_semester: semester,
                ..StudentRecord::default()
            })
            .unwrap();
        (store, id)
    }

    #[test]
    fn profile_sets_current_semester() {
        let (store, id) = store_with_student(None);
        let rows = Profile.to_rows(HomeInfo {
            reg_no: "000000001".into(),
            name: Some("Test Student".into()),
            programme: Some("B.Tech.Example".into()),
            institution: Some("CAMPUS".into()),
            semester: Some(Raw::new("V Semester", 5)),
        });
        Profile.write(&store, id, &rows, "h").unwrap();
        let s = store.student("000000001").unwrap().unwrap();
        assert_eq!(s.current_semester, Some(5));
        assert_eq!(s.name.as_deref(), Some("Test Student"));
    }

    pub(crate) fn course(code: &str, sem: u32) -> Course {
        Course {
            code: code.into(),
            base_code: code.into(),
            title: Some(format!("{code} title")),
            semester: Some(Raw::new(sem.to_string(), sem)),
            credits: Some(Raw::new("3", 3)),
            syllabus_path: None,
            syllabus_name: None,
        }
    }

    #[test]
    fn courses_are_written_per_semester() {
        let (store, id) = store_with_student(Some(2));
        let rows = Courses.to_rows(CoursePages {
            history: vec![
                course("ABC101", 1),
                course("ABC102", 1),
                course("XYZ201", 2),
            ],
            current: Vec::new(),
        });
        let set = Courses.write(&store, id, &rows, "h").unwrap();
        assert_eq!(set.inserted.len(), 3);
        // Current-semester courses are where the attendance/timetable writes look.
        let again = Courses.write(&store, id, &rows, "h").unwrap();
        assert!(again.is_empty());
    }

    #[test]
    fn marks_include_cia_total_and_keep_raw_text() {
        let page = MarksReport {
            cia: vec![internal_marks::CiaTotal {
                code: "ABC101".into(),
                base_code: "ABC101".into(),
                title: None,
                mark: Raw::new("35", Some(35.0)),
            }],
            components: vec![internal_marks::Component {
                code: "ABC101".into(),
                base_code: "ABC101".into(),
                title: None,
                component: "1st MID-TERM TEST".into(),
                obtained: Raw::new("Absent", None),
                max: Some(Raw::new("20.00", 20.0)),
            }],
        };
        let rows = InternalMarks.to_rows(page);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].raw_text, "Absent");
        assert_eq!(rows[0].marks_obtained, None);
        assert_eq!(rows[1].component, CIA_TOTAL_COMPONENT);
        let (store, id) = store_with_student(Some(5));
        InternalMarks.write(&store, id, &rows, "h").unwrap();
        assert_eq!(store.internal_marks(id).unwrap().len(), 2);
    }

    #[test]
    fn duplicate_keys_are_renamed() {
        let mut rows = vec![
            InternalMarkRow {
                course_code: "A".into(),
                component: "X".into(),
                ..InternalMarkRow::default()
            };
            3
        ];
        dedup_by(
            &mut rows,
            |r| format!("{}::{}", r.course_code, r.component),
            |r, n| r.component = format!("{} ({n})", r.component),
        );
        let names: Vec<_> = rows.iter().map(|r| r.component.as_str()).collect();
        assert_eq!(names, ["X", "X (2)", "X (3)"]);
    }

    #[test]
    fn cgpa_goes_on_the_latest_semester() {
        let page = GradesReport {
            grades: vec![],
            sgpa: vec![
                grades::Sgpa {
                    semester: 1,
                    sgpa: Raw::new("8.0", 8.0),
                },
                grades::Sgpa {
                    semester: 2,
                    sgpa: Raw::new("7.0", 7.0),
                },
            ],
            cgpa: Some(Raw::new("7.5", 7.5)),
        };
        let rows = SemesterResults.to_rows(page);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].cgpa, None);
        assert_eq!(rows[1].cgpa, Some(7.5));
    }

    #[test]
    fn exam_rows_merge_schedule_roll_and_hall_plan() {
        let date = NaiveDate::from_ymd_opt(2030, 11, 13).unwrap();
        let pages = ExamPages {
            schedule: vec![ScheduledExam {
                date: Some(Raw::new("13-11-2030", date)),
                time_raw: Some("09:30 AM - 12:30 PM".into()),
                start: NaiveTime::from_hms_opt(9, 30, 0),
                end: NaiveTime::from_hms_opt(12, 30, 0),
                code: "ABC101".into(),
                base_code: "ABC101".into(),
                title: None,
                status: Some("Present".into()),
            }],
            roll: vec![
                NominalRollEntry {
                    exam_session_raw: "Nov / 2030".into(),
                    exam_session: "NOV 2030".into(),
                    code: "ABC101".into(),
                    base_code: "ABC101".into(),
                    title: None,
                },
                NominalRollEntry {
                    exam_session_raw: "Nov / 2030".into(),
                    exam_session: "NOV 2030".into(),
                    code: "LAB201".into(),
                    base_code: "LAB201".into(),
                    title: None,
                },
            ],
            hall_plan: vec![HallPlanEntry {
                code: Some("ABC101".into()),
                date: None,
                venue: Some("HALL 1".into()),
                seat: Some("42".into()),
                fields: BTreeMap::new(),
            }],
        };
        let rows = exam_rows(&pages);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].exam_date, Some(date));
        assert_eq!(rows[0].venue.as_deref(), Some("HALL 1"));
        assert_eq!(rows[0].seat.as_deref(), Some("42"));
        assert_eq!(rows[1].course_code, "LAB201");
        assert_eq!(rows[1].exam_date, None, "roll-only subject is TBA");
        let (store, id) = store_with_student(Some(5));
        ExamSchedule.write(&store, id, &rows, "h").unwrap();
    }
}
