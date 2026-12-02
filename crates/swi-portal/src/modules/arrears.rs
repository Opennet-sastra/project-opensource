//! "Arrear Details" (resource 61): courses not yet cleared. Seen on both portals.
//!
//! Structure: one table; a caption row `Arrear Details`, column headers
//! `Sl.No. | Semester | Code | Description | Grade`, then one row per arrear. With no arrears the
//! headers stay and a single row reads `No Arrear(s) Found`
//! ([`NO_ARREARS`](crate::modules::empty_state::NO_ARREARS)) → [`FetchResult::Empty`].
//!
//! Only the empty state has been captured so far; the row layout follows the column headers.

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

/// One uncleared course.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Arrear {
    /// Exact portal code.
    pub code: String,
    /// Code without the revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// Semester the course belongs to.
    pub semester: Option<Raw<u32>>,
    /// Grade last obtained (`F`, `Ab`, ...), raw.
    pub grade: Option<String>,
}

const HEADERS: &[&str] = &["Semester", "Code", "Grade"];

/// Resource 61. See the [module docs](self).
pub struct Arrears;

impl Page for Arrears {
    const ID: PageId = PageId::Arrears;
    type Output = Vec<Arrear>;

    fn parse(html: &str) -> FetchResult<Vec<Arrear>> {
        engine::from_result(parse_arrears(html))
    }
}

fn parse_arrears(html: &str) -> Result<FetchResult<Vec<Arrear>>> {
    let page = Arrears::ID.name();
    let doc = parse::document(html);
    let empty = || {
        empty_state::has_message_row(&doc, empty_state::NO_ARREARS)
            || empty_state::is_no_records(&doc)
    };
    if let Err(e) = engine::require_markers(page, html, &["Arrear Details"]) {
        return if empty() {
            Ok(FetchResult::Empty)
        } else {
            Err(e)
        };
    }
    let Some(table) = tables::header_table(&doc, HEADERS) else {
        if empty() {
            return Ok(FetchResult::Empty);
        }
        return Err(engine::layout_changed(page, "arrear table headers"));
    };
    let (sem_i, code_i, title_i, grade_i) = (
        table.col("Semester").unwrap_or(1),
        table.col("Code").unwrap_or(2),
        table.col("Description"),
        table.col("Grade"),
    );
    let rows = table
        .rows
        .iter()
        .filter_map(|row| {
            // The "No Arrear(s) Found" row has one cell and is skipped here.
            if row.len() < 3 {
                return None;
            }
            let code = parse::course_code(cell(row, code_i));
            if code.is_empty() {
                return None;
            }
            Some(Arrear {
                base_code: parse::base_code(&code),
                title: tables::opt_cell(row, title_i),
                semester: tables::raw_u32(cell(row, sem_i)),
                grade: tables::opt_cell(row, grade_i),
                code,
            })
        })
        .collect();
    Ok(engine::rows_or_empty(rows))
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<Arrear>> {
    Arrears::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(client: &PortalClient, session: &Session) -> Result<FetchResult<Vec<Arrear>>> {
    client.fetch::<Arrears>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const HEAD: &str = r#"<br><table>
      <tr><td class="ui-widget-header" colspan="5">Arrear Details</td></tr>
      <tr class="ui-widget-header"><td>Sl.No.</td><td>Semester</td><td>Code</td><td>Description</td><td>Grade</td></tr>"#;

    #[test]
    fn parses_rows() {
        let html = format!(
            "{HEAD}<tr><td>1</td><td>3</td><td>ABC201R01</td><td>SAMPLE COURSE</td><td>F</td></tr>
             <tr><td>2</td><td>4</td><td>ABC301</td><td>OTHER COURSE</td><td>Ab</td></tr></table>"
        );
        let FetchResult::Fresh(rows) = Arrears::parse(&html) else {
            panic!("expected rows")
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].code, "ABC201R01");
        assert_eq!(rows[0].base_code, "ABC201");
        assert_eq!(rows[0].semester.as_ref().map(|s| s.value), Some(3));
        assert_eq!(rows[0].grade.as_deref(), Some("F"));
        assert_eq!(rows[1].title.as_deref(), Some("OTHER COURSE"));
    }

    #[test]
    fn no_arrears_is_empty() {
        let html = format!("{HEAD}<tr><td colspan='5'>No Arrear(s) Found</td></tr></table>");
        assert_eq!(Arrears::parse(&html), FetchResult::Empty);
    }

    #[test]
    fn missing_markers_is_layout_changed() {
        assert!(matches!(
            Arrears::parse("Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
