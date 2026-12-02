//! Academics extras: end-semester assessment pattern, arrears and mentor.
//!
//! | Resource | Page | Storage write |
//! |---|---|---|
//! | [`EndSemAssessment`] | resource 57 | `replace_end_sem_assessments` |
//! | [`Arrears`] | resource 61 | `replace_arrears` |
//! | [`Mentor`] | resource 41 (parent portal) / 43 (student portal), by `client.kind()` | `replace_mentor` |
//!
//! Resource 40 (current-semester courses with faculty and GCR code) is folded into
//! [`Courses`](crate::academics::Courses). Hall ticket (37) and course log are landing pages with
//! nothing to store (see their `swi_portal` modules). The index card (42 / 59) is personal data
//! and is deliberately not parsed.

use crate::registry::PortalResource;
use async_trait::async_trait;
use sastrakit_storage::{
    ArrearRow, ChangeSet, EndSemAssessmentRow, MentorRow, Resource, Store, StudentId,
};
use std::collections::HashSet;
use swi_core::{FetchResult, Session};
use swi_portal::{
    modules::{
        arrears::{self, Arrear},
        end_sem_assessment::{self, Assessment},
        mentor::{self, Mentor as MentorInfo},
    },
    PortalClient,
};

/// Resource 57 → `replace_end_sem_assessments`.
pub(crate) struct EndSemAssessment;

#[async_trait]
impl PortalResource for EndSemAssessment {
    type Output = Vec<Assessment>;
    type Rows = Vec<EndSemAssessmentRow>;

    fn resource(&self) -> Resource {
        Resource::EndSemAssessment
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Vec<Assessment>>> {
        end_sem_assessment::fetch(client, session).await
    }

    fn to_rows(&self, page: Vec<Assessment>) -> Vec<EndSemAssessmentRow> {
        let mut seen = HashSet::new();
        page.into_iter()
            .map(|a| EndSemAssessmentRow {
                course_code: a.code,
                course_title: a.title,
                serial: a.serial,
                assessment_type: a.assessment_type,
                question_type: a.question_type,
                description: a.description,
            })
            // The natural key is (code, assessment type): keep the first of any repeat.
            .filter(|r| seen.insert((r.course_code.clone(), r.assessment_type.clone())))
            .collect()
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Vec<EndSemAssessmentRow>,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_end_sem_assessments(student, rows, content_hash)
    }
}

/// Resource 61 → `replace_arrears`. "No Arrear(s) Found" stores an empty list.
pub(crate) struct Arrears;

#[async_trait]
impl PortalResource for Arrears {
    type Output = Vec<Arrear>;
    type Rows = Vec<ArrearRow>;

    fn resource(&self) -> Resource {
        Resource::Arrears
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Vec<Arrear>>> {
        arrears::fetch(client, session).await
    }

    fn to_rows(&self, page: Vec<Arrear>) -> Vec<ArrearRow> {
        let mut seen = HashSet::new();
        page.into_iter()
            .map(|a| ArrearRow {
                course_code: a.code,
                course_title: a.title,
                semester_no: a.semester.and_then(|s| u8::try_from(s.value).ok()),
                grade: a.grade,
            })
            .filter(|r| seen.insert((r.course_code.clone(), r.semester_no)))
            .collect()
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Vec<ArrearRow>,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_arrears(student, rows, content_hash)
    }
}

/// Resource 41 (parent) / 43 (student) → `replace_mentor`.
pub(crate) struct Mentor;

#[async_trait]
impl PortalResource for Mentor {
    type Output = MentorInfo;
    type Rows = Option<MentorRow>;

    fn resource(&self) -> Resource {
        Resource::Mentor
    }

    /// Picks the portal's own resource id via `client.kind()`.
    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<MentorInfo>> {
        mentor::fetch(client, session).await
    }

    fn to_rows(&self, m: MentorInfo) -> Option<MentorRow> {
        Some(MentorRow {
            staff_code: m.faculty_code,
            name: m.name,
            designation: m.designation,
            school: m.school,
            email: m.email,
            phone: m.phone,
        })
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Option<MentorRow>,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_mentor(student, rows.as_ref(), content_hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::academics::{
        tests::{course, store_with_student},
        CoursePages, Courses,
    };
    use swi_core::Raw;
    use swi_portal::modules::current_courses::CurrentCourse;

    fn current(code: &str, sem: u32, faculty: Option<(&str, &str)>) -> CurrentCourse {
        CurrentCourse {
            code: code.into(),
            base_code: code.into(),
            title: Some(format!("{code} title")),
            semester: Some(Raw::new(sem.to_string(), sem)),
            syllabus_path: None,
            faculty_code: faculty.map(|f| f.0.into()),
            faculty_name: faculty.map(|f| f.1.into()),
            gcr_code: Some("gcr1".into()),
        }
    }

    #[test]
    fn current_courses_merge_into_their_semester() {
        let (store, id) = store_with_student(Some(2));
        let rows = Courses.to_rows(CoursePages {
            history: vec![course("ABC101", 1), course("XYZ201", 2)],
            current: vec![
                current("XYZ201", 2, Some(("C9001", "Teacher, A"))),
                current("NEW202", 2, None),
            ],
        });
        assert_eq!(rows.len(), 3);
        let xyz = rows.iter().find(|r| r.row.course_code == "XYZ201").unwrap();
        assert_eq!(xyz.row.credits, Some(3), "credits come from resource 4");
        assert_eq!(xyz.row.faculty_code.as_deref(), Some("C9001"));
        assert_eq!(xyz.row.gcr_code.as_deref(), Some("gcr1"));
        Courses.write(&store, id, &rows, "h").unwrap();
        let view = store.courses(id, Some(2)).unwrap();
        assert_eq!(view.len(), 2);
        assert_eq!(view[1].faculty_name.as_deref(), Some("Teacher, A"));
        assert_eq!(view[1].gcr_code.as_deref(), Some("gcr1"));
    }

    #[test]
    fn extras_map_and_store() {
        let (store, id) = store_with_student(Some(5));
        let a = EndSemAssessment.to_rows(vec![
            Assessment {
                serial: Some(1),
                code: "ABC101".into(),
                base_code: "ABC101".into(),
                title: None,
                assessment_type: Some("Conventional".into()),
                question_type: Some("Type 1".into()),
                description: None,
            };
            2
        ]);
        assert_eq!(a.len(), 1, "repeat (code, type) dropped");
        EndSemAssessment.write(&store, id, &a, "h1").unwrap();
        assert_eq!(store.end_sem_assessments(id).unwrap().len(), 1);

        let r = Arrears.to_rows(vec![Arrear {
            code: "MAT101".into(),
            base_code: "MAT101".into(),
            title: None,
            semester: Some(Raw::new("1", 1)),
            grade: Some("F".into()),
        }]);
        assert_eq!(r[0].semester_no, Some(1));
        Arrears.write(&store, id, &r, "h2").unwrap();
        assert_eq!(store.arrears(id).unwrap().len(), 1);
        // An empty page ("No Arrear(s) Found") clears them.
        Arrears.write(&store, id, &Vec::new(), "h3").unwrap();
        assert_eq!(store.arrears(id).unwrap().len(), 0);

        let m = Mentor.to_rows(MentorInfo {
            faculty_code: None,
            name: "Teacher, A".into(),
            designation: Some("Professor".into()),
            school: None,
            email: None,
            phone: None,
        });
        Mentor.write(&store, id, &m, "h4").unwrap();
        assert_eq!(
            store.mentor(id).unwrap().map(|m| m.name).as_deref(),
            Some("Teacher, A")
        );
        Mentor.write(&store, id, &None, "h5").unwrap();
        assert_eq!(store.mentor(id).unwrap(), None);
    }
}
