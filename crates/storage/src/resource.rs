//! Resource names (as stored in `sync_state` / `change_events`) and sync bookkeeping types.

use serde::{Deserialize, Serialize};

/// One independently synced data source.
///
/// [`Resource::as_str`] is the stable name stored in `sync_state.resource` and
/// `change_events.resource`; never rename an existing value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Resource {
    /// Student profile (`students` row). Written with `upsert_student`.
    Profile,
    /// Course registration for a semester (credits, category, section, faculty).
    Courses,
    AttendanceSummary,
    AttendanceLogs,
    AttendanceMonthly,
    InternalMarks,
    Grades,
    SemesterResults,
    Timetable,
    ExamSchedule,
    Hostel,
    HostelLogs,
    /// Fee dues of one institution tab (`accounts/Feedue.jsp?arg=N`; resource 20 rows of that
    /// institution on the parent portal). Each tab syncs and fails on its own and writes only
    /// its own `fee_dues.source` rows. "SASTRA Due" (`arg=1`, source `sastra`).
    FeeDuesSastra,
    /// "Hostel Due" (`arg=2`, source `hostel`).
    FeeDuesHostel,
    PaymentReceipts,
    // ── academics extras ──
    /// End-semester assessment pattern per course (resource 57).
    EndSemAssessment,
    /// Courses not yet cleared (resource 61).
    Arrears,
    /// The student's faculty mentor (resource 41 parent / 43 student).
    Mentor,
    // ── end academics extras ──
    // Public (student-independent) resources.
    Announcements,
    Calendar,
    MessMenu,
    PeriodTimes,
    Curriculum,
}

impl Resource {
    /// Every resource, student-specific first.
    pub const ALL: [Resource; 23] = [
        Resource::Profile,
        Resource::Courses,
        Resource::AttendanceSummary,
        Resource::AttendanceLogs,
        Resource::AttendanceMonthly,
        Resource::InternalMarks,
        Resource::Grades,
        Resource::SemesterResults,
        Resource::Timetable,
        Resource::ExamSchedule,
        Resource::Hostel,
        Resource::HostelLogs,
        Resource::FeeDuesSastra,
        Resource::FeeDuesHostel,
        Resource::PaymentReceipts,
        // academics extras
        Resource::EndSemAssessment,
        Resource::Arrears,
        Resource::Mentor,
        Resource::Announcements,
        Resource::Calendar,
        Resource::MessMenu,
        Resource::PeriodTimes,
        Resource::Curriculum,
    ];

    /// Stable storage name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Resource::Profile => "profile",
            Resource::Courses => "courses",
            Resource::AttendanceSummary => "attendance_summary",
            Resource::AttendanceLogs => "attendance_logs",
            Resource::AttendanceMonthly => "attendance_monthly",
            Resource::InternalMarks => "internal_marks",
            Resource::Grades => "grades",
            Resource::SemesterResults => "semester_results",
            Resource::Timetable => "timetable",
            Resource::ExamSchedule => "exam_schedule",
            Resource::Hostel => "hostel",
            Resource::HostelLogs => "hostel_logs",
            Resource::FeeDuesSastra => "fee_dues_sastra",
            Resource::FeeDuesHostel => "fee_dues_hostel",
            Resource::PaymentReceipts => "payment_receipts",
            // academics extras
            Resource::EndSemAssessment => "end_sem_assessment",
            Resource::Arrears => "arrears",
            Resource::Mentor => "mentor",
            Resource::Announcements => "announcements",
            Resource::Calendar => "calendar",
            Resource::MessMenu => "mess_menu",
            Resource::PeriodTimes => "period_times",
            Resource::Curriculum => "curriculum",
        }
    }

    /// Parse a stored name.
    pub fn from_name(s: &str) -> Option<Resource> {
        Resource::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// The synced per-institution fee-due resources (SASTRA and Hostel; the SRC and Chennai
    /// Campus tabs belong to other campuses and are not synced, by owner decision).
    pub const FEE_DUES: [Resource; 2] = [Resource::FeeDuesSastra, Resource::FeeDuesHostel];

    /// For a fee-due resource, the `fee_dues.source` value its rows carry (`sastra` or
    /// `hostel`); `None` for every other resource.
    pub const fn fee_due_source(self) -> Option<&'static str> {
        match self {
            Resource::FeeDuesSastra => Some("sastra"),
            Resource::FeeDuesHostel => Some("hostel"),
            _ => None,
        }
    }

    /// The fee-due resource whose rows carry `source`, if any.
    pub fn fee_dues_for_source(source: &str) -> Option<Resource> {
        Resource::FEE_DUES
            .into_iter()
            .find(|r| r.fee_due_source() == Some(source))
    }

    /// True for sastra.edu resources that are not tied to a student
    /// (`sync_state.student_id IS NULL`).
    pub const fn is_public(self) -> bool {
        matches!(
            self,
            Resource::Announcements
                | Resource::Calendar
                | Resource::MessMenu
                | Resource::PeriodTimes
                | Resource::Curriculum
        )
    }

    /// Whether a sync records `change_events` (toast-worthy changes). Fast-moving
    /// counters such as attendance would toast on every sync, so they do not.
    pub const fn emits_changes(self) -> bool {
        matches!(
            self,
            Resource::InternalMarks
                | Resource::Grades
                | Resource::SemesterResults
                | Resource::ExamSchedule
                | Resource::FeeDuesSastra
                | Resource::FeeDuesHostel
                | Resource::PaymentReceipts
                | Resource::Arrears
                | Resource::Announcements
                | Resource::Calendar
        )
    }

    /// Age (seconds) after which data counts as stale.
    pub const fn stale_after_secs(self) -> i64 {
        const HOUR: i64 = 3600;
        match self {
            Resource::AttendanceSummary | Resource::AttendanceLogs | Resource::HostelLogs => {
                6 * HOUR
            }
            Resource::InternalMarks
            | Resource::ExamSchedule
            | Resource::FeeDuesSastra
            | Resource::FeeDuesHostel
            | Resource::PaymentReceipts
            | Resource::Announcements => 24 * HOUR,
            _ => 7 * 24 * HOUR,
        }
    }
}

impl std::fmt::Display for Resource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a sync attempt failed. Stored in `sync_state.last_status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncFailure {
    ParseError,
    LayoutChanged,
    AuthError,
    NetworkError,
    PortalDown,
    /// No implementation can sync this resource yet (schema 2+).
    Unsupported,
}

impl SyncFailure {
    pub const fn as_str(self) -> &'static str {
        match self {
            SyncFailure::ParseError => "parse_error",
            SyncFailure::LayoutChanged => "layout_changed",
            SyncFailure::AuthError => "auth_error",
            SyncFailure::NetworkError => "network_error",
            SyncFailure::PortalDown => "portal_down",
            SyncFailure::Unsupported => "unsupported",
        }
    }
}

/// How current a resource's data is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    /// Never synced successfully (there may still be no data).
    Never,
    /// Last attempt succeeded and is younger than `stale_after_secs`.
    Fresh,
    /// Last success is older than `stale_after_secs`.
    Stale,
    /// The latest attempt failed; the previous data (if any) is kept.
    Failed,
}

/// Per-resource sync status for "last updated" labels and offline banners.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncStatus {
    pub resource: Resource,
    pub last_attempt_at: Option<i64>,
    pub last_success_at: Option<i64>,
    /// `ok`, `empty`, or a [`SyncFailure`] name.
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub row_count: Option<i64>,
    pub freshness: Freshness,
}

/// What a `replace_*` write changed, by natural key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub resource: Option<Resource>,
    /// The content hash matched the stored one; nothing was written.
    pub unchanged: bool,
    /// First successful sync of this resource: everything is "inserted", but no
    /// change events were recorded (this sync is the baseline).
    pub baseline: bool,
    pub inserted: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

impl ChangeSet {
    /// The result of a skipped write (hash unchanged).
    pub fn unchanged(resource: Resource) -> ChangeSet {
        ChangeSet {
            resource: Some(resource),
            unchanged: true,
            ..ChangeSet::default()
        }
    }

    /// No inserted, changed or removed keys.
    pub fn is_empty(&self) -> bool {
        self.inserted.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// Kind of a recorded change event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Changed,
    Removed,
}

impl ChangeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Changed => "changed",
            ChangeKind::Removed => "removed",
        }
    }

    pub(crate) fn from_name(s: &str) -> Option<ChangeKind> {
        match s {
            "added" => Some(ChangeKind::Added),
            "changed" => Some(ChangeKind::Changed),
            "removed" => Some(ChangeKind::Removed),
            _ => None,
        }
    }
}

/// One unseen change for toasts / "New" badges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEvent {
    pub id: i64,
    pub resource: Resource,
    pub kind: ChangeKind,
    /// Stable item id, e.g. `CSE307R01::Mid-term 2` for internal marks.
    pub item_key: String,
    /// Human-readable one-liner, e.g. `Mid-term 2 in Data Structures`.
    pub summary: String,
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_round_trip() {
        let mut names: Vec<_> = Resource::ALL.iter().map(|r| r.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Resource::ALL.len());
        for r in Resource::ALL {
            assert_eq!(Resource::from_name(r.as_str()), Some(r));
        }
    }
}
