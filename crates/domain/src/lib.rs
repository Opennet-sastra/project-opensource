//! Domain types and traits (no I/O, no heavy dependencies).
//!
//! Types for the public SASTRA website (sastra.edu), no login required. The authenticated
//! student portal lives in the `swi-core` / `swi-portal` crates.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomainError {
    /// The request never got an answer (connection, DNS, TLS, timeout).
    Network(String),
    /// The server answered with a non-success HTTP status (it is reachable).
    Http {
        status: u16,
        detail: String,
    },
    Parse(String),
    Other(String),
}

impl std::fmt::Display for DomainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(msg) => write!(f, "Network error: {msg}"),
            Self::Http { detail, .. } => write!(f, "HTTP error: {detail}"),
            Self::Parse(msg) => write!(f, "Parse error: {msg}"),
            Self::Other(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for DomainError {}

// ─────────────────────────────────────────────────────────────────────────────
// Public website domain types (sastra.edu — no login required)
// ─────────────────────────────────────────────────────────────────────────────

// Dates are ISO-8601 calendar dates (`YYYY-MM-DD`) stored as strings, which is
// also the storage format. This keeps `domain` dependency-free.

/// Which public feed an [`Announcement`] came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum AnnouncementKind {
    /// "Academic Updates" (`/academic-updates/…`): circulars, exam schedules,
    /// hall plans, scholarships.
    #[default]
    AcademicUpdate,
    /// "News / Events" (`/running-events/…`): workshops, conferences, news.
    NewsEvent,
}

impl AnnouncementKind {
    /// Stable machine name: `"academic_update"` or `"news_event"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AcademicUpdate => "academic_update",
            Self::NewsEvent => "news_event",
        }
    }
}

/// One item of the "Academic Updates" or "News / Events" feeds.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Announcement {
    pub kind: AnnouncementKind,
    /// Display title, whitespace-normalised.
    pub title: String,
    /// Absolute URL of the article. Stable across title edits, so it is the
    /// key for change detection.
    pub url: String,
    /// "Created Date" from the category listing, as `YYYY-MM-DD`. `None` when
    /// the item came from the homepage only.
    pub published: Option<String>,
    /// First day of the event, parsed from a title suffix such as
    /// `| 30 Nov - 05 Dec, 2026`, as `YYYY-MM-DD`.
    pub event_start: Option<String>,
    /// Last day of the event (`== event_start` for one-day events).
    pub event_end: Option<String>,
}

/// One programme/batch entry on the "Curriculum & Syllabus" page.
///
/// Each entry links to a Flip-PDF flipbook of the consolidated course
/// directory on `apps.sastra.edu`. The flipbooks are rendered images, so
/// semester-wise course lists are not scrapeable; they ship as static app
/// assets instead (see the Public Data Inventory).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CurriculumProgram {
    /// Campus tab, e.g. "Thanjavur", "Kumbakonam".
    pub campus: String,
    /// Programme group heading, e.g. "B.Tech., Programmes". May be empty.
    pub category: String,
    /// Programme title, e.g. "B.Tech. Electrical and Electronics Engineering".
    pub title: String,
    /// School code taken from the URL path, e.g. `SoC`, `SEEE`.
    pub school_code: Option<String>,
    /// Regulation batch as `YYYY-YY` (e.g. "2025-26"; five-year law batches
    /// read "2022-27").
    pub batch: Option<String>,
    /// Absolute, normalised URL of the flipbook. Unique per entry.
    pub index_url: String,
}

/// A school listed on the faculty index page.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FacultySchool {
    /// e.g. "School of Computing".
    pub name: String,
    /// Absolute URL of the school's staff-profile page.
    pub url: String,
}

/// A faculty member, with the full public profile shown on the school page.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FacultyMember {
    /// Staff code used by the site (e.g. "C1234"). Stable key.
    pub id: String,
    pub name: String,
    pub designation: String,
    /// Department code/name as shown, e.g. "CSE".
    pub department: String,
    /// School name, e.g. "School of Computing".
    pub school: String,
    /// Email address (the site renders `@` as an image; it is rebuilt here).
    pub email: Option<String>,
    /// Absolute URL to the photo.
    pub photo_url: Option<String>,
    /// One entry per degree line, e.g. "Ph.D. (Some University)".
    pub qualifications: Vec<String>,
    pub areas_of_interest: Vec<String>,
    pub orcid_url: Option<String>,
    /// Absolute URL of the school page the profile was read from.
    pub source_url: String,
}

/// One academic-calendar PDF.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CalendarEntry {
    /// Link text, e.g. "Calendar 2026 - 27".
    pub title: String,
    /// Academic year normalised to `YYYY-YY`, e.g. "2026-27".
    pub academic_year: Option<String>,
    /// Absolute URL of the PDF. Stable key.
    pub pdf_url: String,
}

/// All public data fetched from the main SASTRA website.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PublicData {
    /// "Academic Updates" feed.
    pub academic_updates: Vec<Announcement>,
    /// "News / Events" feed.
    pub news_events: Vec<Announcement>,
    /// Programme → batch → course-directory flipbook links.
    pub curriculum: Vec<CurriculumProgram>,
    /// Faculty directory (all schools combined).
    pub faculty: Vec<FacultyMember>,
    /// Academic calendar PDFs, newest first.
    pub calendar: Vec<CalendarEntry>,
}

/// Abstract contract for reading data from the public SASTRA website.
pub trait PublicSource: Send + Sync {
    fn fetch_public_data(
        &self,
    ) -> impl std::future::Future<Output = Result<PublicData, DomainError>> + Send;
}
