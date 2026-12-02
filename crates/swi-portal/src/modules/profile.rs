//! Student profile: the "Your Info" / "Wards Info" panel of `usermanager/home.jsp` and the
//! "GENERAL PROFILE" page (resource 1).
//!
//! **Privacy:** resource 1 also shows the date of birth (the parent portal's password), the
//! father's name and gender. Those rows are deliberately **not parsed**; nothing here ever
//! emits them.
//!
//! * [`Home`]: the side panel of the landing page. Student portal title "Your Info", parent
//!   portal "Wards Info"; same `ul.leftnavlinks01` list on both: register no, name, programme,
//!   institution, `"<roman> Semester"`.
//! * [`GeneralProfile`]: label/value table under a `GENERAL PROFILE` header cell, a photo
//!   (`div#divImage img`) and two gauges (`#divAttendance`, `#divAcademic` with
//!   `data-text="<cgpa> CGPA"`).

use crate::{
    engine,
    modules::{Page, PageId},
    parse, PortalClient,
};
use swi_core::{FetchResult, Raw, Result, Session};

/// Side panel of the home page.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HomeInfo {
    /// Register number.
    pub reg_no: String,
    /// Name as shown.
    pub name: Option<String>,
    /// Programme, e.g. `B.Tech.Computer Science & Engineering (...)`.
    pub programme: Option<String>,
    /// Institution / campus line (e.g. `SASTRA`).
    pub institution: Option<String>,
    /// Current semester; raw text such as `V Semester`.
    pub semester: Option<Raw<u8>>,
}

/// The home page side panel. See the [module docs](self).
pub struct Home;

impl Page for Home {
    const ID: PageId = PageId::Home;
    type Output = HomeInfo;

    fn parse(html: &str) -> FetchResult<HomeInfo> {
        engine::from_result(parse_home(html))
    }
}

fn parse_home(html: &str) -> Result<FetchResult<HomeInfo>> {
    let name = Home::ID.name();
    engine::require_markers(name, html, &["leftnavlinks01", "Info"])?;
    let doc = parse::document(html);
    // The info panel: a `paneltitle0N` whose text ends in "Info" ("Your Info" / "Wards Info").
    let items: Vec<String> = parse::select_all(&doc, "div[class^=paneltitle]")
        .into_iter()
        .filter(|t| {
            parse::element_text(*t)
                .to_ascii_lowercase()
                .ends_with("info")
        })
        .find_map(|title| {
            let panel = title.parent().and_then(parse::Element::wrap)?;
            let ul = parse::select_in(panel, "ul.leftnavlinks01")?;
            Some(
                ul.children()
                    .filter_map(parse::Element::wrap)
                    .filter(|li| li.value().name() == "li")
                    .map(parse::element_text)
                    .collect(),
            )
        })
        .ok_or_else(|| engine::layout_changed(name, "info panel (ul.leftnavlinks01)"))?;

    let reg_at = items
        .iter()
        .position(|t| looks_like_reg_no(t))
        .ok_or_else(|| engine::layout_changed(name, "register number item"))?;
    let semester = items
        .iter()
        .find(|t| t.to_ascii_lowercase().ends_with("semester"))
        .and_then(|t| parse_semester(t).map(|v| Raw::new(t.clone(), v)));
    let after = |n: usize| {
        items
            .get(reg_at + n)
            .filter(|t| !t.to_ascii_lowercase().ends_with("semester"))
            .and_then(|t| parse::non_blank(t))
    };
    Ok(FetchResult::Fresh(HomeInfo {
        reg_no: items[reg_at].clone(),
        name: after(1),
        programme: after(2),
        institution: after(3),
        semester,
    }))
}

fn looks_like_reg_no(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 20
        && text.chars().all(|c| c.is_ascii_alphanumeric())
        && text.chars().filter(char::is_ascii_digit).count() >= 6
}

/// `V Semester`, `Semester 5`, `5`, `VIII SEM` → the number (1..=12).
pub fn parse_semester(text: &str) -> Option<u8> {
    let t = parse::normalize_text(text).to_ascii_uppercase();
    let word = t
        .split_whitespace()
        .find(|w| !w.starts_with("SEM"))
        .unwrap_or_default();
    let n = word.parse::<u8>().ok().or_else(|| roman(word))?;
    (1..=12).contains(&n).then_some(n)
}

fn roman(word: &str) -> Option<u8> {
    const NUMERALS: [&str; 12] = [
        "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII",
    ];
    NUMERALS
        .iter()
        .position(|n| *n == word)
        .and_then(|i| u8::try_from(i + 1).ok())
}

/// The "GENERAL PROFILE" page (resource 1), sensitive rows omitted.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct GeneralProfileInfo {
    /// Name as shown.
    pub name: Option<String>,
    /// Register number.
    pub reg_no: Option<String>,
    /// Photo path relative to the portal base (`resource/Image/<id>.jpg`); needs the session to
    /// download.
    pub photo_path: Option<String>,
    /// Attendance gauge (`data-percent`), percent.
    pub attendance_percent: Option<Raw<f64>>,
    /// CGPA from the academic-performance gauge (`data-text="8.1 CGPA"`).
    pub cgpa: Option<Raw<f64>>,
}

/// Resource 1. See the [module docs](self).
pub struct GeneralProfile;

impl Page for GeneralProfile {
    const ID: PageId = PageId::GeneralProfile;
    type Output = GeneralProfileInfo;

    fn parse(html: &str) -> FetchResult<GeneralProfileInfo> {
        engine::from_result(parse_general(html))
    }
}

fn parse_general(html: &str) -> Result<FetchResult<GeneralProfileInfo>> {
    let page = GeneralProfile::ID.name();
    engine::require_markers(page, html, &["GENERAL PROFILE", "Register No"])?;
    let doc = parse::document(html);
    let table = parse::select_all(&doc, "table")
        .into_iter()
        .find(|t| {
            parse::table_rows(*t)
                .first()
                .is_some_and(|r| r.iter().any(|c| c.eq_ignore_ascii_case("GENERAL PROFILE")))
        })
        .ok_or_else(|| engine::layout_changed(page, "GENERAL PROFILE table"))?;
    // Only the labels we keep are looked up; DOB / parent / gender rows are never read.
    let mut name = None;
    let mut reg_no = None;
    for row in parse::table_rows(table) {
        let [label, value, ..] = row.as_slice() else {
            continue;
        };
        match label
            .trim_end_matches(['.', ':'])
            .to_ascii_lowercase()
            .as_str()
        {
            "name" => name = parse::non_blank(value),
            "register no" | "reg. no" | "register number" => reg_no = parse::non_blank(value),
            _ => {}
        }
    }
    if reg_no.is_none() {
        return Err(engine::layout_changed(page, "Register No. row"));
    }
    let photo_path = parse::select_first(&doc, "#divImage img")
        .and_then(|img| img.value().attr("src"))
        .and_then(parse::non_blank)
        .map(|src| src.trim_start_matches("../").to_owned());
    let attendance_percent = parse::select_first(&doc, "#divAttendance")
        .and_then(|g| g.value().attr("data-percent"))
        .and_then(|v| parse::parse_number(v).map(|n| Raw::new(v.trim(), n)));
    let cgpa = parse::select_first(&doc, "#divAcademic")
        .and_then(|g| g.value().attr("data-text"))
        .and_then(|v| {
            let number = v.to_ascii_uppercase().replace("CGPA", "");
            parse::parse_number(&number).map(|n| Raw::new(v.trim(), n))
        });
    Ok(FetchResult::Fresh(GeneralProfileInfo {
        name,
        reg_no,
        photo_path,
        attendance_percent,
        cgpa,
    }))
}

/// Pure parser of the home page panel (offline / tests).
pub fn parse_home_page(html: &str) -> FetchResult<HomeInfo> {
    Home::parse(html)
}

/// Pure parser of resource 1 (offline / tests).
pub fn parse(html: &str) -> FetchResult<GeneralProfileInfo> {
    GeneralProfile::parse(html)
}

/// Fetch and parse the home page panel through the engine.
pub async fn fetch_home(client: &PortalClient, session: &Session) -> Result<FetchResult<HomeInfo>> {
    client.fetch::<Home>(session).await
}

/// Fetch and parse resource 1 through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<GeneralProfileInfo>> {
    client.fetch::<GeneralProfile>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const HOME: &str = r#"<html><body><form id="frmStudentMain">
      <div class="spacer02"><div class="paneltitle01">Your Info</div>
        <div class="navcenter01"><ul class="leftnavlinks01">
          <li> 100200300 </li><li> Test Student </li>
          <li> B.Tech.Example Engineering (Sample) </li><li> CAMPUS</li><li> V Semester</li>
        </ul></div></div>
      <div class="spacer02"><div class="paneltitle01">Other Services</div>
        <div class="navcenter01"><ul class="leftnavlinks01"><li>Email : x</li></ul></div></div>
    </form></body></html>"#;

    #[test]
    fn parses_home_panel() {
        let FetchResult::Fresh(info) = Home::parse(HOME) else {
            panic!("expected data")
        };
        assert_eq!(info.reg_no, "100200300");
        assert_eq!(info.name.as_deref(), Some("Test Student"));
        assert_eq!(
            info.programme.as_deref(),
            Some("B.Tech.Example Engineering (Sample)")
        );
        assert_eq!(info.institution.as_deref(), Some("CAMPUS"));
        assert_eq!(info.semester, Some(Raw::new("V Semester", 5)));
    }

    #[test]
    fn parent_home_uses_wards_info() {
        let html = HOME
            .replace("Your Info", "Wards Info")
            .replace("paneltitle01", "paneltitle02");
        assert!(matches!(Home::parse(&html), FetchResult::Fresh(_)));
    }

    #[test]
    fn home_without_panel_is_layout_changed() {
        assert!(matches!(
            Home::parse("<html><body>Info</body></html>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }

    #[test]
    fn semesters() {
        assert_eq!(parse_semester("V Semester"), Some(5));
        assert_eq!(parse_semester("XII Semester"), Some(12));
        assert_eq!(parse_semester("Semester 3"), Some(3));
        assert_eq!(parse_semester("XIII Semester"), None);
    }

    const GENERAL: &str = r#"<br><table><tr><td class="ui-widget-header" colspan="3">GENERAL PROFILE</td></tr>
      <tr><td>Name</td><td>  Test Student </td></tr>
      <tr><td>Register No.</td><td> 100200300 </td></tr>
      <tr><td>Date of Birth</td><td> 01-01-2000</td></tr>
      <tr><td>Father Name</td><td> Parent Name </td></tr>
    </table>
    <table><tr><td><div id="divImage"><img src="../resource/Image/S1.jpg"></div></td></tr></table>
    <div class="GaugeMeter" id="divAttendance" data-percent="80" data-text="null"></div>
    <div class="GaugeMeter" id="divAcademic" data-percent="75" data-text="7.5000 CGPA"></div>"#;

    #[test]
    fn parses_general_profile_without_sensitive_rows() {
        let FetchResult::Fresh(p) = GeneralProfile::parse(GENERAL) else {
            panic!("expected data")
        };
        assert_eq!(p.name.as_deref(), Some("Test Student"));
        assert_eq!(p.reg_no.as_deref(), Some("100200300"));
        assert_eq!(p.photo_path.as_deref(), Some("resource/Image/S1.jpg"));
        assert_eq!(p.attendance_percent.map(|r| r.value), Some(80.0));
        assert_eq!(p.cgpa, Some(Raw::new("7.5000 CGPA", 7.5)));
        let json = serde_json::to_string(&GeneralProfile::parse(GENERAL)).unwrap();
        assert!(!json.contains("2000"), "DOB must never be emitted");
        assert!(
            !json.contains("Parent Name"),
            "parent name must never be emitted"
        );
    }

    #[test]
    fn general_profile_needs_its_markers() {
        assert!(matches!(
            GeneralProfile::parse("<p>Dear , Please contact admin office!</p>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
