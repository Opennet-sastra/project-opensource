//! Student profile (`resource/dashboard.jsp`, the page behind the sidebar's "Profile").
//!
//! `usermanager/home.jsp` is only a shell: the profile body is loaded into it by the page's
//! own JavaScript from this endpoint.

use crate::parse::{clean, first_text, parse_number, parse_roman, selector};
use crate::Page;
use html_scraper::Html;
use swi_core::{Error, FetchResult, Raw, Result};

/// Portal path of the profile page.
pub const PATH: &str = "resource/dashboard.jsp";

/// Markers that prove the page layout is intact.
const MARKERS: &[&str] = &["profile-text-bold", "Register No."];

/// The logged-in student's profile.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Profile {
    /// Student name as shown by the portal.
    pub name: String,
    /// Register number.
    pub register_no: String,
    /// Full programme line exactly as shown, e.g. `B.Tech.Computer Science & Engineering (...)`.
    pub programme: String,
    /// Specialization: the trailing parenthesised part of the programme line, if any.
    pub specialization: Option<String>,
    /// Current semester number with the portal's own text (`V Semester`).
    pub semester: Raw<u8>,
    /// Absolute URL of the profile photo. Needs the session cookie to download.
    pub photo_url: Option<String>,
    /// CGPA shown on the dashboard gauge, if present (full detail lives in Credits/Marks).
    pub cgpa: Option<Raw<f64>>,
}

/// Parse a validated profile page.
pub fn parse(page: &Page) -> FetchResult<Profile> {
    match parse_inner(page) {
        Ok(profile) => FetchResult::Fresh(profile),
        Err(e) => FetchResult::failed(e),
    }
}

fn layout(page: &Page, detail: &str) -> Error {
    Error::LayoutChanged {
        page: page.path.clone(),
        detail: detail.to_owned(),
    }
}

fn parse_inner(page: &Page) -> Result<Profile> {
    page.require_markers(MARKERS)?;
    let doc = Html::parse_document(&page.html);

    let name = first_text(&doc, ".profile-text-bold")
        .filter(|n| !n.is_empty())
        .ok_or_else(|| layout(page, "student name is empty"))?;

    let line_selector = selector(".profile-text");
    let mut lines = doc.select(&line_selector).map(crate::parse::text_of);
    let register_line = lines
        .next()
        .ok_or_else(|| layout(page, "register number line missing"))?;
    let register_no = register_line
        .strip_prefix("Register No.")
        .map(clean)
        .filter(|r| !r.is_empty())
        .ok_or_else(|| layout(page, "register number line has unexpected text"))?;
    let programme = lines
        .next()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| layout(page, "programme line missing"))?;
    let semester_text = lines
        .next()
        .ok_or_else(|| layout(page, "semester line missing"))?;
    let semester = semester_text
        .strip_suffix("Semester")
        .and_then(parse_roman)
        .map(|n| Raw::new(semester_text.clone(), n))
        .ok_or_else(|| layout(page, "semester line has unexpected text"))?;

    let photo_url = doc
        .select(&selector("img[src*='SImage']"))
        .next()
        .and_then(|img| img.value().attr("src"))
        .and_then(|src| absolute(page, src));

    let cgpa = doc
        .select(&selector("#divAcademic"))
        .next()
        .and_then(|g| g.value().attr("data-text"))
        .and_then(|t| {
            let t = clean(t);
            let number = t.strip_suffix("CGPA")?.trim();
            parse_number(number).map(|v| Raw::new(t.clone(), v))
        });

    Ok(Profile {
        name,
        register_no,
        specialization: specialization(&programme),
        programme,
        semester,
        photo_url,
        cgpa,
    })
}

/// The last `( ... )` group of a programme line.
fn specialization(programme: &str) -> Option<String> {
    let inner = programme.trim_end().strip_suffix(')')?;
    let open = inner.rfind('(')?;
    let text = clean(&inner[open + 1..]);
    (!text.is_empty()).then_some(text)
}

fn absolute(page: &Page, src: &str) -> Option<String> {
    let base = reqwest::Url::parse(crate::http::BASE_URL)
        .ok()?
        .join(&page.path)
        .ok()?;
    let url = base.join(src).ok()?;
    (url.host_str() == Some(crate::http::HOST)).then(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sanitized fixture: same structure as the live page, invented values.
    const FIXTURE: &str = r#"<div class="row"><div class="column">
        <div align="center"><img alt="Photo not found" src="../resource/SImage/abc123.jpg?rn=1" style="width:150px"></div>
        <div class="profile-text-bold">Test Student</div>
        <div class="profile-text">Register No.&nbsp;100000001     </div>
        <div class="profile-text">B.Tech.Computer Science &amp; Engineering (Artificial Intelligence &amp; Data Science)</div>
        <div class="profile-text">V Semester</div></div>
        <div class="column"><div class="GaugeMeter" id="divAcademic" data-percent="86" data-text="8.5000 CGPA"></div></div></div>"#;

    fn page(html: &str) -> Page {
        Page {
            path: PATH.into(),
            html: html.into(),
        }
    }

    #[test]
    fn parses_fixture() {
        let FetchResult::Fresh(p) = parse(&page(FIXTURE)) else {
            panic!("expected fresh");
        };
        assert_eq!(p.name, "Test Student");
        assert_eq!(p.register_no, "100000001");
        assert_eq!(
            p.programme,
            "B.Tech.Computer Science & Engineering (Artificial Intelligence & Data Science)"
        );
        assert_eq!(
            p.specialization.as_deref(),
            Some("Artificial Intelligence & Data Science")
        );
        assert_eq!(p.semester.value, 5);
        assert_eq!(p.semester.raw, "V Semester");
        assert_eq!(
            p.photo_url.as_deref(),
            Some("https://webstream.sastra.edu/sastrapwi/resource/SImage/abc123.jpg?rn=1")
        );
        assert_eq!(p.cgpa.map(|c| c.value), Some(8.5));
    }

    #[test]
    fn missing_optional_parts_are_none() {
        let html = FIXTURE
            .replace("(Artificial Intelligence &amp; Data Science)", "")
            .replace("<img alt=\"Photo not found\" src=\"../resource/SImage/abc123.jpg?rn=1\" style=\"width:150px\">", "")
            .replace("8.5000 CGPA", "null");
        let FetchResult::Fresh(p) = parse(&page(&html)) else {
            panic!("expected fresh");
        };
        assert_eq!(p.specialization, None);
        assert_eq!(p.photo_url, None);
        assert_eq!(p.cgpa, None);
    }

    #[test]
    fn changed_layout_is_an_error_not_empty() {
        let r = parse(&page("<html><body>Maintenance</body></html>"));
        assert!(matches!(r.error(), Some(Error::LayoutChanged { .. })));
        let r = parse(&page(&FIXTURE.replace("V Semester", "Fifth")));
        assert!(matches!(r.error(), Some(Error::LayoutChanged { .. })));
    }

    #[test]
    fn foreign_photo_host_is_dropped() {
        let html = FIXTURE.replace(
            "../resource/SImage/abc123.jpg",
            "https://evil.example/SImage/x.jpg",
        );
        let FetchResult::Fresh(p) = parse(&page(&html)) else {
            panic!("expected fresh");
        };
        assert_eq!(p.photo_url, None);
    }
}
