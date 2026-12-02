//! "End Semester Assessment" (resource 57): how each current course is assessed at the end of
//! the semester (exam pattern). Seen identical on both portals.
//!
//! Structure: one table; a caption row `End Semester Assessment`, column headers
//! `Sl.No. | Course Code | Course Description | Assessment Type | Question Type | Description`,
//! then one row per assessment. A course can appear twice (one `Conventional` and one
//! `Non-Conventional` row); laboratory courses come with the three assessment cells blank.
//! Empty state: the dispatcher's `No Record(s) Found` (or a `No records found.` row).

use crate::{
    engine,
    modules::{
        empty_state,
        tables::{self, cell},
        Page, PageId,
    },
    parse, PortalClient,
};
use swi_core::{FetchResult, Result, Session};

/// One assessment row.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Assessment {
    /// `Sl.No.` as shown.
    pub serial: Option<u32>,
    /// Exact portal code.
    pub code: String,
    /// Code without the revision suffix.
    pub base_code: String,
    /// Course title.
    pub title: Option<String>,
    /// `Conventional` / `Non-Conventional` (portal vocabulary, unchecked). `None` for labs.
    pub assessment_type: Option<String>,
    /// `Type 2`, `Problem based Assessment`, ...
    pub question_type: Option<String>,
    /// Pattern description (`Part - A : 10 x 2 = 20; ...`).
    pub description: Option<String>,
}

const HEADERS: &[&str] = &["Course Code", "Assessment Type", "Question Type"];

/// Resource 57. See the [module docs](self).
pub struct EndSemAssessment;

impl Page for EndSemAssessment {
    const ID: PageId = PageId::EndSemAssessment;
    type Output = Vec<Assessment>;

    fn parse(html: &str) -> FetchResult<Vec<Assessment>> {
        engine::from_result(parse_assessment(html))
    }
}

fn parse_assessment(html: &str) -> Result<FetchResult<Vec<Assessment>>> {
    let page = EndSemAssessment::ID.name();
    let doc = parse::document(html);
    let empty = || {
        empty_state::is_no_records(&doc) || empty_state::has_message_row(&doc, "No records found.")
    };
    if let Err(e) = engine::require_markers(page, html, &["End Semester Assessment"]) {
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
        return Err(engine::layout_changed(page, "assessment table headers"));
    };
    let (sl, code_i, title_i, kind_i, q_i, desc_i) = (
        table.col("Sl.No."),
        table.col("Course Code").unwrap_or(1),
        table.col("Course Description"),
        table.col("Assessment Type"),
        table.col("Question Type"),
        table.col("Description"),
    );
    let rows = table
        .rows
        .iter()
        .filter_map(|row| {
            let code = parse::course_code(cell(row, code_i));
            if code.is_empty() || row.len() < 3 {
                return None;
            }
            Some(Assessment {
                serial: sl
                    .and_then(|i| tables::raw_u32(cell(row, i)))
                    .map(|r| r.value),
                base_code: parse::base_code(&code),
                title: tables::opt_cell(row, title_i),
                assessment_type: tables::opt_cell(row, kind_i),
                question_type: tables::opt_cell(row, q_i),
                description: tables::opt_cell(row, desc_i),
                code,
            })
        })
        .collect();
    Ok(engine::rows_or_empty(rows))
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<Vec<Assessment>> {
    EndSemAssessment::parse(html)
}

/// Fetch and parse through the engine.
pub async fn fetch(
    client: &PortalClient,
    session: &Session,
) -> Result<FetchResult<Vec<Assessment>>> {
    client.fetch::<EndSemAssessment>(session).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    const PAGE: &str = r#"<br><table>
      <tr><td class="ui-widget-header" colspan="6">End Semester Assessment</td></tr>
      <tr class="ui-widget-header"><td>Sl.No.</td><td>Course Code</td><td>Course Description</td>
        <td>Assessment Type</td><td>Question Type</td><td>Description</td></tr>
      <tr><td>1</td><td>ABC101</td><td>SAMPLE THEORY</td><td>Conventional</td><td>Type 9</td>
        <td>Part - A : 5 x 4 = 20</td></tr>
      <tr><td>2</td><td>ABC102</td><td>SAMPLE LAB</td><td></td><td></td><td></td></tr>
      <tr><td>3</td><td>ABC103R01</td><td>SAMPLE ELECTIVE</td><td>Non-Conventional</td>
        <td>Project based</td><td>Project based</td></tr>
    </table>"#;

    #[test]
    fn parses_rows() {
        let FetchResult::Fresh(rows) = EndSemAssessment::parse(PAGE) else {
            panic!("expected rows")
        };
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].serial, Some(1));
        assert_eq!(rows[0].assessment_type.as_deref(), Some("Conventional"));
        assert_eq!(
            rows[0].description.as_deref(),
            Some("Part - A : 5 x 4 = 20")
        );
        assert_eq!(rows[1].assessment_type, None);
        assert_eq!(rows[1].title.as_deref(), Some("SAMPLE LAB"));
        assert_eq!(rows[2].base_code, "ABC103");
        assert_eq!(rows[2].question_type.as_deref(), Some("Project based"));
    }

    #[test]
    fn empty_states() {
        let header_only = PAGE.split("<tr><td>1</td>").next().unwrap().to_owned() + "</table>";
        assert_eq!(EndSemAssessment::parse(&header_only), FetchResult::Empty);
        let none = r"<table><TR><TD colspan='5'>No Record(s) Found</TD></TR></table>";
        assert_eq!(EndSemAssessment::parse(none), FetchResult::Empty);
    }

    #[test]
    fn missing_markers_is_layout_changed() {
        assert!(matches!(
            EndSemAssessment::parse("Dear , Please contact admin office!"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
