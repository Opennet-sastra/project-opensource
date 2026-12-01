//! Faculty directory across all SASTRA schools.
//!
//! **Index** — `https://www.sastra.edu/academics/faculty.html` lists one link
//! per school (`.schoolcontent a`), e.g. `…/staffprofiles/schools/soc.php`.
//!
//! **School page** — every faculty member is a `div.faculty-card` (photo, name,
//! role, email) followed by a CSS-only modal (`div.modal`, keyed by the staff
//! code in `label.modal__bg[for="modal-<ID>"]`) that holds the full profile:
//! designation, department, qualifications, areas of interest and ORCID. There
//! are no per-person pages, so one request per school yields everything.

use std::collections::HashMap;

use html_scraper::{ElementRef, Html};
use reqwest::Client;

use domain::{DomainError, FacultyMember, FacultySchool};

use super::{absolute_url, clean_text, element_text, fetch_page, sel};

pub const FACULTY_INDEX: &str = "https://www.sastra.edu/academics/faculty.html";

/// Fetch the list of schools from the faculty index page.
pub async fn fetch_faculty_schools(client: &Client) -> Result<Vec<FacultySchool>, DomainError> {
    let html = fetch_page(client, FACULTY_INDEX).await?;
    parse_faculty_index(&html)
}

/// Fetch every faculty member of one school.
pub async fn fetch_school_faculty(
    client: &Client,
    school: &FacultySchool,
) -> Result<Vec<FacultyMember>, DomainError> {
    let html = fetch_page(client, &school.url).await?;
    parse_school_faculty(&html, &school.url, &school.name)
}

/// Fetch the full directory (all schools). A school that fails is logged and
/// skipped; the call only fails if the index itself cannot be read.
pub async fn fetch_all_faculty(client: &Client) -> Result<Vec<FacultyMember>, DomainError> {
    let schools = fetch_faculty_schools(client).await?;
    let mut all = Vec::new();
    for school in &schools {
        match fetch_school_faculty(client, school).await {
            Ok(members) => all.extend(members),
            Err(e) => log::warn!("faculty for {}: {e}", school.name),
        }
    }
    Ok(all)
}

/// Parse the faculty index into the list of schools.
pub fn parse_faculty_index(html: &str) -> Result<Vec<FacultySchool>, DomainError> {
    let document = Html::parse_document(html);
    let mut schools: Vec<FacultySchool> = Vec::new();

    for link in document.select(&sel("a[href]")) {
        let Some(href) = link.value().attr("href") else {
            continue;
        };
        if !href.contains("staffprofiles/schools/") {
            continue;
        }
        let Some(url) = absolute_url(FACULTY_INDEX, href) else {
            continue;
        };
        let name = element_text(&link);
        if name.is_empty() || schools.iter().any(|s| s.url == url) {
            continue;
        }
        schools.push(FacultySchool { name, url });
    }

    if schools.is_empty() {
        return Err(DomainError::Parse(
            "faculty index: no staffprofiles/schools links (layout changed?)".into(),
        ));
    }
    Ok(schools)
}

/// Parse a school staff-profile page.
///
/// `school_url` resolves relative photo links; `school_name` is used when a
/// profile does not state its school.
pub fn parse_school_faculty(
    html: &str,
    school_url: &str,
    school_name: &str,
) -> Result<Vec<FacultyMember>, DomainError> {
    let document = Html::parse_document(html);
    if document.select(&sel(".stafftab")).next().is_none() {
        return Err(DomainError::Parse(format!(
            "faculty page {school_url}: `.stafftab` not found (layout changed?)"
        )));
    }

    let modals = index_modals(&document);
    let mut members = Vec::new();

    for card in document.select(&sel("div.faculty-card")) {
        let Some(id) = card
            .select(&sel("label.btn-view[for]"))
            .next()
            .and_then(|l| l.value().attr("for"))
            .and_then(|f| f.strip_prefix("modal-"))
            .map(str::to_string)
        else {
            continue;
        };
        let name = first_text(card, ".faculty-name").unwrap_or_default();
        if name.is_empty() {
            continue;
        }

        let photo_url = card
            .select(&sel("img.faculty-img[src]"))
            .next()
            .and_then(|img| img.value().attr("src"))
            .and_then(|src| absolute_url(school_url, src));
        let email = card
            .select(&sel(".email-text"))
            .next()
            .and_then(|e| rebuild_email(&e));

        let mut member = FacultyMember {
            id: id.clone(),
            name,
            designation: first_text(card, ".faculty-role").unwrap_or_default(),
            department: String::new(),
            school: school_name.to_string(),
            email,
            photo_url,
            qualifications: Vec::new(),
            areas_of_interest: Vec::new(),
            orcid_url: None,
            source_url: school_url.to_string(),
        };
        if let Some(modal) = modals.get(id.as_str()) {
            fill_from_modal(&mut member, *modal);
        }
        members.push(member);
    }
    Ok(members)
}

/// Map staff code → its modal element.
fn index_modals(document: &Html) -> HashMap<&str, ElementRef<'_>> {
    let bg_sel = sel("label.modal__bg[for]");
    document
        .select(&sel("div.modal"))
        .filter_map(|modal| {
            let id = modal
                .select(&bg_sel)
                .next()?
                .value()
                .attr("for")?
                .strip_prefix("modal-")?;
            Some((id, modal))
        })
        .collect()
}

fn fill_from_modal(member: &mut FacultyMember, modal: ElementRef<'_>) {
    if let Some(school) = first_text(modal, ".modal-school") {
        member.school = school;
    }
    let label_sel = sel(".label");
    let value_sel = sel(".value");
    for item in modal.select(&sel(".detail-item")) {
        let (Some(label), Some(value)) = (
            item.select(&label_sel).next(),
            item.select(&value_sel).next(),
        ) else {
            continue;
        };
        let label = element_text(&label).to_ascii_lowercase();
        if label.contains("designation") {
            let text = element_text(&value);
            if !text.is_empty() {
                member.designation = text;
            }
        } else if label.contains("department") {
            member.department = element_text(&value);
        } else if label.contains("qualification") {
            member.qualifications = texts(value, ".qual-line");
        } else if label.contains("interest") {
            member.areas_of_interest = texts(value, ".tag");
        } else if label.contains("orcid") {
            member.orcid_url = value
                .select(&sel("a.orcid-badge[href]"))
                .next()
                .and_then(|a| a.value().attr("href"))
                .map(str::trim)
                .filter(|h| h.starts_with("http"))
                .map(str::to_string);
        }
    }
}

/// The site renders `@` as `<img alt="mailat">` to deter harvesting.
fn rebuild_email(el: &ElementRef<'_>) -> Option<String> {
    let mut out = String::new();
    for node in el.descendants() {
        if let Some(text) = node.value().as_text() {
            out.push_str(text);
        } else if let Some(elem) = node.value().as_element() {
            if elem.name() == "img" {
                out.push('@');
            }
        }
    }
    let email: String = out.split_whitespace().collect();
    (email.len() > 3
        && email.matches('@').count() == 1
        && !email.starts_with('@')
        && !email.ends_with('@'))
    .then_some(email)
}

fn first_text(root: ElementRef<'_>, css: &str) -> Option<String> {
    root.select(&sel(css))
        .next()
        .map(|e| element_text(&e))
        .filter(|t| !t.is_empty())
}

fn texts(root: ElementRef<'_>, css: &str) -> Vec<String> {
    root.select(&sel(css))
        .map(|e| clean_text(&e.text().collect::<String>()))
        .filter(|t| !t.is_empty())
        .collect()
}
