//! Fetch live data from www.sastra.edu and print it as tables.
//!
//! ```text
//! cargo run -p sastrakit-scraper --example public -- [alerts|news|calendar|curriculum|faculty|all]
//! ```
//!
//! `alerts` = Academic Updates, `news` = News / Events. Defaults to `all`.
//! The mess menu is not on the public site, so there is no section for it.

use std::process::ExitCode;

use domain::{Announcement, AnnouncementKind, CalendarEntry, CurriculumProgram, FacultyMember};
use sastrakit_scraper::public::{announcements, calendar, curriculum, faculty, public_client};

const SECTIONS: [&str; 6] = ["alerts", "news", "calendar", "curriculum", "faculty", "all"];

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let section = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    if !SECTIONS.contains(&section.as_str()) {
        eprintln!(
            "usage: cargo run -p sastrakit-scraper --example public -- [{}]",
            SECTIONS.join("|")
        );
        return ExitCode::from(2);
    }
    let all = section == "all";
    let client = public_client();
    let mut failed = false;

    if all || section == "alerts" {
        let res =
            announcements::fetch_announcements(&client, AnnouncementKind::AcademicUpdate).await;
        failed |= report("Academic Updates", res, print_announcements);
    }
    if all || section == "news" {
        let res = announcements::fetch_announcements(&client, AnnouncementKind::NewsEvent).await;
        failed |= report("News / Events", res, print_announcements);
    }
    if all || section == "calendar" {
        let res = calendar::fetch_calendar(&client).await;
        failed |= report("Academic Calendar", res, print_calendar);
    }
    if all || section == "curriculum" {
        let res = curriculum::fetch_curriculum(&client).await;
        failed |= report("Curriculum & Syllabus", res, print_curriculum);
    }
    if all || section == "faculty" {
        let res = faculty::fetch_all_faculty(&client).await;
        failed |= report("Faculty Directory", res, print_faculty);
    }

    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Print a section; returns `true` on error.
fn report<T>(name: &str, res: Result<Vec<T>, domain::DomainError>, print: fn(&[T])) -> bool {
    match res {
        Ok(items) => {
            println!("\n== {name} ({} items) ==", items.len());
            print(&items);
            false
        }
        Err(e) => {
            println!("\n== {name}: ERROR ==\n{e}");
            true
        }
    }
}

fn opt(v: Option<&str>) -> &str {
    v.unwrap_or("-")
}

fn print_announcements(items: &[Announcement]) {
    println!("{:<10}  {:<23}  TITLE / URL", "PUBLISHED", "EVENT");
    for a in items {
        let event = match (&a.event_start, &a.event_end) {
            (Some(s), Some(e)) if s == e => s.clone(),
            (Some(s), Some(e)) => format!("{s}..{}", &e[5..]),
            _ => "-".into(),
        };
        println!(
            "{:<10}  {:<23}  {}\n{:<36}{}",
            opt(a.published.as_deref()),
            event,
            a.title,
            "",
            a.url
        );
    }
}

fn print_calendar(items: &[CalendarEntry]) {
    println!("{:<8}  {:<28}  PDF", "YEAR", "TITLE");
    for c in items {
        println!(
            "{:<8}  {:<28}  {}",
            opt(c.academic_year.as_deref()),
            c.title,
            c.pdf_url
        );
    }
}

fn print_curriculum(items: &[CurriculumProgram]) {
    let mut last = (String::new(), String::new());
    for p in items {
        if (p.campus.as_str(), p.category.as_str()) != (last.0.as_str(), last.1.as_str()) {
            println!("\n[{}] {}", p.campus, p.category);
            last = (p.campus.clone(), p.category.clone());
        }
        println!(
            "  {:<9} {:<8} {:<60} {}",
            opt(p.school_code.as_deref()),
            opt(p.batch.as_deref()),
            truncate(&p.title, 60),
            p.index_url
        );
    }
}

fn print_faculty(items: &[FacultyMember]) {
    let mut school = "";
    for f in items {
        if f.school != school {
            school = &f.school;
            let n = items.iter().filter(|m| m.school == school).count();
            println!("\n[{school}] {n} members");
            println!(
                "  {:<7} {:<32} {:<26} {:<8} {:<34} ORCID",
                "ID", "NAME", "DESIGNATION", "DEPT", "EMAIL"
            );
        }
        println!(
            "  {:<7} {:<32} {:<26} {:<8} {:<34} {}",
            f.id,
            truncate(&f.name, 32),
            truncate(&f.designation, 26),
            truncate(&f.department, 8),
            opt(f.email.as_deref()),
            opt(f.orcid_url.as_deref()),
        );
        if !f.qualifications.is_empty() || !f.areas_of_interest.is_empty() {
            println!(
                "          quals: {} | interests: {}",
                f.qualifications.join("; "),
                truncate(&f.areas_of_interest.join("; "), 80)
            );
        }
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
