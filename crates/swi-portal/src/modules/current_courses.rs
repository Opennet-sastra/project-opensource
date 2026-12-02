//! "COURSES (CURRENT SEMESTER)" (resource 40): the current semester's courses, each with its
//! faculty and Google Classroom (GCR) code. Seen identical on both portals.
//!
//! Structure: two tables.
//!
//! 1. Header cell `COURSES (CURRENT SEMESTER)`, column headers `Code | Description | Sem. |
//!    Syllabus`, one row per course; the syllabus cell links to `../attachment/<id>`. There is
//!    **no** credit column (credits come from resource 4).
//! 2. Header cell `GCR Code`, column headers `Code | Description | Faculty | GCR Code`. The
//!    faculty cell reads `<staff code> - <Surname, Initials>` (`C1234 - Name, A`); the GCR cell
//!    is often blank.
//!
//! The second table is joined to the first by course code. It is optional: a page with only the
//! first table still parses (faculty/GCR `None`). Empty state: the dispatcher's
//! `No Record(s) Found`.

use crate::{
    engine,
    modules::{
        empty_state,
        tables::{self, cell},
        Page, PageId,
    },
    parse, PortalClient,
};
use swi_core::{FetchResult, Raw, Result, Session};

/// One current-semester course.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CurrentCourse {
    /// Exact portal code (`CSE302`, `CSE405R02`).
    pub code: String,
    /// Code without the revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// Semester the course is registered in.
    pub semester: Option<Raw<u32>>,
    /// Syllabus attachment path relative to the portal base (`attachment/<id>`).
    pub syllabus_path: Option<String>,
    /// Faculty staff code (`C1234`) from the GCR table.
    pub faculty_code: Option<String>,
    /// Faculty name as shown (`Surname, Initials`).
    pub faculty_name: Option<String>,
    /// Google Classroom code (often blank on the portal).
    pub gcr_code: Option<String>,
}

const COURSE_HEADERS: &[&str] = &["Code", "Description", "Sem."];
const GCR_HEADERS: &[&str] = &["Code", "Faculty", "GCR Code"];

/// `(course code, faculty staff code, faculty name, GCR code)` from the GCR table.
type GcrRow = (String, Option<String>, Option<String>, Option<String>);

/// Resource 40. See the [module docs](self).
pub struct CurrentCourses;

impl Page for CurrentCourses {
    const ID: PageId = PageId::CurrentCourses;
    type Output = Vec<CurrentCourse>;

    fn parse(html: &str) -> FetchResult<Vec<CurrentCourse>> {
        engine::from_result(parse_current(html))
    }
}

fn parse_current(html: &str) -> Result<FetchResult<Vec<CurrentCourse>>> {
    let page = CurrentCourses::ID.name();
    let doc = parse::document(html);
    // The empty state may come without the page's caption, so it is accepted before the marker.
    if let Err(e) = engine::require_markers(page, html, &["CURRENT SEMESTER"]) {
        return if empty_state::is_no_records(&doc) {
            Ok(FetchResult::Empty)
        } else {
            Err(e)
        };
    }
    let Some(table) = tables::header_table(&doc, COURSE_HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(
            page,
            "current courses table headers",
        ));
    };
    let (code_i, title_i, sem_i) = (
        table.col("Code").unwrap_or(0),
        table.col("Description"),
        table.col("Sem.").unwrap_or(2),
    );
    let gcr = tables::header_table(&doc, GCR_HEADERS);
    let gcr_rows: Vec<GcrRow> = gcr.as_ref().map_or_else(Vec::new, |t| {
        let (c, f, g) = (
            t.col("Code").unwrap_or(0),
            t.col("Faculty"),
            t.col("GCR Code"),
        );
        t.rows
            .iter()
            .map(|r| {
                let (fc, fname) = f.map_or((None, None), |i| tables::split_staff(cell(r, i)));
                (
                    parse::course_code(cell(r, c)),
                    fc,
                    fname,
                    tables::opt_cell(r, g),
                )
            })
            .collect()
    });
    let links = attachment_links(&doc);
    let rows = table
        .rows
        .iter()
        .filter_map(|row| {
            let code = parse::course_code(cell(row, code_i));
            // Skip the second table's caption row and any stray non-course row.
            if code.is_empty() || row.len() < 3 {
                return None;
            }
            let g = gcr_rows.iter().find(|(c, ..)| *c == code);
            Some(CurrentCourse {
                base_code: parse::base_code(&code),
                title: tables::opt_cell(row, title_i),
                semester: tables::raw_u32(cell(row, sem_i)),
                syllabus_path: links
                    .iter()
                    .find(|(c, _)| *c == code)
                    .map(|(_, p)| p.clone()),
                faculty_code: g.and_then(|g| g.1.clone()),
                faculty_name: g.and_then(|g| g.2.clone()),
                gcr_code: g.and_then(|g| g.3.clone()),
                code,
            })
        })
        .collect();
    Ok(engine::rows_or_empty(rows))
}

/// `(course code of the row, attachment path)` for every row with an attachment link.
fn attachment_links(doc: &parse::Document) -> Vec<(String, String)> {
    parse::select_all(doc, "tr")
        .into_iter()
        .filter_map(|tr| {
            let a = parse::select_in(tr, "a[href*=attachment]")?;
            let href = a.value().attr("href")?.trim();
            let first = parse::select_in(tr, "td")?;
            Some((
                parse::course_code(&parse::element_text(first)),
                href.trim_start_matches("../").to_owned(),
            ))
        })
        .collect()
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<CurrentCourse>> {
    CurrentCourses::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<CurrentCourse>>> {
    client.fetch::<CurrentCourses>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const PAGE: &str = r#"<!-- <% leaked jsp "COURSES" %> -->
      <br><table>
      <tr><td class="ui-widget-header" colspan="4">COURSES (CURRENT SEMESTER)</td></tr>
      <TR class="ui-widget-header"><TD>Code</TD><TD>Description</TD><TD>Sem.</TD><TD>Syllabus</TD></TR>
      <TR><TD> ABC101 </TD><TD> SAMPLE COURSE ONE </TD><TD> 5 </TD>
          <TD><a href="../attachment/sup_1_2020" title="x">ABC101.pdf</a></TD></TR>
      <TR><TD> XYZ202R02 </TD><TD> SAMPLE LAB </TD><TD> 5 </TD><TD></TD></TR>
    </table>
    <table>
      <tr><td class="ui-widget-header" colspan="4">GCR Code</td></tr>
      <TR class="ui-widget-header"><TD>Code</TD><TD>Description</TD><TD>Faculty</TD><TD>GCR Code</TD></TR>
      <TR><TD>ABC101</TD><TD>SAMPLE COURSE ONE</TD><TD>C9001 - Teacher, A B</TD><TD> abc12xy </TD></TR>
      <TR><TD>XYZ202R02</TD><TD>SAMPLE LAB</TD><TD>Teacher Two</TD><TD></TD></TR>
    </table>"#;

    #[test]
    fn parses_courses_with_faculty_and_gcr() {
        let FetchResult::Fresh(rows) = CurrentCourses::parse(PAGE) else {
            panic!("expected rows")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].code, "ABC101");
        assert_eq!(rows[0].semester.as_ref().map(|s| s.value), Some(5));
        assert_eq!(
            rows[0].syllabus_path.as_deref(),
            Some("attachment/sup_1_2020")
        );
        assert_eq!(rows[0].faculty_code.as_deref(), Some("C9001"));
        assert_eq!(rows[0].faculty_name.as_deref(), Some("Teacher, A B"));
        assert_eq!(rows[0].gcr_code.as_deref(), Some("abc12xy"));
        assert_eq!(rows[1].base_code, "XYZ202");
        assert_eq!(rows[1].faculty_code, None);
        assert_eq!(rows[1].faculty_name.as_deref(), Some("Teacher Two"));
        assert_eq!(rows[1].gcr_code, None);
        assert_eq!(rows[1].syllabus_path, None);
    }

    #[test]
    fn gcr_table_is_optional() {
        let html = PAGE
            .split("<table>\n      <tr><td class=\"ui-widget-header\" colspan=\"4\">GCR")
            .next()
            .unwrap();
        let FetchResult::Fresh(rows) = CurrentCourses::parse(html) else {
            panic!("expected rows")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].faculty_name, None);
    }

    #[test]
    fn empty_states() {
        let header_only = PAGE.split("<TR><TD> ABC").next().unwrap().to_owned() + "</table>";
        assert_eq!(CurrentCourses::parse(&header_only), FetchResult::Empty);
        let none = r#"<br><table><TR class="ui-widget-header"><TD colspan='5'>No Record(s) Found</TD></TR></table>"#;
        assert_eq!(CurrentCourses::parse(none), FetchResult::Empty);
    }

    #[test]
    fn missing_markers_is_layout_changed() {
        assert!(matches!(
            CurrentCourses::parse("Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
