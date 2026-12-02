//! Read results: what the UI renders. Catalogue joins (course title, credits,
//! faculty name, bell times, grade points) are already applied.

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};

use crate::records::Residence;

/// Row id of a student.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StudentId(pub i64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Student {
    pub id: StudentId,
    pub reg_number: String,
    /// `None` until the profile has been synced.
    pub name: Option<String>,
    pub program: Option<String>,
    pub school: Option<String>,
    pub department: Option<String>,
    pub current_semester: Option<u8>,
    pub residence: Option<Residence>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseView {
    pub course_code: String,
    pub base_code: String,
    pub course_title: Option<String>,
    pub credits: Option<u32>,
    pub category: Option<String>,
    pub section: Option<String>,
    pub faculty_name: Option<String>,
    pub semester_no: Option<u8>,
    /// Google Classroom code, when the portal shows one (migration 0006).
    pub gcr_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttendanceView {
    pub course_code: String,
    pub base_code: String,
    pub course_title: Option<String>,
    pub semester_no: Option<u8>,
    pub total_hours: u32,
    pub present_hours: u32,
    pub absent_hours: u32,
    pub portal_percentage: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttendanceLogView {
    pub log_date: NaiveDate,
    pub period_no: u8,
    pub course_code: Option<String>,
    pub course_title: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttendanceMonthlyView {
    pub month: String,
    pub present_hours: u32,
    pub absent_hours: u32,
    pub od_present_hours: Option<u32>,
    pub od_absent_hours: Option<u32>,
    pub medical_hours: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InternalMarkView {
    /// Stable id `<CODE>::<raw label>`, the same key used in change events.
    pub item_key: String,
    pub course_code: String,
    pub base_code: String,
    pub course_title: Option<String>,
    pub component: String,
    pub raw_text: String,
    pub marks_obtained: Option<f64>,
    pub max_marks: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradeView {
    pub semester_no: Option<u8>,
    pub course_code: String,
    pub base_code: String,
    pub course_title: Option<String>,
    pub credits: Option<u32>,
    pub category: Option<String>,
    pub exam_session: String,
    pub grade: String,
    pub cia_marks: Option<f64>,
    /// From `grade_scale`; `None` for grades not on the scale (not GPA-bearing).
    pub points: Option<f64>,
    pub counts_in_gpa: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemesterResultView {
    pub semester_no: u8,
    pub sgpa: Option<f64>,
    pub cgpa: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradeScaleEntry {
    pub grade: String,
    pub points: f64,
    pub counts_in_gpa: bool,
    pub is_pass: bool,
    pub min_aggregate: Option<u8>,
    pub max_aggregate: Option<u8>,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimetableView {
    pub day_of_week: u8,
    pub period_no: u8,
    pub course_code: String,
    pub base_code: String,
    pub course_title: Option<String>,
    pub venue: Option<String>,
    pub faculty_name: Option<String>,
    /// From `period_times` when the portal published a bell schedule.
    pub start_time: Option<NaiveTime>,
    pub end_time: Option<NaiveTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExamView {
    pub course_code: String,
    pub base_code: String,
    pub course_title: Option<String>,
    pub exam_type: String,
    pub exam_date: Option<NaiveDate>,
    pub start_time: Option<NaiveTime>,
    pub end_time: Option<NaiveTime>,
    pub session_label: Option<String>,
    pub venue: Option<String>,
    pub seat: Option<String>,
    pub status_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostelView {
    pub hostel_name: Option<String>,
    pub room_no: Option<String>,
    pub mess_name: Option<String>,
    pub allocated_on: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostelLogView {
    pub log_date: NaiveDate,
    pub log_time: Option<NaiveTime>,
    pub direction: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeeDueView {
    pub demand_key: String,
    pub source: Option<String>,
    pub category: Option<String>,
    pub fee_type: String,
    pub academic_year: Option<String>,
    pub amount_paise: i64,
    pub paid_paise: Option<i64>,
    pub due_date: Option<NaiveDate>,
    pub status: Option<String>,
    pub semester: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiptView {
    pub receipt_no: String,
    pub paid_on: Option<NaiveDate>,
    pub fee_type: Option<String>,
    pub mode: Option<String>,
    pub amount_paise: i64,
    pub source: Option<String>,
    pub category: Option<String>,
    pub semester: Option<i64>,
}

/// Fee demands plus receipts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FeesView {
    pub dues: Vec<FeeDueView>,
    pub receipts: Vec<ReceiptView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MealView {
    pub meal: String,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnouncementView {
    pub kind: String,
    pub title: String,
    pub url: String,
    pub published_on: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEventView {
    pub event: String,
    pub start_date: Option<NaiveDate>,
    pub end_date: Option<NaiveDate>,
    pub pdf_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodTimeView {
    pub period_no: u8,
    pub start_time: NaiveTime,
    pub end_time: NaiveTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramView {
    pub id: i64,
    pub school: String,
    pub program: String,
    pub batch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurriculumCourseView {
    pub semester_no: u8,
    pub course_code: String,
    pub course_title: Option<String>,
    pub credits: Option<u32>,
    pub pdf_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileView {
    pub id: i64,
    pub course_code: Option<String>,
    pub attachment_id: Option<String>,
    pub source_url: String,
    pub local_path: String,
    pub sha256: String,
    pub size: u64,
    pub etag: Option<String>,
    pub fetched_at: i64,
}
