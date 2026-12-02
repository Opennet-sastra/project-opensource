//! Write inputs: one plain struct per scraped row.
//!
//! These are owned by the storage crate and deliberately simple. The facade
//! maps scraper output into them. Course-keyed rows carry the exact portal
//! `course_code`; the store resolves it to `courses` / `enrollments` rows,
//! creating them on demand (see [`base_code`](crate::base_code)).
//!
//! Descriptive catalogue fields (`course_title`, `credits`, `category`,
//! `faculty_name`, `section`) update the catalogue when present but are not
//! part of a row's change detection, except in [`CourseRow`] where they are the
//! content.

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};

/// Student profile, written with [`Store::upsert_student`](crate::Store::upsert_student).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StudentRecord {
    pub reg_number: String,
    /// `None` keeps the stored name (e.g. right after login, before the
    /// profile page has been synced).
    pub name: Option<String>,
    pub program: Option<String>,
    pub school: Option<String>,
    pub department: Option<String>,
    pub current_semester: Option<u8>,
    pub residence: Option<Residence>,
}

/// Hosteler or day scholar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Residence {
    Hosteler,
    DayScholar,
}

impl Residence {
    pub const fn as_str(self) -> &'static str {
        match self {
            Residence::Hosteler => "hosteler",
            Residence::DayScholar => "day_scholar",
        }
    }

    pub(crate) fn from_name(s: &str) -> Option<Residence> {
        match s {
            "hosteler" => Some(Residence::Hosteler),
            "day_scholar" => Some(Residence::DayScholar),
            _ => None,
        }
    }
}

/// A registered course for a semester (course registration / course history).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CourseRow {
    pub course_code: String,
    pub course_title: Option<String>,
    pub credits: Option<u32>,
    /// `core` / `elective` / `non_credit` ... (portal vocabulary).
    pub category: Option<String>,
    pub section: Option<String>,
    pub faculty_name: Option<String>,
    /// Portal staff code of the faculty (`C1234`), when shown (migration 0006).
    #[serde(default)]
    pub faculty_code: Option<String>,
    /// Google Classroom code (migration 0006).
    #[serde(default)]
    pub gcr_code: Option<String>,
}

/// Course-wise attendance totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AttendanceSummaryRow {
    pub course_code: String,
    pub course_title: Option<String>,
    pub total_hours: u32,
    pub present_hours: u32,
    pub absent_hours: u32,
    /// The portal's own (rounded) percentage. Recompute from the hours for display.
    pub portal_percentage: Option<f64>,
}

/// One cell of the hour-wise attendance grid (or one absent hour).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttendanceLogRow {
    pub log_date: NaiveDate,
    pub period_no: u8,
    pub course_code: Option<String>,
    /// Raw portal symbol: `P`, `A`, `OD`, ...
    pub status: String,
}

/// Monthly cumulative attendance. `month` is `YYYY-MM`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AttendanceMonthlyRow {
    pub month: String,
    pub present_hours: u32,
    pub absent_hours: u32,
    pub od_present_hours: Option<u32>,
    pub od_absent_hours: Option<u32>,
    pub medical_hours: Option<u32>,
}

/// One internal-mark component of a course.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct InternalMarkRow {
    pub course_code: String,
    pub course_title: Option<String>,
    /// Raw portal label, e.g. `Mid-term 2`. Part of the stable id.
    pub component: String,
    /// The mark cell as shown (`AB`, empty, `-`, `17.5`). Absent/blank is never 0.
    pub raw_text: String,
    pub marks_obtained: Option<f64>,
    pub max_marks: Option<f64>,
}

/// One grade attempt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct GradeRow {
    pub course_code: String,
    pub course_title: Option<String>,
    /// The course's original semester (re-attempts keep it).
    pub semester_no: u8,
    /// Portal month/year, e.g. `NOV 2024`; empty when not shown.
    pub exam_session: String,
    /// Raw grade text (`S`, `A+`, `Ab`, `W`, ...).
    pub grade: String,
    pub credits: Option<u32>,
    pub cia_marks: Option<f64>,
}

/// Published SGPA / CGPA for a semester.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SemesterResultRow {
    pub semester_no: u8,
    pub sgpa: Option<f64>,
    pub cgpa: Option<f64>,
}

/// One timetable cell. `day_of_week`: 1 = Monday .. 7 = Sunday.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TimetableSlotRow {
    pub course_code: String,
    pub course_title: Option<String>,
    pub day_of_week: u8,
    pub period_no: u8,
    pub venue: Option<String>,
    pub faculty_name: Option<String>,
}

/// One scheduled exam. Natural key: (`course_code`, `exam_type`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ExamRow {
    pub course_code: String,
    pub course_title: Option<String>,
    /// `CIA I`, `End semester`, `Lab`, ... (empty when unknown).
    pub exam_type: String,
    /// `None` = TBA.
    pub exam_date: Option<NaiveDate>,
    pub start_time: Option<NaiveTime>,
    pub end_time: Option<NaiveTime>,
    /// `FN` / `AN`.
    pub session_label: Option<String>,
    pub venue: Option<String>,
    pub seat: Option<String>,
    /// The portal's 5th column, meaning unclear.
    pub status_note: Option<String>,
}

/// Hostel allocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HostelRow {
    pub hostel_name: Option<String>,
    pub room_no: Option<String>,
    pub mess_name: Option<String>,
    pub allocated_on: Option<NaiveDate>,
}

/// One hostel check-in/out log entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostelLogRow {
    pub log_date: NaiveDate,
    pub log_time: Option<NaiveTime>,
    /// Raw status (`In`, `Out`, `Present`, `Permission`, ...).
    pub direction: String,
}

/// One fee demand. `demand_key` is the stable `FeeId` built by the facade and
/// never contains the amount or due date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FeeDueRow {
    pub demand_key: String,
    pub source: Option<String>,
    pub category: Option<String>,
    /// Title as shown.
    pub fee_type: String,
    pub academic_year: Option<String>,
    pub amount_paise: i64,
    pub paid_paise: Option<i64>,
    pub due_date: Option<NaiveDate>,
    /// pending / processing / waived (portal vocabulary).
    pub status: Option<String>,
    /// Semester the demand belongs to (migration 0005).
    pub semester: Option<i64>,
}

/// One payment receipt. `receipt_no` is the stable id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ReceiptRow {
    pub receipt_no: String,
    pub paid_on: Option<NaiveDate>,
    pub fee_type: Option<String>,
    pub mode: Option<String>,
    pub amount_paise: i64,
    /// Institution collected for, normalised (`sastra`, `hostel`, ...) (migration 0005).
    pub source: Option<String>,
    /// tuition / hostel / mess / exam / other (migration 0005).
    pub category: Option<String>,
    /// Semester (migration 0005).
    pub semester: Option<i64>,
}

/// A public-site announcement. `url` is the stable id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AnnouncementRow {
    pub url: String,
    pub kind: String,
    pub title: String,
    pub published_on: Option<NaiveDate>,
}

/// An academic-calendar entry. Natural key: (`event`, `start_date`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CalendarEventRow {
    pub event: String,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub pdf_url: Option<String>,
}

/// One meal of one mess on one date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessMenuRow {
    pub mess_name: String,
    pub menu_date: NaiveDate,
    /// breakfast / lunch / snacks / dinner (unchecked).
    pub meal: String,
    pub items: Vec<String>,
}

/// One bell-schedule period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodTimeRow {
    pub period_no: u8,
    pub start_time: NaiveTime,
    pub end_time: NaiveTime,
}

/// One course of a program's published curriculum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CurriculumRow {
    pub school: String,
    pub program: String,
    pub batch: Option<String>,
    pub semester_no: u8,
    pub course_code: String,
    pub course_title: Option<String>,
    pub credits: Option<u32>,
    pub pdf_url: Option<String>,
}

/// A downloaded document (syllabus PDF), written by the downloader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FileRecord {
    pub course_code: Option<String>,
    pub attachment_id: Option<String>,
    pub source_url: String,
    pub local_path: String,
    /// Lowercase hex SHA-256 of the content.
    pub sha256: String,
    pub size: u64,
    pub etag: Option<String>,
    pub fetched_at: i64,
}

// ── academics extras (migration 0006) ──────────────────────────────────────

/// One end-semester assessment row (resource 57). A course may have one conventional and one
/// non-conventional row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EndSemAssessmentRow {
    pub course_code: String,
    pub course_title: Option<String>,
    /// `Sl.No.` as shown.
    pub serial: Option<u32>,
    /// `Conventional` / `Non-Conventional` (portal vocabulary). `None` for labs.
    pub assessment_type: Option<String>,
    pub question_type: Option<String>,
    pub description: Option<String>,
}

/// One course not yet cleared (resource 61).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ArrearRow {
    pub course_code: String,
    pub course_title: Option<String>,
    pub semester_no: Option<u8>,
    /// Raw portal grade (`F`, `Ab`, ...).
    pub grade: Option<String>,
}

/// The student's faculty mentor (resource 41 parent / 43 student). Work details only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MentorRow {
    /// Portal staff code (`C1234`); the student portal shows it, the parent portal does not.
    pub staff_code: Option<String>,
    pub name: String,
    pub designation: Option<String>,
    pub school: Option<String>,
    pub email: Option<String>,
    pub phone: Option<String>,
}
