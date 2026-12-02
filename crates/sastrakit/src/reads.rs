//! Offline-first reads: thin delegates to the store, bound to the signed-in student.
//!
//! They never touch the network, so they are safe to call at launch and on every render. They
//! return what the last successful sync stored; pair them with [`Sastrakit::sync_status`] for
//! "last updated" labels. Rarer APIs (user data, settings, files) are on
//! [`Sastrakit::store`] with [`Sastrakit::student_id`].

use crate::{Error, Result, Sastrakit};
use chrono::NaiveDate;
use sastrakit_storage::{
    AnnouncementView, ArrearRow, AttendanceLogView, AttendanceMonthlyView, AttendanceView,
    CalendarEventView, ChangeEvent, CourseView, CurriculumCourseView, EndSemAssessmentRow,
    ExamView, FeesView, GradeScaleEntry, GradeView, HostelLogView, HostelView, InternalMarkView,
    MealView, MentorRow, PeriodTimeView, ProgramView, Resource, SemesterResultView, Student,
    StudentId, SyncStatus, TimetableView,
};

/// Student-bound delegates: `fn name(&self) -> Result<T>` calling `Store::name(student)`.
macro_rules! student_reads {
    ($($(#[$doc:meta])* $name:ident -> $ty:ty;)*) => {
        impl Sastrakit {
            $(
                $(#[$doc])*
                pub fn $name(&self) -> Result<$ty> {
                    Ok(self.inner.store.$name(self.require_student()?)?)
                }
            )*
        }
    };
}

/// Public (student-independent) delegates.
macro_rules! public_reads {
    ($($(#[$doc:meta])* $name:ident -> $ty:ty;)*) => {
        impl Sastrakit {
            $(
                $(#[$doc])*
                pub fn $name(&self) -> Result<$ty> {
                    Ok(self.inner.store.$name()?)
                }
            )*
        }
    };
}

student_reads! {
    // ── academics extras ──
    /// End-semester assessment pattern of the current courses.
    end_sem_assessments -> Vec<EndSemAssessmentRow>;
    /// Courses not yet cleared (empty when none).
    arrears -> Vec<ArrearRow>;
    /// The student's faculty mentor, if synced.
    mentor -> Option<MentorRow>;
    // ── end academics extras ──
    /// Course-wise attendance of the latest semester.
    attendance_summary -> Vec<AttendanceView>;
    /// Hour-wise attendance cells (date × period).
    attendance_logs -> Vec<AttendanceLogView>;
    /// Monthly cumulative attendance.
    attendance_monthly -> Vec<AttendanceMonthlyView>;
    /// Internal (CIA) marks of the latest semester.
    internal_marks -> Vec<InternalMarkView>;
    /// Grades of every semester and attempt.
    grades -> Vec<GradeView>;
    /// SGPA / CGPA per semester.
    semester_results -> Vec<SemesterResultView>;
    /// Weekly timetable of the latest semester.
    timetable -> Vec<TimetableView>;
    /// Exam schedule of the latest semester.
    exam_schedule -> Vec<ExamView>;
    /// Hostel allocation (`None`: day scholar or not synced).
    hostel -> Option<HostelView>;
    /// Hostel check-in / check-out log.
    hostel_logs -> Vec<HostelLogView>;
    /// Fee dues and receipts.
    fees -> FeesView;
    /// Per-resource "last updated" and freshness (student and public resources).
    sync_status -> Vec<SyncStatus>;
    /// Unseen change events (toasts / "New" badges), oldest first.
    unseen_changes -> Vec<ChangeEvent>;
}

public_reads! {
    /// Public-site announcements.
    announcements -> Vec<AnnouncementView>;
    /// Academic calendar events from the public site.
    calendar -> Vec<CalendarEventView>;
    /// Bell schedule.
    period_times -> Vec<PeriodTimeView>;
    /// The static grade scale (grade → points).
    grade_scale -> Vec<GradeScaleEntry>;
    /// Programs with a stored curriculum.
    programs -> Vec<ProgramView>;
}

impl Sastrakit {
    fn require_student(&self) -> Result<StudentId> {
        self.student_id().ok_or(Error::NotLoggedIn)
    }

    /// The signed-in student's profile, if signed in.
    pub fn profile(&self) -> Result<Option<Student>> {
        match self.account() {
            Some(a) => Ok(self.inner.store.student(&a.reg_no)?),
            None => Ok(None),
        }
    }

    /// Registered courses of `semester` (`None`: the latest stored).
    pub fn courses(&self, semester: Option<u8>) -> Result<Vec<CourseView>> {
        Ok(self
            .inner
            .store
            .courses(self.require_student()?, semester)?)
    }

    /// Meals of `mess_name` on `date`.
    pub fn mess_menu(&self, mess_name: &str, date: NaiveDate) -> Result<Vec<MealView>> {
        Ok(self.inner.store.mess_menu(mess_name, date)?)
    }

    /// Curriculum of one program (see [`programs`](Self::programs)).
    pub fn curriculum(&self, program_id: i64) -> Result<Vec<CurriculumCourseView>> {
        Ok(self.inner.store.curriculum(program_id)?)
    }

    /// Acknowledge change events (e.g. after showing their toast). Returns how many changed.
    pub fn mark_changes_seen(&self, ids: &[i64]) -> Result<usize> {
        Ok(self.inner.store.mark_changes_seen(ids)?)
    }

    /// Acknowledge every unseen event of one resource (e.g. when its screen opens).
    pub fn mark_resource_seen(&self, resource: Resource) -> Result<usize> {
        Ok(self
            .inner
            .store
            .mark_resource_seen(self.require_student()?, resource)?)
    }
}
