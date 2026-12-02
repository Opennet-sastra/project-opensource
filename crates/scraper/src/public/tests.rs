//! Parser tests against trimmed live snapshots in `fixtures/public/`.
//! No network access.

use domain::AnnouncementKind;

use super::{absolute_url, announcements, calendar, curriculum, faculty};

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/public")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read fixture {name}: {e}"))
}

// ── Helpers ───────────────────────────────────────────────────────────────

#[test]
fn absolute_url_handles_site_quirks() {
    let base = "https://www.sastra.edu/academics/calendar.html";
    assert_eq!(
        absolute_url(base, "/downloads/a b.pdf").as_deref(),
        Some("https://www.sastra.edu/downloads/a%20b.pdf")
    );
    assert_eq!(
        absolute_url(
            "https://www.sastra.edu/staffprofiles/schools/soc.php",
            "../upload/C1.jpg"
        )
        .as_deref(),
        Some("https://www.sastra.edu/staffprofiles/upload/C1.jpg")
    );
    assert_eq!(
        absolute_url(
            base,
            r"https://apps.sastra.edu/prog/SEEE\2025_26\BEEE202526"
        )
        .as_deref(),
        Some("https://apps.sastra.edu/prog/SEEE/2025_26/BEEE202526")
    );
    assert_eq!(absolute_url(base, "#top"), None);
    assert_eq!(absolute_url(base, "mailto:x@y.z"), None);
}

// ── Announcements ─────────────────────────────────────────────────────────

#[test]
fn listing_parses_titles_urls_and_dates() {
    let items = announcements::parse_listing(
        &fixture("academic_updates.html"),
        AnnouncementKind::AcademicUpdate,
    )
    .unwrap();
    assert_eq!(items.len(), 4);
    let first = &items[0];
    assert_eq!(first.kind, AnnouncementKind::AcademicUpdate);
    assert_eq!(
        first.title,
        "Commencement of Classes for Even Semester of AY 2026-27 & Tuition Fee Payment"
    );
    assert_eq!(
        first.url,
        "https://www.sastra.edu/academic-updates/4719-commencement-of-classes-for-even-semester-of-ay-2026-27-tuition-fee-payment.html"
    );
    assert_eq!(first.published.as_deref(), Some("2026-11-06"));
    assert!(items.iter().all(|a| a.published.is_some()));
    assert!(items.iter().all(|a| a
        .url
        .starts_with("https://www.sastra.edu/academic-updates/")));
}

#[test]
fn news_listing_extracts_event_ranges() {
    let items =
        announcements::parse_listing(&fixture("running_events.html"), AnnouncementKind::NewsEvent)
            .unwrap();
    assert_eq!(items.len(), 4);
    assert!(items.iter().all(|a| a.kind == AnnouncementKind::NewsEvent));
    let fdp = items
        .iter()
        .find(|a| a.title.contains("Foundations of AI"))
        .expect("FDP item");
    assert_eq!(fdp.event_start.as_deref(), Some("2026-11-30"));
    assert_eq!(fdp.event_end.as_deref(), Some("2026-12-05"));
}

#[test]
fn listing_without_table_is_a_layout_error() {
    let err = announcements::parse_listing(
        "<html><body>maintenance</body></html>",
        AnnouncementKind::NewsEvent,
    );
    assert!(matches!(err, Err(domain::DomainError::Parse(_))));
}

#[test]
fn homepage_parses_both_feeds_and_ignores_commented_markup() {
    let items = announcements::parse_homepage(&fixture("home.html")).unwrap();
    let updates: Vec<_> = items
        .iter()
        .filter(|a| a.kind == AnnouncementKind::AcademicUpdate)
        .collect();
    let news: Vec<_> = items
        .iter()
        .filter(|a| a.kind == AnnouncementKind::NewsEvent)
        .collect();
    assert_eq!(updates.len(), 3);
    assert_eq!(news.len(), 3);
    assert!(items.iter().all(|a| !a.title.contains("STALE")));
    assert!(items.iter().all(|a| a.published.is_none()));
    assert_eq!(
        updates[0].title,
        "HALL PLAN - Nov/Dec 2026 END SEMESTER EXAMS - THANJAVUR CAMPUS & SRC"
    );
    let workshop = news
        .iter()
        .find(|a| a.title.contains("Indo-German"))
        .unwrap();
    assert_eq!(workshop.event_start.as_deref(), Some("2026-12-01"));
    assert_eq!(workshop.event_end.as_deref(), Some("2026-12-03"));
}

#[test]
fn homepage_without_sections_is_a_layout_error() {
    assert!(announcements::parse_homepage("<html><body></body></html>").is_err());
}

// ── Calendar ──────────────────────────────────────────────────────────────

#[test]
fn calendar_lists_pdfs_newest_first() {
    let entries = calendar::parse_calendar(&fixture("calendar.html")).unwrap();
    assert_eq!(entries.len(), 7, "{entries:#?}");
    assert_eq!(entries[0].title, "Calendar 2026 - 27");
    assert_eq!(entries[0].academic_year.as_deref(), Some("2026-27"));
    assert_eq!(
        entries[0].pdf_url,
        "https://www.sastra.edu/downloads/menu/Academics/2026-27/T_Calendar-2627U1.pdf"
    );
    // The print-article link in the same block is not a PDF and is skipped.
    assert!(entries.iter().all(|e| std::path::Path::new(&e.pdf_url)
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("pdf"))));
    // Spaces are percent-encoded; existing escapes are kept.
    assert!(entries
        .iter()
        .any(|e| e.pdf_url.ends_with("Calender%202015-16.pdf")
            && e.academic_year.as_deref() == Some("2015-16")));
    assert!(entries
        .iter()
        .any(|e| e.pdf_url.ends_with("Calendar%202013.pdf")
            && e.academic_year.as_deref() == Some("2013-14")));
}

#[test]
fn calendar_without_article_is_a_layout_error() {
    assert!(calendar::parse_calendar("<html></html>").is_err());
}

// ── Curriculum ────────────────────────────────────────────────────────────

#[test]
fn curriculum_parses_programmes_and_batches() {
    let programs = curriculum::parse_curriculum(&fixture("curriculum.html")).unwrap();

    // Chennai cards carry no links and are skipped.
    assert!(programs.iter().all(|p| p.campus != "Chennai"));
    assert!(programs.iter().any(|p| p.campus == "Kumbakonam"));
    assert!(
        programs
            .iter()
            .all(|p| p.index_url.starts_with("https://apps.sastra.edu/")
                && p.index_url.ends_with('/'))
    );
    assert!(programs.iter().all(|p| !p.index_url.contains('\\')));

    let eee: Vec<_> = programs
        .iter()
        .filter(|p| p.title == "B.Tech. Electrical and Electronics Engineering")
        .collect();
    assert_eq!(eee.len(), 2);
    assert_eq!(eee[0].campus, "Thanjavur");
    assert_eq!(eee[0].category, "B.Tech., Programmes");
    assert_eq!(eee[0].school_code.as_deref(), Some("SEEE"));
    assert_eq!(eee[0].batch.as_deref(), Some("2024-25"));
    assert_eq!(
        eee[1].index_url,
        "https://apps.sastra.edu/prog/SEEE/2025_26/BEEE202526/"
    );

    let first_year = programs
        .iter()
        .find(|p| p.title == "B.Tech. First Year")
        .unwrap();
    assert_eq!(first_year.batch.as_deref(), Some("2026-27"));
    assert_eq!(first_year.school_code.as_deref(), Some("FIRSTYEAR"));

    let law = programs
        .iter()
        .find(|p| p.title == "LAW - B.A. LL.B.")
        .unwrap();
    assert_eq!(law.batch.as_deref(), Some("2022-27"));
    assert_eq!(law.category, "LAW Programmes");

    let cse = programs.iter().find(|p| p.campus == "Kumbakonam").unwrap();
    assert_eq!(cse.school_code.as_deref(), Some("SoC"));
    assert_eq!(cse.batch.as_deref(), Some("2021-22"));
}

#[test]
fn curriculum_url_helpers() {
    assert_eq!(
        curriculum::batch_from_url("https://apps.sastra.edu/prog/SoME/BMECH/202223/").as_deref(),
        Some("2022-23")
    );
    assert_eq!(
        curriculum::batch_from_url("https://apps.sastra.edu/prog/SoC/MCA/"),
        None
    );
    assert_eq!(
        curriculum::school_code_from_url("https://apps.sastra.edu/prog/Prog/SoC/IT/").as_deref(),
        Some("SoC")
    );
}

// ── Faculty ───────────────────────────────────────────────────────────────

#[test]
fn faculty_index_lists_schools() {
    let schools = faculty::parse_faculty_index(&fixture("faculty_index.html")).unwrap();
    assert_eq!(schools.len(), 9);
    assert_eq!(schools[0].name, "School of Computing");
    assert_eq!(
        schools[0].url,
        "https://www.sastra.edu/staffprofiles/schools/soc.php"
    );
    assert!(schools
        .iter()
        .any(|s| s.name == "School of Chemical & Biotechnology"));
}

#[test]
fn faculty_school_page_parses_cards_and_profiles() {
    let url = "https://www.sastra.edu/staffprofiles/schools/soc.php";
    let members =
        faculty::parse_school_faculty(&fixture("faculty_school.html"), url, "School of Computing")
            .unwrap();
    assert_eq!(members.len(), 3);

    let a = &members[0];
    assert_eq!(a.id, "C0001");
    assert_eq!(a.name, "Dr. EXAMPLE PERSON A");
    assert_eq!(a.designation, "Dean");
    assert_eq!(a.department, "CSE");
    assert_eq!(a.school, "School of Computing");
    assert_eq!(a.email.as_deref(), Some("persona@example.sastra.edu"));
    assert_eq!(
        a.photo_url.as_deref(),
        Some("https://www.sastra.edu/staffprofiles/upload/C0001.jpg")
    );
    assert_eq!(
        a.qualifications,
        [
            "M.C.A. (Example University)",
            "M.E. (Example Institute)",
            "Ph.D. (Example Institute of Technology)"
        ]
    );
    assert_eq!(
        a.areas_of_interest,
        ["Network Security & Cryptography, Cloud Computing and Big Data Analytics"]
    );
    assert_eq!(
        a.orcid_url.as_deref(),
        Some("https://orcid.org/0000-0000-0000-0001")
    );
    assert_eq!(a.source_url, url);

    let b = &members[1];
    assert_eq!(b.designation, "Associate Dean Research");
    assert_eq!(b.department, "ECE");
    assert_eq!(b.areas_of_interest, ["VLSI", "Embedded Systems"]);
    assert_eq!(b.orcid_url, None, "empty ORCID href");

    // Card without a modal and without an email still yields a member.
    let c = &members[2];
    assert_eq!(c.id, "RF001");
    assert_eq!(c.designation, "Research Fellow");
    assert_eq!(c.email, None);
    assert_eq!(c.school, "School of Computing");
    assert_eq!(c.qualifications.len(), 0);
}

#[test]
fn faculty_page_without_grid_is_a_layout_error() {
    assert!(faculty::parse_school_faculty("<html></html>", "https://x/", "X").is_err());
}
