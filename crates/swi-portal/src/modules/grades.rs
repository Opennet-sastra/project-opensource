//! "MARKS & GRADES OBTAINED" (resource 28, sidebar "Credits/Marks"): every graded course, the
//! CGPA and the SGPA per semester.
//!
//! Structure (inside `div#mark`):
//!
//! * a table with a title row then `Sem | Mon./Year | Code | Description | CIA | Credit | Grade`
//!   (exam session written `Nov / 2024`), and a last row `CGPA | <value>` (label cell spans
//!   six columns);
//! * an `SGPA` table (`SEM. | SGPA`, one row per semester). In the raw HTML it is opened inside
//!   the first table without a cell; the HTML parser moves it out, so it is found by headers.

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

/// The whole page.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Grades {
    /// One row per graded attempt.
    pub grades: Vec<Grade>,
    /// SGPA per semester.
    pub sgpa: Vec<Sgpa>,
    /// Overall CGPA.
    pub cgpa: Option<Raw<f64>>,
}

/// One graded course attempt.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Grade {
    /// Semester the course belongs to.
    pub semester: Raw<u32>,
    /// Exam month/year as shown (`Nov / 2024`).
    pub exam_session_raw: String,
    /// Normalised exam session (`NOV 2024`).
    pub exam_session: String,
    /// Exact course code.
    pub code: String,
    /// Code without revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// CIA mark as shown.
    pub cia: Raw<Option<f64>>,
    /// Credits.
    pub credits: Option<Raw<u32>>,
    /// Grade text (`S`, `A+`, `RA`, `AB`, ...).
    pub grade: String,
}

/// One row of the SGPA table.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Sgpa {
    /// Semester number.
    pub semester: u32,
    /// SGPA as shown.
    pub sgpa: Raw<f64>,
}

const HEADERS: &[&str] = &[
    "Sem",
    "Mon./Year",
    "Code",
    "Description",
    "CIA",
    "Credit",
    "Grade",
];

/// Resource 28. See the [module docs](self).
pub struct GradesPage;

impl Page for GradesPage {
    const ID: PageId = PageId::Grades;
    type Output = Grades;

    fn parse(html: &str) -> FetchResult<Grades> {
        engine::from_result(parse_grades(html))
    }
}

fn parse_grades(html: &str) -> Result<FetchResult<Grades>> {
    let page = GradesPage::ID.name();
    engine::require_markers(page, html, &["MARKS & GRADES OBTAINED"])?;
    let doc = parse::document(html);
    let Some(table) = tables::header_table(&doc, HEADERS) else {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(page, "grades table headers"));
    };
    let col = |name: &str, fallback: usize| table.col(name).unwrap_or(fallback);
    let (sem_i, session_i, code_i, title_i, cia_i, credit_i, grade_i) = (
        col("Sem", 0),
        col("Mon./Year", 1),
        col("Code", 2),
        table.col("Description"),
        col("CIA", 4),
        col("Credit", 5),
        col("Grade", 6),
    );

    let mut cgpa = None;
    let mut grades = Vec::new();
    for row in &table.rows {
        if let Some(i) = row.iter().position(|c| c.eq_ignore_ascii_case("CGPA")) {
            cgpa = row.get(i + 1).and_then(|v| tables::raw_number(v));
            continue;
        }
        let code = parse::course_code(cell(row, code_i));
        let Some(semester) = tables::raw_u32(cell(row, sem_i)) else {
            continue;
        };
        if code.is_empty() || row.len() <= grade_i {
            continue;
        }
        let session_raw = parse::normalize_text(cell(row, session_i));
        grades.push(Grade {
            semester,
            exam_session: tables::exam_session_label(&session_raw),
            exam_session_raw: session_raw,
            base_code: parse::base_code(&code),
            title: tables::opt_cell(row, title_i),
            cia: tables::raw_mark(cell(row, cia_i)),
            credits: tables::raw_u32(cell(row, credit_i)),
            grade: parse::normalize_text(cell(row, grade_i)),
            code,
        });
    }

    let sgpa = tables::header_table(&doc, &["SEM.", "SGPA"]).map_or_else(Vec::new, |t| {
        let (sem_i, val_i) = (t.col("SEM.").unwrap_or(0), t.col("SGPA").unwrap_or(1));
        t.rows
            .iter()
            .filter_map(|row| {
                Some(Sgpa {
                    semester: tables::raw_u32(cell(row, sem_i))?.value,
                    sgpa: tables::raw_number(cell(row, val_i))?,
                })
            })
            .collect::<Vec<_>>()
    });

    if grades.is_empty() && sgpa.is_empty() && cgpa.is_none() {
        return Ok(FetchResult::Empty);
    }
    Ok(FetchResult::Fresh(Grades { grades, sgpa, cgpa }))
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Grades> {
    GradesPage::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(client: &PortalClient, session: &Session) -> Result<FetchResult<Grades>> {
    client.fetch::<GradesPage>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const PAGE: &str = r#"<DIV id='mark'><table>
      <TR><TD COLSPAN="7">MARKS & GRADES OBTAINED</TR>
      <TR><TD> Sem</TD><TD> Mon./Year</TD><TD> Code</TD><TD> Description</TD><TD> CIA</TD><TD> Credit</TD><TD> Grade</TD></TR>
      <TR><TD>1</TD><TD nowrap>
      Nov / 2020</TD><TD> ABC101R01</TD><TD> SAMPLE ONE</TD><TD> 45</TD><TD> 4</TD><TD>A+</TD></TR>
      <TR><TD>2</TD><TD>May / 2021</TD><TD> XYZ202</TD><TD> SAMPLE LAB</TD><TD> AB</TD><TD> 1</TD><TD>RA</TD></TR>
      <TR><TD colspan='6'><B> CGPA&nbsp;&nbsp; </B></TD><TD><B>7.5000</B></TD></TR>
      <table><tr><td colspan="2"><b> SGPA</b></td></tr>
        <tr><td><b>SEM.</b></td><td><b>SGPA</b></td></tr>
        <tr><td>1</td><td>8.0000</td></tr><tr><td>2</td><td>7.0000</td></tr>
      </table>
    </table></DIV>"#;

    #[test]
    fn parses_grades_sgpa_and_cgpa() {
        let FetchResult::Fresh(g) = GradesPage::parse(PAGE) else {
            panic!("expected data")
        };
        assert_eq!(g.grades.len(), 2);
        let first = &g.grades[0];
        assert_eq!(first.semester.value, 1);
        assert_eq!(first.exam_session, "NOV 2020");
        assert_eq!(first.exam_session_raw, "Nov / 2020");
        assert_eq!(first.code, "ABC101R01");
        assert_eq!(first.cia, Raw::new("45", Some(45.0)));
        assert_eq!(first.credits.as_ref().map(|c| c.value), Some(4));
        assert_eq!(first.grade, "A+");
        assert_eq!(g.grades[1].cia, Raw::new("AB", None));
        assert_eq!(g.cgpa, Some(Raw::new("7.5000", 7.5)));
        assert_eq!(g.sgpa.len(), 2);
        assert_eq!(g.sgpa[1].semester, 2);
        assert_eq!(g.sgpa[1].sgpa.value, 7.0);
    }

    #[test]
    fn header_only_is_empty() {
        let html = PAGE.split("<TR><TD>1</TD>").next().unwrap().to_owned() + "</table>";
        assert_eq!(GradesPage::parse(&html), FetchResult::Empty);
    }

    #[test]
    fn missing_marker_is_layout_changed() {
        assert!(matches!(
            GradesPage::parse("<table></table>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
