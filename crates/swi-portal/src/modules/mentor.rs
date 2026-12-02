//! "MENTOR DETAILS": the student's faculty mentor. Resource **41 on the parent portal**,
//! resource **43 on the student portal** (the other id renders the dispatcher's empty state or
//! "contact admin office" on each portal), so there is one [`Page`] per portal:
//! [`MentorParent`] and [`MentorStudent`]; [`fetch`] picks by [`PortalClient::kind`].
//!
//! Structure: one label/value table under a `MENTOR DETAILS` caption: `Name`, `Designation`,
//! `School`. The student portal prefixes the name with the staff code
//! (`C1234 - Surname, Initials`); the parent portal shows the name only.
//!
//! Only the mentor's **work** details are kept (it is faculty information). Should the portal
//! add contact rows, `Email` / `Phone` / `Mobile` are read too; nothing about the student is.

use crate::{
    engine,
    modules::{empty_state, tables, Page, PageId},
    parse, PortalClient, PortalKind,
};
use swi_core::{FetchResult, Result, Session};

/// The mentor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Mentor {
    /// Staff code (`C1234`), student portal only.
    pub faculty_code: Option<String>,
    /// Name as shown (`Surname, Initials`).
    pub name: String,
    /// Designation (`Assistant Professor - III`).
    pub designation: Option<String>,
    /// School / department.
    pub school: Option<String>,
    /// Work e-mail, if the portal shows one.
    pub email: Option<String>,
    /// Work phone, if the portal shows one.
    pub phone: Option<String>,
}

/// Resource 41 (parent portal). See the [module docs](self).
pub struct MentorParent;

impl Page for MentorParent {
    const ID: PageId = PageId::MentorParent;
    type Output = Mentor;

    fn parse(html: &str) -> FetchResult<Mentor> {
        engine::from_result(parse_mentor(Self::ID.name(), html))
    }
}

/// Resource 43 (student portal). See the [module docs](self).
pub struct MentorStudent;

impl Page for MentorStudent {
    const ID: PageId = PageId::MentorStudent;
    type Output = Mentor;

    fn parse(html: &str) -> FetchResult<Mentor> {
        engine::from_result(parse_mentor(Self::ID.name(), html))
    }
}

fn parse_mentor(page: &str, html: &str) -> Result<FetchResult<Mentor>> {
    let doc = parse::document(html);
    if let Err(e) = engine::require_markers(page, html, &["MENTOR DETAILS"]) {
        return if empty_state::is_no_records(&doc) {
            Ok(FetchResult::Empty)
        } else {
            Err(e)
        };
    }
    let table = parse::select_all(&doc, "table").into_iter().find(|t| {
        parse::table_rows(*t)
            .first()
            .is_some_and(|r| r.iter().any(|c| c.eq_ignore_ascii_case("MENTOR DETAILS")))
    });
    let Some(table) = table else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(page, "MENTOR DETAILS table"));
    };
    let (mut code, mut name, mut designation, mut school, mut email, mut phone) =
        (None, None, None, None, None, None);
    for row in parse::table_rows(table) {
        let [label, value, ..] = row.as_slice() else {
            continue;
        };
        match label
            .trim_end_matches(['.', ':'])
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "name" => (code, name) = tables::split_staff(value),
            "designation" => designation = parse::non_blank(value),
            "school" | "department" => school = parse::non_blank(value),
            "email" | "e-mail" | "email id" => email = parse::non_blank(value),
            "phone" | "mobile" | "phone no" | "mobile no" => phone = parse::non_blank(value),
            _ => {}
        }
    }
    Ok(match name {
        Some(name) => FetchResult::Fresh(Mentor {
            faculty_code: code,
            name,
            designation,
            school,
            email,
            phone,
        }),
        // Caption without a name row: no mentor assigned.
        None => FetchResult::Empty,
    })
}

/// Pure parser (offline / tests); both portals share the layout.
pub fn parse(html: &str) -> FetchResult<Mentor> {
    MentorStudent::parse(html)
}

/// Fetch and parse the portal's own mentor page (41 on the parent portal, 43 on the student
/// portal).
pub async fn fetch(client: &PortalClient, session: &Session) -> Result<FetchResult<Mentor>> {
    match client.kind() {
        PortalKind::Parent => client.fetch::<MentorParent>(session).await,
        PortalKind::Student => client.fetch::<MentorStudent>(session).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    fn page(name: &str) -> String {
        format!(
            r#"<!-- leaked <% jsp %> --><br><table>
            <tr><td class="ui-widget-header" colspan="2">MENTOR DETAILS</td></tr>
            <tr><td>Name</td><td>{name}</td></tr>
            <tr><td>Designation</td><td>Assistant Professor - II</td></tr>
            <tr><td>School</td><td>School of Samples</td></tr></table>"#
        )
    }

    #[test]
    fn student_portal_has_staff_code() {
        let FetchResult::Fresh(m) = MentorStudent::parse(&page("C9001 - Teacher, A")) else {
            panic!("expected mentor")
        };
        assert_eq!(m.faculty_code.as_deref(), Some("C9001"));
        assert_eq!(m.name, "Teacher, A");
        assert_eq!(m.designation.as_deref(), Some("Assistant Professor - II"));
        assert_eq!(m.school.as_deref(), Some("School of Samples"));
        assert_eq!(m.email, None);
    }

    #[test]
    fn parent_portal_has_name_only() {
        let FetchResult::Fresh(m) = MentorParent::parse(&page("Teacher, A")) else {
            panic!("expected mentor")
        };
        assert_eq!(m.faculty_code, None);
        assert_eq!(m.name, "Teacher, A");
    }

    #[test]
    fn other_portals_id_is_empty_or_layout_changed() {
        let none =
            r"<table><tr><td><table><tr><td>No Record(s) Found</td></tr></table></td></tr></table>";
        assert_eq!(MentorStudent::parse(none), FetchResult::Empty);
        assert!(matches!(
            MentorParent::parse("Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
