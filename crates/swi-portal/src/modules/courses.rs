//! "COURSES" (resource 4): every course of every semester so far, with credits and a syllabus
//! link.
//!
//! Structure: one table; first row a `COURSES` header cell, second row the column headers
//! `Code | Description | Sem. | Credit | Syllabus`, then one row per course. The syllabus cell is
//! a link to `../attachment/<id>` whose text is the file name (blank when none is attached).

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

/// One course row.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Course {
    /// Exact portal code (`CSE101R01`).
    pub code: String,
    /// Code without the revision suffix (`CSE101`).
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// Semester the course belongs to.
    pub semester: Option<Raw<u32>>,
    /// Credits.
    pub credits: Option<Raw<u32>>,
    /// Syllabus attachment path relative to the portal base (`attachment/<id>`).
    pub syllabus_path: Option<String>,
    /// Syllabus file name as shown.
    pub syllabus_name: Option<String>,
}

const HEADERS: &[&str] = &["Code", "Description", "Sem.", "Credit"];

/// Resource 4. See the [module docs](self).
pub struct Courses;

impl Page for Courses {
    const ID: PageId = PageId::CourseHistory;
    type Output = Vec<Course>;

    fn parse(html: &str) -> FetchResult<Vec<Course>> {
        engine::from_result(parse_courses(html))
    }
}

fn parse_courses(html: &str) -> Result<FetchResult<Vec<Course>>> {
    let page = Courses::ID.name();
    engine::require_markers(page, html, &["COURSES"])?;
    let doc = parse::document(html);
    let Some(table) = tables::header_table(&doc, HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(page, "courses table headers"));
    };
    let (code_i, title_i, sem_i, credit_i) = (
        table.col("Code").unwrap_or(0),
        table.col("Description"),
        table.col("Sem.").unwrap_or(2),
        table.col("Credit").unwrap_or(3),
    );
    // `table_rows` keeps only text, so links are read per `<tr>` and matched by the row's code.
    let links = syllabus_links(&doc);
    let rows = table
        .rows
        .iter()
        .filter_map(|row| {
            let code = parse::course_code(cell(row, code_i));
            if code.is_empty() || row.len() < 4 {
                return None;
            }
            let link = links.iter().find(|(c, _, _)| *c == code);
            Some(Course {
                base_code: parse::base_code(&code),
                title: tables::opt_cell(row, title_i),
                semester: tables::raw_u32(cell(row, sem_i)),
                credits: tables::raw_u32(cell(row, credit_i)),
                syllabus_path: link.map(|(_, p, _)| p.clone()),
                syllabus_name: link.and_then(|(_, _, n)| n.clone()),
                code,
            })
        })
        .collect();
    Ok(engine::rows_or_empty(rows))
}

/// `(course code of the row, attachment path, link text)` for every row with a syllabus link.
fn syllabus_links(doc: &parse::Document) -> Vec<(String, String, Option<String>)> {
    parse::select_all(doc, "tr")
        .into_iter()
        .filter_map(|tr| {
            let a = parse::select_in(tr, "a[href*=attachment]")?;
            let href = a.value().attr("href")?.trim();
            let first = parse::select_in(tr, "td")?;
            Some((
                parse::course_code(&parse::element_text(first)),
                href.trim_start_matches("../").to_owned(),
                parse::non_blank(&parse::element_text(a)),
            ))
        })
        .collect()
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<Course>> {
    Courses::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(client: &PortalClient, session: &Session) -> Result<FetchResult<Vec<Course>>> {
    client.fetch::<Courses>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const PAGE: &str = r#"<br><table>
      <tr><td class="ui-widget-header" colspan="5">COURSES<br></td></tr>
      <TR class="ui-widget-header"><TD>Code</TD><TD>Description</TD><TD>Sem.</TD><TD>Credit</TD><TD>Syllabus</TD></TR>
      <TR><TD> ABC101R01 </TD><TD> SAMPLE COURSE ONE </TD><TD> 1 </TD><TD> 4 </TD>
          <TD><a href="../attachment/sup_1_2020" title="x">ABC101R01.pdf</a></TD></TR>
      <TR><TD> XYZ202 </TD><TD> SAMPLE LAB </TD><TD> 2 </TD><TD> 1 </TD><TD></TD></TR>
    </table>"#;

    #[test]
    fn parses_courses() {
        let FetchResult::Fresh(rows) = Courses::parse(PAGE) else {
            panic!("expected rows")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].code, "ABC101R01");
        assert_eq!(rows[0].base_code, "ABC101");
        assert_eq!(rows[0].semester, Some(Raw::new("1", 1)));
        assert_eq!(rows[0].credits.as_ref().map(|c| c.value), Some(4));
        assert_eq!(
            rows[0].syllabus_path.as_deref(),
            Some("attachment/sup_1_2020")
        );
        assert_eq!(rows[0].syllabus_name.as_deref(), Some("ABC101R01.pdf"));
        assert_eq!(rows[1].syllabus_path, None);
        assert_eq!(rows[1].title.as_deref(), Some("SAMPLE LAB"));
    }

    #[test]
    fn header_only_is_empty() {
        let html = PAGE.split("<TR><TD> ABC").next().unwrap().to_owned() + "</table>";
        assert_eq!(Courses::parse(&html), FetchResult::Empty);
    }

    #[test]
    fn missing_markers_is_layout_changed() {
        assert!(matches!(
            Courses::parse("Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
