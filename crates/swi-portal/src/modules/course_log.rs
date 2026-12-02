//! "COURSE LOG DETAILS" (`academy/StudentCourseLogDetails.jsp`): a **landing** page. Parsed for
//! what a plain GET shows.
//!
//! The page is a form with a course autocomplete (`txtCourseCode`). Nothing is listed until a
//! course is picked; the page then loads `academy/StudentCourseLogDetailsInner.jsp` by AJAX
//! **GET** (`iden=1`: course list, `iden=2&courseId=..`: the log), keyed by an internal student
//! id embedded in the page script. The form itself is never submitted (no POST). The inner
//! pages are not captured yet, so there is no log parser or storage.

use crate::{
    engine,
    modules::{Page, PageId},
    parse,
};
use swi_core::{FetchResult, Result};

/// What the course-log landing page shows on a GET.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CourseLogIndexInfo {
    /// A course must be picked before any log is shown (always true for the captured layout).
    pub needs_course_selection: bool,
    /// The AJAX page that lists courses / logs, relative to the portal base, when referenced.
    pub inner_path: Option<String>,
}

/// Inner page loaded by the course-log selector.
pub const COURSE_LOG_INNER_PATH: &str = "academy/StudentCourseLogDetailsInner.jsp";

/// `academy/StudentCourseLogDetails.jsp`. See the [module docs](self).
pub struct CourseLogIndex;

impl Page for CourseLogIndex {
    const ID: PageId = PageId::CourseLog;
    type Output = CourseLogIndexInfo;

    fn parse(html: &str) -> FetchResult<CourseLogIndexInfo> {
        engine::from_result(parse_course_log(html))
    }
}

fn parse_course_log(html: &str) -> Result<FetchResult<CourseLogIndexInfo>> {
    let page = CourseLogIndex::ID.name();
    engine::require_markers(page, html, &["COURSE LOG DETAILS"])?;
    let doc = parse::document(html);
    engine::require_selector(page, &doc, "#txtCourseCode")?;
    Ok(FetchResult::Fresh(CourseLogIndexInfo {
        needs_course_selection: true,
        inner_path: html
            .contains("StudentCourseLogDetailsInner.jsp")
            .then(|| COURSE_LOG_INNER_PATH.to_owned()),
    }))
}

/// Pure parser (offline / tests).
pub fn parse(html: &str) -> FetchResult<CourseLogIndexInfo> {
    CourseLogIndex::parse(html)
}

#[cfg(test)]
mod tests {
    use super::*;
    use swi_core::Error;

    #[test]
    fn course_log_needs_a_selection() {
        let html = r#"<script>var url = "../academy/StudentCourseLogDetailsInner.jsp";</script>
          <form method="post"><table><tr><td>COURSE LOG DETAILS</td></tr>
          <tr><td>Select Course</td><td><input id="txtCourseCode" name="txtCourseCode"></td></tr></table></form>"#;
        let FetchResult::Fresh(info) = CourseLogIndex::parse(html) else {
            panic!("expected info")
        };
        assert!(info.needs_course_selection);
        assert_eq!(info.inner_path.as_deref(), Some(COURSE_LOG_INNER_PATH));
        assert!(matches!(
            CourseLogIndex::parse("<table><tr><td>COURSE LOG DETAILS</td></tr></table>"),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
    }
}
