//! Internal marks (resource 22): the "CIA Marks" totals and the "INTERNAL MARK DETAILS"
//! components of the current semester.
//!
//! Structure: two tables, each with a title row (`CIA Marks`, `INTERNAL MARK DETAILS`) then a
//! header row:
//!
//! * `Sub Code | Description | CIA Mark` (portal-computed CIA total per course);
//! * `Sub Code | Description | Component | Mark Obtained | Max. Mark` (one row per component,
//!   e.g. `1st MID-TERM TEST`; marks like `14.00`, or text such as `Absent`).
//!
//! Mark cells keep their raw text: `Absent`/`AB`/blank parse to `None`, never 0.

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

/// Both tables of the page.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct InternalMarks {
    /// CIA total per course.
    pub cia: Vec<CiaTotal>,
    /// Component marks.
    pub components: Vec<Component>,
}

/// One row of the "CIA Marks" table.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CiaTotal {
    /// Exact course code.
    pub code: String,
    /// Code without revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// CIA total as shown.
    pub mark: Raw<Option<f64>>,
}

/// One row of the "INTERNAL MARK DETAILS" table.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Component {
    /// Exact course code.
    pub code: String,
    /// Code without revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// Component label as shown (`1st MID-TERM TEST`).
    pub component: String,
    /// Mark obtained as shown.
    pub obtained: Raw<Option<f64>>,
    /// Maximum mark.
    pub max: Option<Raw<f64>>,
}

const CIA_HEADERS: &[&str] = &["Sub Code", "Description", "CIA Mark"];
const DETAIL_HEADERS: &[&str] = &[
    "Sub Code",
    "Description",
    "Component",
    "Mark Obtained",
    "Max. Mark",
];

/// Resource 22. See the [module docs](self).
pub struct InternalMarksPage;

impl Page for InternalMarksPage {
    const ID: PageId = PageId::InternalMarks;
    type Output = InternalMarks;

    fn parse(html: &str) -> FetchResult<InternalMarks> {
        engine::from_result(parse_marks(html))
    }
}

fn parse_marks(html: &str) -> Result<FetchResult<InternalMarks>> {
    let page = InternalMarksPage::ID.name();
    let doc = parse::document(html);
    let cia_table = tables::header_table(&doc, CIA_HEADERS);
    let detail_table = tables::header_table(&doc, DETAIL_HEADERS);
    if cia_table.is_none() && detail_table.is_none() {
        if empty_state::is_no_records(&doc) {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(
            page,
            "CIA Marks / INTERNAL MARK DETAILS tables",
        ));
    }

    let cia = cia_table.map_or_else(Vec::new, |t| {
        let (code_i, title_i, mark_i) = (
            t.col("Sub Code").unwrap_or(0),
            t.col("Description"),
            t.col("CIA Mark").unwrap_or(2),
        );
        t.rows
            .iter()
            .filter_map(|row| {
                let code = parse::course_code(cell(row, code_i));
                (!code.is_empty() && row.len() > mark_i).then(|| CiaTotal {
                    base_code: parse::base_code(&code),
                    title: tables::opt_cell(row, title_i),
                    mark: tables::raw_mark(cell(row, mark_i)),
                    code,
                })
            })
            .collect()
    });

    let components = detail_table.map_or_else(Vec::new, |t| {
        let (code_i, title_i, comp_i, got_i, max_i) = (
            t.col("Sub Code").unwrap_or(0),
            t.col("Description"),
            t.col("Component").unwrap_or(2),
            t.col("Mark Obtained").unwrap_or(3),
            t.col("Max. Mark").unwrap_or(4),
        );
        t.rows
            .iter()
            .filter_map(|row| {
                let code = parse::course_code(cell(row, code_i));
                let component = parse::normalize_text(cell(row, comp_i));
                (!code.is_empty() && !component.is_empty()).then(|| Component {
                    base_code: parse::base_code(&code),
                    title: tables::opt_cell(row, title_i),
                    component,
                    obtained: tables::raw_mark(cell(row, got_i)),
                    max: tables::raw_number(cell(row, max_i)),
                    code,
                })
            })
            .collect()
    });

    let marks = InternalMarks { cia, components };
    if marks.cia.is_empty() && marks.components.is_empty() {
        return Ok(FetchResult::Empty);
    }
    Ok(FetchResult::Fresh(marks))
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<InternalMarks> {
    InternalMarksPage::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(client: &PortalClient, session: &Session) -> Result<FetchResult<InternalMarks>> {
    client.fetch::<InternalMarksPage>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const PAGE: &str = r"<br><table>
      <TR><TD colspan='5'>CIA Marks</TD></TR>
      <TR><TD>Sub Code</TD><TD>Description</TD><TD>CIA Mark</TD></TR>
      <TR><TD> ABC101</TD><TD> SAMPLE ONE</TD><TD> 35</TD></TR>
    </TABLE><br>
    <table>
      <TR><TD colspan='5'>INTERNAL MARK DETAILS</TD></TR>
      <TR><TD>Sub Code</TD><TD>Description</TD><TD>Component</TD><TD>Mark Obtained</TD><TD>Max. Mark</TD></TR>
      <TR><TD> ABC101</TD><TD> SAMPLE ONE</TD><TD> 1st MID-TERM TEST</TD><TD> 14.00</TD><TD> 20.00</TD></TR>
      <TR><TD> ABC101</TD><TD> SAMPLE ONE</TD><TD> 2nd MID-TERM TEST</TD><TD> Absent</TD><TD> 20.00</TD></TR>
      <TR><TD> ABC101</TD><TD> SAMPLE ONE</TD><TD> 3rd MID-TERM TEST</TD><TD> </TD><TD> 20.00</TD></TR>
    </TABLE>";

    #[test]
    fn parses_both_tables_keeping_raw_marks() {
        let FetchResult::Fresh(m) = InternalMarksPage::parse(PAGE) else {
            panic!("expected data")
        };
        assert_eq!(m.cia.len(), 1);
        assert_eq!(m.cia[0].mark, Raw::new("35", Some(35.0)));
        assert_eq!(m.components.len(), 3);
        assert_eq!(m.components[0].component, "1st MID-TERM TEST");
        assert_eq!(m.components[0].obtained, Raw::new("14.00", Some(14.0)));
        assert_eq!(m.components[0].max, Some(Raw::new("20.00", 20.0)));
        assert_eq!(m.components[1].obtained, Raw::new("Absent", None));
        assert_eq!(m.components[2].obtained, Raw::new("", None));
    }

    #[test]
    fn header_only_tables_are_empty() {
        let html =
            r"<table><TR><TD>Sub Code</TD><TD>Description</TD><TD>CIA Mark</TD></TR></table>";
        assert_eq!(InternalMarksPage::parse(html), FetchResult::Empty);
    }

    #[test]
    fn missing_tables_is_layout_changed() {
        assert!(matches!(
            InternalMarksPage::parse("<table><tr><td>Something else</td></tr></table>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
