//! Page modules and the page registry.
//!
//! # Registry
//!
//! [`PageId`] lists every known read-only portal page with its path (relative to the portal's
//! base URL). [`capture_paths`] expands it into the list the `capture` example probes.
//!
//! # Writing a page module (template)
//!
//! One module per portal page, in `src/modules/<name>.rs` (or a directory when the page needs
//! several files). Develop it **offline** against HTML saved by the `capture` example; never write
//! selectors from the sidebar JavaScript alone. Each module:
//!
//! 1. defines its typed, `serde::Serialize` output (dates as `NaiveDate`, money as paise,
//!    `Raw<T>` for key fields, course code plus `base_code`);
//! 2. implements [`Page`]: `ID` and a **pure** `parse(html) -> FetchResult<Output>` that checks
//!    structural markers first ([`engine::require_markers`](crate::engine::require_markers) /
//!    [`require_selector`](crate::engine::require_selector)), returns
//!    [`rows_or_empty`](crate::engine::rows_or_empty) for list pages, and never turns a
//!    missing marker into an empty list;
//! 3. exposes the two free functions the architecture contract names;
//! 4. has unit tests on small **synthetic** HTML (no real student data in the repo);
//! 5. adds itself to the dispatch in `examples/fetch.rs` (one match arm).
//!
//! ```ignore
//! use crate::{engine, modules::{Page, PageId}, parse, PortalClient};
//! use swi_core::{FetchResult, Result, Session};
//!
//! #[derive(Debug, Clone, PartialEq, serde::Serialize)]
//! pub struct HostelRow { pub block: String, pub room: String }
//!
//! pub struct Hostel;
//!
//! impl Page for Hostel {
//!     const ID: PageId = PageId::Hostel;
//!     type Output = Vec<HostelRow>;
//!
//!     fn parse(html: &str) -> FetchResult<Self::Output> {
//!         engine::from_result((|| {
//!             let name = Self::ID.name();
//!             engine::require_markers(name, html, &["Block", "Room"])?;
//!             let doc = parse::document(html);
//!             let table = parse::find_table_with_headers(&doc, &["Block", "Room"])
//!                 .ok_or_else(|| engine::layout_changed(name, "hostel table"))?;
//!             let rows = parse::table_rows(table).into_iter().skip(1)
//!                 .map(|r| HostelRow { block: r[0].clone(), room: r[1].clone() })
//!                 .collect();
//!             Ok(engine::rows_or_empty(rows))
//!         })())
//!     }
//! }
//!
//! /// Pure parser (offline / tests).
//! pub fn parse(html: &str) -> FetchResult<Vec<HostelRow>> { Hostel::parse(html) }
//!
//! /// Fetch and parse through the engine.
//! pub async fn fetch(client: &PortalClient, session: &Session)
//!     -> Result<FetchResult<Vec<HostelRow>>> { client.fetch::<Hostel>(session).await }
//! ```

use swi_core::FetchResult;

// ── attendance + hostel pages (resources 3, 7, 15, 25) ──────────────────────
pub mod absent_hours;
pub mod attendance;
pub mod empty_state;
pub mod hostel;
pub mod mentor_meetings;
// ── end attendance + hostel pages ───────────────────────────────────────────
// ── fees (phases 13, 14) ──
pub mod fee_collections;
pub mod fee_due;
pub mod fee_due_resource;
// ── end fees ──
// ── hour-wise attendance, hostel attendance / absences, fee receipts, amount issued ──
pub mod amount_issued;
pub mod fee_receipts;
pub mod generic_table;
pub mod hostel_absence;
pub mod hostel_attendance;
pub mod hour_wise;
// ── end hour-wise / hostel / receipts ──
// ── academics page modules ──────────────────────────────────────────────────
pub mod courses;
pub mod exam_schedule;
pub mod grades;
pub mod internal_marks;
pub mod profile;
mod tables;
pub mod timetable;
// ── academics extras (resources 37, 40, 41/43, 57, 61; course log) ──
pub mod arrears;
pub mod course_log;
pub mod current_courses;
pub mod end_sem_assessment;
pub mod hall_ticket;
pub mod mentor;
// ── end academics extras ──

/// A parsed portal page. Implemented by every page module; see the [module docs](self) for the
/// template.
pub trait Page {
    /// Which registry page this module parses (gives its path and error name).
    const ID: PageId;
    /// Parsed data.
    type Output;
    /// Pure parser: validated HTML in, typed data out. No I/O.
    fn parse(html: &str) -> FetchResult<Self::Output>;
}

/// Every known read-only page of the student portal.
///
/// Paths are relative to the portal base (`PortalKind::base_url`). They come from the sidebar
/// handlers and the previous scraper and are **not all confirmed**: the `capture` example records
/// the HTTP status of each so the real locations can be settled (some may need a `usermanager/`
/// prefix). The parent portal is assumed to use the same paths until a capture shows otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PageId {
    /// Student home / profile (`usermanager/home.jsp`). Confirmed live.
    Home,
    /// Hostel details (resource 3).
    Hostel,
    /// Course history (resource 4).
    CourseHistory,
    /// Attendance summary (resource 7).
    Attendance,
    /// Internal (CIA) marks (resource 22).
    InternalMarks,
    /// Exam schedule (resource 23).
    ExamSchedule,
    /// Absent hours (resource 25).
    AbsentHours,
    /// Grades / GPA (resource 28).
    Grades,
    /// Weekly timetable.
    Timetable,
    /// Fee dues index: one tab per institution, each loading `accounts/Feedue.jsp?arg=N`.
    /// Confirmed live.
    FeeDueIndex,
    /// Fee dues, "SASTRA Due" tab (`arg=1`). Confirmed live.
    FeeDueCampus,
    /// Fee dues, "Hostel Due" tab (`arg=2`). Confirmed live.
    FeeDueHostel,
    /// Fee dues, "SRC Due" tab (`arg=4`). Confirmed live (same layout as `arg=1`).
    FeeDueSrc,
    /// Fee dues, "Chennai Campus Due" tab (`arg=7`). Confirmed live (same layout as `arg=1`).
    FeeDueChennai,
    /// Fee collections / payment history (resource 12). Confirmed live on both portals.
    FeeCollections,
    /// Fee dues as one table (resource 20). Parent portal only (confirmed live); the student
    /// portal serves an empty body here.
    FeeDueResource,
    /// Hour-wise attendance grid (date × period). Confirmed live on both portals.
    HourWiseAttendance,
    /// Course log landing page: a course selector; the log itself loads by AJAX GET from
    /// `academy/StudentCourseLogDetailsInner.jsp` once a course is picked.
    CourseLog,
    /// Internal mark details (academy page; resource 22 may supersede it).
    InternalMarkDetails,
    /// Hostel attendance: a date-range form whose data is `POSTed` for (GET view only). Student
    /// portal only.
    HostelAttendance,
    /// Course registration (current-semester courses).
    CourseRegistration,
    // ── attendance + hostel additions ──
    /// Mentor meeting details (resource 15).
    MentorMeetings,
    // ── academics ──
    /// "GENERAL PROFILE" (resource 1): name, register no, photo.
    GeneralProfile,
    /// Nominal roll: subjects appearing for the end-semester exams (resource 29).
    NominalRoll,
    /// End-semester hall plan: venue/seat (resource 27).
    HallPlan,
    // ── academics extras ──
    /// "COURSES (CURRENT SEMESTER)" with faculty and GCR code (resource 40).
    CurrentCourses,
    /// End-semester assessment pattern per course (resource 57).
    EndSemAssessment,
    /// Hall ticket landing page: instructions + print button, no exam rows (resource 37).
    HallTicket,
    /// Arrear details (resource 61).
    Arrears,
    /// Mentor details on the parent portal (resource 41).
    MentorParent,
    /// Mentor details on the student portal (resource 43).
    MentorStudent,
    // ── hostel absences, fee receipts, amount issued ──
    /// Hostel "Absent Abstract" (resource 32).
    HostelAbsentAbstract,
    /// Hostel "Absent Details" (resource 33).
    HostelAbsentDetails,
    /// Fee receipts with receipt numbers (resource 39). Student portal only.
    FeeReceipts,
    /// "SCHOLARSHIP AMOUNT ISSUED" (resource 71).
    AmountIssued,
}

/// Path of the generic resource dispatcher page (`getStudentDetails(N)` in the sidebar).
pub const RESOURCE_PATH: &str = "resource/StudentDetailsResources.jsp";

/// Resource ids probed by [`capture_paths`].
pub const CAPTURE_RESOURCE_IDS: std::ops::RangeInclusive<u32> = 1..=30;

/// Sidebar resource ids outside [`CAPTURE_RESOURCE_IDS`], read from both portals' sidebars:
/// 32 absent abstract (hostel), 33 absent details (hostel), 37 hall ticket, 39 fee receipts,
/// 40 current-semester courses, 41/43 mentor (parent/student), 42/59 index card (parent/student),
/// 57 end-semester assessment, 61 arrear details, 71 amount issued.
/// Action pages (35 exam-centre choice, 64 event registration, 72 payment acknowledgement) are
/// denylisted instead.
pub const CAPTURE_EXTRA_RESOURCE_IDS: &[u32] = &[32, 33, 37, 39, 40, 41, 42, 43, 57, 59, 61, 71];

/// Path of resource `id` on the dispatcher page.
pub fn resource_path(id: u32) -> String {
    format!("{RESOURCE_PATH}?resourceid={id}")
}

impl PageId {
    /// Every page, in Inventory order.
    pub const ALL: &'static [PageId] = &[
        Self::Home,
        Self::CourseRegistration,
        Self::CourseHistory,
        Self::Timetable,
        Self::InternalMarks,
        Self::InternalMarkDetails,
        Self::Attendance,
        Self::HourWiseAttendance,
        Self::AbsentHours,
        Self::ExamSchedule,
        Self::Grades,
        Self::FeeDueIndex,
        Self::FeeDueCampus,
        Self::FeeDueHostel,
        Self::FeeDueSrc,
        Self::FeeDueChennai,
        Self::FeeCollections,
        Self::FeeDueResource,
        Self::Hostel,
        Self::HostelAttendance,
        Self::CourseLog,
        // attendance + hostel additions
        Self::MentorMeetings,
        // academics
        Self::GeneralProfile,
        Self::NominalRoll,
        Self::HallPlan,
        // academics extras
        Self::CurrentCourses,
        Self::EndSemAssessment,
        Self::HallTicket,
        Self::Arrears,
        Self::MentorParent,
        Self::MentorStudent,
        // hostel absences, fee receipts, amount issued
        Self::HostelAbsentAbstract,
        Self::HostelAbsentDetails,
        Self::FeeReceipts,
        Self::AmountIssued,
    ];

    /// Path relative to the portal base.
    pub const fn path(self) -> &'static str {
        match self {
            Self::Home => "usermanager/home.jsp",
            Self::Hostel => "resource/StudentDetailsResources.jsp?resourceid=3",
            Self::CourseHistory => "resource/StudentDetailsResources.jsp?resourceid=4",
            Self::Attendance => "resource/StudentDetailsResources.jsp?resourceid=7",
            Self::InternalMarks => "resource/StudentDetailsResources.jsp?resourceid=22",
            Self::ExamSchedule => "resource/StudentDetailsResources.jsp?resourceid=23",
            Self::AbsentHours => "resource/StudentDetailsResources.jsp?resourceid=25",
            Self::Grades => "resource/StudentDetailsResources.jsp?resourceid=28",
            Self::Timetable => "academy/frmStudentTimetable.jsp",
            Self::FeeDueIndex => "accounts/FeedueIndex.jsp",
            Self::FeeDueCampus => "accounts/Feedue.jsp?arg=1",
            Self::FeeDueHostel => "accounts/Feedue.jsp?arg=2",
            Self::FeeDueSrc => "accounts/Feedue.jsp?arg=4",
            Self::FeeDueChennai => "accounts/Feedue.jsp?arg=7",
            Self::FeeCollections => "resource/StudentDetailsResources.jsp?resourceid=12",
            Self::FeeDueResource => "resource/StudentDetailsResources.jsp?resourceid=20",
            // Real paths from the sidebar scripts (`getHourwiseAttendance`, `getCourseLogDetails`,
            // `funHostelAttendance` in usermanager/home.jsp); the un-prefixed guesses were 404s.
            Self::HourWiseAttendance => "academy/studentHourWiseAttendance.jsp",
            Self::CourseLog => "academy/StudentCourseLogDetails.jsp",
            Self::InternalMarkDetails => "studentInternalMarkDetails.jsp",
            Self::HostelAttendance => "academy/HostelAttendance.jsp",
            Self::CourseRegistration => "StudentCourseRegistrationIndex.jsp",
            // attendance + hostel additions
            Self::MentorMeetings => "resource/StudentDetailsResources.jsp?resourceid=15",
            // academics
            Self::GeneralProfile => "resource/StudentDetailsResources.jsp?resourceid=1",
            Self::NominalRoll => "resource/StudentDetailsResources.jsp?resourceid=29",
            Self::HallPlan => "resource/StudentDetailsResources.jsp?resourceid=27",
            // academics extras
            Self::CurrentCourses => "resource/StudentDetailsResources.jsp?resourceid=40",
            Self::EndSemAssessment => "resource/StudentDetailsResources.jsp?resourceid=57",
            Self::HallTicket => "resource/StudentDetailsResources.jsp?resourceid=37",
            Self::Arrears => "resource/StudentDetailsResources.jsp?resourceid=61",
            Self::MentorParent => "resource/StudentDetailsResources.jsp?resourceid=41",
            Self::MentorStudent => "resource/StudentDetailsResources.jsp?resourceid=43",
            // hostel absences, fee receipts, amount issued
            Self::HostelAbsentAbstract => "resource/StudentDetailsResources.jsp?resourceid=32",
            Self::HostelAbsentDetails => "resource/StudentDetailsResources.jsp?resourceid=33",
            Self::FeeReceipts => "resource/StudentDetailsResources.jsp?resourceid=39",
            Self::AmountIssued => "resource/StudentDetailsResources.jsp?resourceid=71",
        }
    }

    /// Stable `snake_case` name, used in errors, CLI arguments and JSON.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Hostel => "hostel",
            Self::CourseHistory => "course_history",
            Self::Attendance => "attendance",
            Self::InternalMarks => "internal_marks",
            Self::ExamSchedule => "exam_schedule",
            Self::AbsentHours => "absent_hours",
            Self::Grades => "grades",
            Self::Timetable => "timetable",
            Self::FeeDueIndex => "fee_due_index",
            Self::FeeDueCampus => "fee_due_campus",
            Self::FeeDueHostel => "fee_due_hostel",
            Self::FeeDueSrc => "fee_due_src",
            Self::FeeDueChennai => "fee_due_chennai",
            Self::FeeCollections => "fee_collections",
            Self::FeeDueResource => "fee_due_resource",
            Self::HourWiseAttendance => "hour_wise_attendance",
            Self::CourseLog => "course_log",
            Self::InternalMarkDetails => "internal_mark_details",
            Self::HostelAttendance => "hostel_attendance",
            Self::CourseRegistration => "course_registration",
            // attendance + hostel additions
            Self::MentorMeetings => "mentor_meetings",
            // academics
            Self::GeneralProfile => "general_profile",
            Self::NominalRoll => "nominal_roll",
            Self::HallPlan => "hall_plan",
            // academics extras
            Self::CurrentCourses => "current_courses",
            Self::EndSemAssessment => "end_sem_assessment",
            Self::HallTicket => "hall_ticket",
            Self::Arrears => "arrears",
            Self::MentorParent => "mentor_parent",
            Self::MentorStudent => "mentor_student",
            // hostel absences, fee receipts, amount issued
            Self::HostelAbsentAbstract => "hostel_absent_abstract",
            Self::HostelAbsentDetails => "hostel_absent_details",
            Self::FeeReceipts => "fee_receipts",
            Self::AmountIssued => "amount_issued",
        }
    }

    /// Look a page up by [`name`](Self::name).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.name() == name)
    }

    /// Look a page up by its [`path`](Self::path) (or the `usermanager/`-prefixed variant).
    pub fn from_path(path: &str) -> Option<Self> {
        let p = path.strip_prefix("usermanager/").unwrap_or(path);
        Self::ALL
            .iter()
            .copied()
            .find(|id| id.path() == path || id.path() == p)
    }
}

/// Every path the `capture` example probes, without duplicates:
///
/// * each [`PageId`] path;
/// * resource ids [`CAPTURE_RESOURCE_IDS`] on the dispatcher page;
/// * for each of those not already under `usermanager/`, the `usermanager/`-prefixed variant
///   (the sidebar lives in `usermanager/home.jsp`, so relative links may resolve there).
///
/// All are plain GETs of read pages; denylisted resource ids
/// ([`FORBIDDEN_RESOURCE_IDS`](crate::http::FORBIDDEN_RESOURCE_IDS), e.g. the counseling request
/// form) are skipped, and the transport denylist still applies to each.
pub fn capture_paths() -> Vec<String> {
    let mut base: Vec<String> = PageId::ALL.iter().map(|p| p.path().to_owned()).collect();
    base.extend(
        CAPTURE_RESOURCE_IDS
            .chain(CAPTURE_EXTRA_RESOURCE_IDS.iter().copied())
            .filter(|id| !crate::http::FORBIDDEN_RESOURCE_IDS.contains(id))
            .map(resource_path),
    );
    let mut out: Vec<String> = Vec::new();
    for p in base {
        for candidate in [
            Some(p.clone()),
            (!p.starts_with("usermanager/")).then(|| format!("usermanager/{p}")),
        ]
        .into_iter()
        .flatten()
        {
            if !out.contains(&candidate) {
                out.push(candidate);
            }
        }
    }
    out
}

/// File name a capture of `path` is saved under: path characters other than ASCII letters,
/// digits, `.`, `-` and `_` become `_`, plus `.html`. E.g.
/// `resource/StudentDetailsResources.jsp?resourceid=7` →
/// `resource_StudentDetailsResources.jsp_resourceid_7.html`.
pub fn capture_file_name(path: &str) -> String {
    let stem: String = path
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{stem}.html")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::is_session_action, http::is_forbidden_path};

    #[test]
    fn registry_is_consistent() {
        for id in PageId::ALL {
            assert_eq!(PageId::from_name(id.name()), Some(*id));
            assert_eq!(PageId::from_path(id.path()), Some(*id));
            assert!(!id.path().starts_with('/'));
        }
        let mut names: Vec<_> = PageId::ALL.iter().map(|p| p.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), PageId::ALL.len());
        assert_eq!(
            PageId::from_path("usermanager/academy/studentHourWiseAttendance.jsp"),
            Some(PageId::HourWiseAttendance)
        );
    }

    #[test]
    fn capture_list_is_safe_and_complete() {
        let paths = capture_paths();
        for p in &paths {
            assert!(!is_forbidden_path(p), "{p} is denylisted");
            assert!(!is_session_action(p), "{p} is a session action");
        }
        let mut dedup = paths.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(dedup.len(), paths.len());
        for id in PageId::ALL {
            assert!(paths.iter().any(|p| p == id.path()));
        }
        assert!(paths.contains(&resource_path(30)));
        assert!(
            !paths.contains(&resource_path(8)),
            "counseling request form"
        );
        assert!(paths.contains(&format!("usermanager/{}", resource_path(1))));
        assert!(!paths.contains(&"usermanager/usermanager/home.jsp".to_owned()));
    }

    #[test]
    fn capture_names_are_flat() {
        assert_eq!(
            capture_file_name("resource/StudentDetailsResources.jsp?resourceid=7"),
            "resource_StudentDetailsResources.jsp_resourceid_7.html"
        );
        assert_eq!(capture_file_name("../x"), ".._x.html");
    }
}
