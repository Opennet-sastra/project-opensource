//! Typed reads returning view structs.
//!
//! Semester-scoped resources (courses, attendance summary, internal marks,
//! timetable, exam schedule) return the **latest semester that has rows** for
//! that resource, so a profile semester bump before the next sync never
//! blanks a screen.

use chrono::NaiveDate;
use rusqlite::{params, OptionalExtension};

use crate::error::Result;
use crate::records::FileRecord;
use crate::store::Store;
use crate::util::{col_date, col_opt_date, col_opt_time, col_time, date_sql, query_vec, u64_sql};
use crate::views::{
    AnnouncementView, AttendanceLogView, AttendanceMonthlyView, AttendanceView, CalendarEventView,
    CourseView, CurriculumCourseView, ExamView, FeeDueView, FeesView, FileView, GradeScaleEntry,
    GradeView, HostelLogView, HostelView, InternalMarkView, MealView, PeriodTimeView, ProgramView,
    ReceiptView, SemesterResultView, StudentId, TimetableView,
};

/// `ifnull(e.semester_no, 0) = <latest semester with rows in TABLE>`.
fn latest(table: &str, fk: &str) -> String {
    format!(
        "ifnull(e.semester_no, 0) = (SELECT max(ifnull(e2.semester_no, 0)) FROM {table} t2
            JOIN enrollments e2 ON e2.id = t2.{fk} WHERE e2.student_id = ?1)"
    )
}

impl Store {
    /// Registered courses of `semester` (`None` = latest registered semester).
    pub fn courses(&self, student: StudentId, semester: Option<u8>) -> Result<Vec<CourseView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT c.code, c.base_code, c.title, c.credits, c.category, e.section, f.name, e.semester_no,
                    e.gcr_code
             FROM enrollments e JOIN courses c ON c.id = e.course_id
             LEFT JOIN faculty f ON f.id = e.faculty_id
             WHERE e.student_id = ?1 AND e.registered = 1
               AND ifnull(e.semester_no, 0) = coalesce(?2, (SELECT max(ifnull(semester_no, 0))
                     FROM enrollments WHERE student_id = ?1 AND registered = 1))
             ORDER BY c.code",
            params![student.0, semester],
            |r| {
                Ok(CourseView {
                    course_code: r.get(0)?,
                    base_code: r.get(1)?,
                    course_title: r.get(2)?,
                    credits: r.get(3)?,
                    category: r.get(4)?,
                    section: r.get(5)?,
                    faculty_name: r.get(6)?,
                    semester_no: r.get(7)?,
                    gcr_code: r.get(8)?,
                })
            },
        )
    }

    pub fn attendance_summary(&self, student: StudentId) -> Result<Vec<AttendanceView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            &format!(
                "SELECT c.code, c.base_code, c.title, e.semester_no, a.total_hours, a.present_hours,
                        a.absent_hours, a.portal_percentage
                 FROM attendance_summary a JOIN enrollments e ON e.id = a.enrollment_id
                 JOIN courses c ON c.id = e.course_id
                 WHERE e.student_id = ?1 AND {} ORDER BY c.code",
                latest("attendance_summary", "enrollment_id")
            ),
            [student.0],
            |r| {
                Ok(AttendanceView {
                    course_code: r.get(0)?,
                    base_code: r.get(1)?,
                    course_title: r.get(2)?,
                    semester_no: r.get(3)?,
                    total_hours: r.get(4)?,
                    present_hours: r.get(5)?,
                    absent_hours: r.get(6)?,
                    portal_percentage: r.get(7)?,
                })
            },
        )
    }

    /// Hour-wise attendance cells, newest date first.
    pub fn attendance_logs(&self, student: StudentId) -> Result<Vec<AttendanceLogView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT l.log_date, l.period_no, l.course_code, c.title, l.status
             FROM attendance_logs l LEFT JOIN enrollments e ON e.id = l.enrollment_id
             LEFT JOIN courses c ON c.id = e.course_id
             WHERE l.student_id = ?1 ORDER BY l.log_date DESC, l.period_no",
            [student.0],
            |r| {
                Ok(AttendanceLogView {
                    log_date: col_date(r, 0)?,
                    period_no: r.get(1)?,
                    course_code: r.get(2)?,
                    course_title: r.get(3)?,
                    status: r.get(4)?,
                })
            },
        )
    }

    pub fn attendance_monthly(&self, student: StudentId) -> Result<Vec<AttendanceMonthlyView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT month, present_hours, absent_hours, od_present_hours, od_absent_hours, medical_hours
             FROM attendance_monthly WHERE student_id = ?1 ORDER BY month",
            [student.0],
            |r| {
                Ok(AttendanceMonthlyView {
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

    pub fn internal_marks(&self, student: StudentId) -> Result<Vec<InternalMarkView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            &format!(
                "SELECT c.code, c.base_code, c.title, m.component, m.raw_text, m.marks_obtained, m.max_marks
                 FROM internal_marks m JOIN enrollments e ON e.id = m.enrollment_id
                 JOIN courses c ON c.id = e.course_id
                 WHERE e.student_id = ?1 AND {} ORDER BY c.code, m.id",
                latest("internal_marks", "enrollment_id")
            ),
            [student.0],
            |r| {
                let code: String = r.get(0)?;
                let component: String = r.get(3)?;
                Ok(InternalMarkView {
                    item_key: format!("{code}::{component}"),
                    course_code: code,
                    base_code: r.get(1)?,
                    course_title: r.get(2)?,
                    component,
                    raw_text: r.get(4)?,
                    marks_obtained: r.get(5)?,
                    max_marks: r.get(6)?,
                })
            },
        )
    }

    /// Every grade attempt with grade points joined from `grade_scale`.
    pub fn grades(&self, student: StudentId) -> Result<Vec<GradeView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT e.semester_no, c.code, c.base_code, c.title, c.credits, c.category,
                    g.exam_session, g.grade, g.cia_marks, s.points, ifnull(s.counts_in_gpa, 0)
             FROM grades g JOIN enrollments e ON e.id = g.enrollment_id
             JOIN courses c ON c.id = e.course_id
             LEFT JOIN grade_scale s ON s.grade = upper(trim(g.grade))
                                     OR (upper(trim(g.grade)) = 'AB' AND s.grade = 'Ab')
             WHERE e.student_id = ?1 ORDER BY e.semester_no, c.code, g.id",
            [student.0],
            |r| {
                Ok(GradeView {
                    semester_no: r.get(0)?,
                    course_code: r.get(1)?,
                    base_code: r.get(2)?,
                    course_title: r.get(3)?,
                    credits: r.get(4)?,
                    category: r.get(5)?,
                    exam_session: r.get(6)?,
                    grade: r.get(7)?,
                    cia_marks: r.get(8)?,
                    points: r.get(9)?,
                    counts_in_gpa: r.get::<_, i64>(10)? == 1,
                })
            },
        )
    }

    pub fn semester_results(&self, student: StudentId) -> Result<Vec<SemesterResultView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT semester_no, sgpa, cgpa FROM semester_results WHERE student_id = ?1 ORDER BY semester_no",
            [student.0],
            |r| {
                Ok(SemesterResultView {
                    semester_no: r.get(0)?,
                    sgpa: r.get(1)?,
                    cgpa: r.get(2)?,
                })
            },
        )
    }

    /// The official grade scale (seeded by the migration).
    pub fn grade_scale(&self) -> Result<Vec<GradeScaleEntry>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT grade, points, counts_in_gpa, is_pass, min_aggregate, max_aggregate, description
             FROM grade_scale ORDER BY points DESC, grade",
            [],
            |r| {
                Ok(GradeScaleEntry {
                    grade: r.get(0)?,
                    points: r.get(1)?,
                    counts_in_gpa: r.get::<_, i64>(2)? == 1,
                    is_pass: r.get::<_, i64>(3)? == 1,
                    min_aggregate: r.get(4)?,
                    max_aggregate: r.get(5)?,
                    description: r.get(6)?,
                })
            },
        )
    }

    /// Weekly timetable with faculty and (if published) bell times.
    pub fn timetable(&self, student: StudentId) -> Result<Vec<TimetableView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            &format!(
                "SELECT t.day_of_week, t.period_no, c.code, c.base_code, c.title, t.venue, f.name,
                        p.start_time, p.end_time
                 FROM timetable_slots t JOIN enrollments e ON e.id = t.enrollment_id
                 JOIN courses c ON c.id = e.course_id
                 LEFT JOIN faculty f ON f.id = e.faculty_id
                 LEFT JOIN period_times p ON p.period_no = t.period_no
                 WHERE e.student_id = ?1 AND {} ORDER BY t.day_of_week, t.period_no, c.code",
                latest("timetable_slots", "enrollment_id")
            ),
            [student.0],
            |r| {
                Ok(TimetableView {
                    day_of_week: r.get(0)?,
                    period_no: r.get(1)?,
                    course_code: r.get(2)?,
                    base_code: r.get(3)?,
                    course_title: r.get(4)?,
                    venue: r.get(5)?,
                    faculty_name: r.get(6)?,
                    start_time: col_opt_time(r, 7)?,
                    end_time: col_opt_time(r, 8)?,
                })
            },
        )
    }

    /// Exams by date (TBA last), then start time, then course code.
    pub fn exam_schedule(&self, student: StudentId) -> Result<Vec<ExamView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            &format!(
                "SELECT c.code, c.base_code, c.title, x.exam_type, x.exam_date, x.start_time, x.end_time,
                        x.session_label, x.venue, x.seat, x.status_note
                 FROM exam_schedules x JOIN enrollments e ON e.id = x.enrollment_id
                 JOIN courses c ON c.id = e.course_id
                 WHERE e.student_id = ?1 AND {}
                 ORDER BY x.exam_date IS NULL, x.exam_date, x.start_time, c.code",
                latest("exam_schedules", "enrollment_id")
            ),
            [student.0],
            |r| {
                Ok(ExamView {
                    course_code: r.get(0)?,
                    base_code: r.get(1)?,
                    course_title: r.get(2)?,
                    exam_type: r.get(3)?,
                    exam_date: col_opt_date(r, 4)?,
                    start_time: col_opt_time(r, 5)?,
                    end_time: col_opt_time(r, 6)?,
                    session_label: r.get(7)?,
                    venue: r.get(8)?,
                    seat: r.get(9)?,
                    status_note: r.get(10)?,
                })
            },
        )
    }

    pub fn hostel(&self, student: StudentId) -> Result<Option<HostelView>> {
        let conn = self.conn();
        Ok(conn
            .query_row(
                "SELECT hostel_name, room_no, mess_name, allocated_on FROM hostel_allocations WHERE student_id = ?1",
                [student.0],
                |r| {
                    Ok(HostelView {
                        hostel_name: r.get(0)?,
                        room_no: r.get(1)?,
                        mess_name: r.get(2)?,
                        allocated_on: col_opt_date(r, 3)?,
                    })
                },
            )
            .optional()?)
    }

    /// Hostel log, newest first.
    pub fn hostel_logs(&self, student: StudentId) -> Result<Vec<HostelLogView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT log_date, log_time, direction FROM hostel_logs WHERE student_id = ?1
             ORDER BY log_date DESC, log_time DESC",
            [student.0],
            |r| {
                Ok(HostelLogView {
                    log_date: col_date(r, 0)?,
                    log_time: col_opt_time(r, 1)?,
                    direction: r.get(2)?,
                })
            },
        )
    }

    /// Fee demands (by due date, undated last) and receipts (newest first).
    pub fn fees(&self, student: StudentId) -> Result<FeesView> {
        let conn = self.conn();
        let dues = query_vec(
            &conn,
            "SELECT demand_key, source, category, fee_type, academic_year, amount_paise, paid_paise, due_date, status,
                    semester
             FROM fee_dues WHERE student_id = ?1 ORDER BY due_date IS NULL, due_date, id",
            [student.0],
            |r| {
                Ok(FeeDueView {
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
        )?;
        let receipts = query_vec(
            &conn,
            "SELECT receipt_no, paid_on, fee_type, mode, amount_paise, source, category, semester
             FROM payment_receipts WHERE student_id = ?1 ORDER BY paid_on DESC, id DESC",
            [student.0],
            |r| {
                Ok(ReceiptView {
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
        )?;
        Ok(FeesView { dues, receipts })
    }

    /// Meals of one mess on one date, in stored order.
    pub fn mess_menu(&self, mess_name: &str, date: NaiveDate) -> Result<Vec<MealView>> {
        let conn = self.conn();
        let raw = query_vec(
            &conn,
            "SELECT meal, items FROM mess_menu WHERE mess_name = ?1 AND menu_date = ?2 ORDER BY id",
            params![mess_name, date_sql(date)],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?;
        raw.into_iter()
            .map(|(meal, items)| {
                Ok(MealView {
                    meal,
                    items: serde_json::from_str(&items)?,
                })
            })
            .collect()
    }

    /// Announcements, newest first.
    pub fn announcements(&self) -> Result<Vec<AnnouncementView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT kind, title, url, published_on FROM announcements
             ORDER BY published_on IS NULL, published_on DESC, id",
            [],
            |r| {
                Ok(AnnouncementView {
                    kind: r.get(0)?,
                    title: r.get(1)?,
                    url: r.get(2)?,
                    published_on: col_opt_date(r, 3)?,
                })
            },
        )
    }

    /// Academic-calendar entries by start date (undated last).
    pub fn calendar(&self) -> Result<Vec<CalendarEventView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT event, start_date, end_date, pdf_url FROM calendar_events
             ORDER BY start_date IS NULL, start_date, id",
            [],
            |r| {
                Ok(CalendarEventView {
                    event: r.get(0)?,
                    start_date: col_opt_date(r, 1)?,
                    end_date: col_opt_date(r, 2)?,
                    pdf_url: r.get(3)?,
                })
            },
        )
    }

    /// Published bell schedule (empty = use the app's constant).
    pub fn period_times(&self) -> Result<Vec<PeriodTimeView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT period_no, start_time, end_time FROM period_times ORDER BY period_no",
            [],
            |r| {
                Ok(PeriodTimeView {
                    period_no: r.get(0)?,
                    start_time: col_time(r, 1)?,
                    end_time: col_time(r, 2)?,
                })
            },
        )
    }

    pub fn programs(&self) -> Result<Vec<ProgramView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT id, school, program, batch FROM programs ORDER BY school, program, batch",
            [],
            |r| {
                Ok(ProgramView {
                    id: r.get(0)?,
                    school: r.get(1)?,
                    program: r.get(2)?,
                    batch: r.get(3)?,
                })
            },
        )
    }

    pub fn curriculum(&self, program_id: i64) -> Result<Vec<CurriculumCourseView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT semester_no, course_code, course_title, credits, pdf_url FROM curriculum_courses
             WHERE program_id = ?1 ORDER BY semester_no, course_code",
            [program_id],
            |r| {
                Ok(CurriculumCourseView {
                    semester_no: r.get(0)?,
                    course_code: r.get(1)?,
                    course_title: r.get(2)?,
                    credits: r.get(3)?,
                    pdf_url: r.get(4)?,
                })
            },
        )
    }

    // ------------------------------------------------------------------ files

    /// Insert or update a downloaded file by `source_url`. Returns its id.
    pub fn upsert_file(&self, f: &FileRecord) -> Result<i64> {
        let size = u64_sql(f.size)?;
        Ok(self.conn().query_row(
            "INSERT INTO files (course_code, attachment_id, source_url, local_path, sha256, size, etag, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (source_url) DO UPDATE SET
                 course_code = excluded.course_code, attachment_id = excluded.attachment_id,
                 local_path = excluded.local_path, sha256 = excluded.sha256, size = excluded.size,
                 etag = excluded.etag, fetched_at = excluded.fetched_at
             RETURNING id",
            params![
                f.course_code,
                f.attachment_id,
                f.source_url,
                f.local_path,
                f.sha256,
                size,
                f.etag,
                f.fetched_at
            ],
            |r| r.get(0),
        )?)
    }

    /// Stored files, optionally for one course code.
    pub fn files(&self, course_code: Option<&str>) -> Result<Vec<FileView>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT id, course_code, attachment_id, source_url, local_path, sha256, size, etag, fetched_at
             FROM files WHERE ?1 IS NULL OR course_code = ?1 ORDER BY id",
            [course_code],
            |r| {
                Ok(FileView {
                    id: r.get(0)?,
                    course_code: r.get(1)?,
                    attachment_id: r.get(2)?,
                    source_url: r.get(3)?,
                    local_path: r.get(4)?,
                    sha256: r.get(5)?,
                    size: u64::try_from(r.get::<_, i64>(6)?).unwrap_or(0),
                    etag: r.get(7)?,
                    fetched_at: r.get(8)?,
                })
            },
        )
    }

    /// Forget a file record (the caller deletes the file on disk).
    pub fn delete_file(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM files WHERE id = ?1", [id])?
            > 0)
    }
}
