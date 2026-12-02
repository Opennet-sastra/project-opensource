//! Academics extras (migration 0006): end-semester assessment pattern (resource 57), arrears
//! (resource 61) and the mentor (resource 41 parent / 43 student). Writes go through the same
//! [`Row`] driver as every other resource; reads return the record types.

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::Result;
use crate::records::{ArrearRow, EndSemAssessmentRow, MentorRow};
use crate::resource::{ChangeSet, Resource};
use crate::store::Store;
use crate::util::query_vec;
use crate::views::StudentId;
use crate::write::{find_enrollment, Row, Scope};

impl Row for EndSemAssessmentRow {
    const RESOURCE: Resource = Resource::EndSemAssessment;

    /// `<CODE>::<assessment type>` (blank type for labs).
    fn key(&self) -> String {
        format!(
            "{}::{}",
            self.course_code,
            self.assessment_type.as_deref().unwrap_or_default()
        )
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT course_code, course_title, serial, assessment_type, question_type, description
             FROM end_sem_assessments WHERE student_id = ?1 ORDER BY id",
            [s.sid()?],
            |r| {
                Ok(EndSemAssessmentRow {
                    course_code: r.get(0)?,
                    course_title: r.get(1)?,
                    serial: r.get(2)?,
                    assessment_type: r.get(3)?,
                    question_type: r.get(4)?,
                    description: r.get(5)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "DELETE FROM end_sem_assessments WHERE student_id = ?1",
            [s.sid()?],
        )?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let sid = s.sid()?;
        let e = find_enrollment(conn, sid, &self.course_code)?;
        conn.execute(
            "INSERT INTO end_sem_assessments (student_id, enrollment_id, course_code, course_title,
                 serial, assessment_type, question_type, description)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                sid,
                e,
                self.course_code,
                self.course_title,
                self.serial,
                self.assessment_type,
                self.question_type,
                self.description
            ],
        )?;
        Ok(())
    }
}

impl Row for ArrearRow {
    const RESOURCE: Resource = Resource::Arrears;

    /// `<CODE>::<semester>` (0 when unknown).
    fn key(&self) -> String {
        format!("{}::{}", self.course_code, self.semester_no.unwrap_or(0))
    }
    fn describe(&self) -> String {
        self.course_title
            .clone()
            .unwrap_or_else(|| self.course_code.clone())
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT course_code, course_title, semester_no, grade
             FROM arrears WHERE student_id = ?1 ORDER BY id",
            [s.sid()?],
            |r| {
                Ok(ArrearRow {
                    course_code: r.get(0)?,
                    course_title: r.get(1)?,
                    semester_no: r.get(2)?,
                    grade: r.get(3)?,
                })
            },
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute("DELETE FROM arrears WHERE student_id = ?1", [s.sid()?])?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        let sid = s.sid()?;
        let e = find_enrollment(conn, sid, &self.course_code)?;
        conn.execute(
            "INSERT INTO arrears (student_id, enrollment_id, course_code, course_title, semester_no, grade)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                sid,
                e,
                self.course_code,
                self.course_title,
                self.semester_no,
                self.grade
            ],
        )?;
        Ok(())
    }
}

impl Row for MentorRow {
    const RESOURCE: Resource = Resource::Mentor;

    /// One mentor per student: a new mentor shows as "changed".
    fn key(&self) -> String {
        "mentor".to_owned()
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
    fn load(conn: &Connection, s: &Scope) -> Result<Vec<Self>> {
        query_vec(
            conn,
            "SELECT staff_code, name, designation, school, email, phone
             FROM mentors WHERE student_id = ?1",
            [s.sid()?],
            mentor_from_row,
        )
    }
    fn clear(conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute("DELETE FROM mentors WHERE student_id = ?1", [s.sid()?])?;
        Ok(())
    }
    fn insert(&self, conn: &Connection, s: &Scope) -> Result<()> {
        conn.execute(
            "INSERT INTO mentors (student_id, staff_code, name, designation, school, email, phone)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                s.sid()?,
                self.staff_code,
                self.name,
                self.designation,
                self.school,
                self.email,
                self.phone
            ],
        )?;
        Ok(())
    }
}

fn mentor_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MentorRow> {
    Ok(MentorRow {
        staff_code: r.get(0)?,
        name: r.get(1)?,
        designation: r.get(2)?,
        school: r.get(3)?,
        email: r.get(4)?,
        phone: r.get(5)?,
    })
}

/// Typed writes and reads for the academics extras.
impl Store {
    /// End-semester assessment pattern (resource 57). Replaces all of the student's rows.
    pub fn replace_end_sem_assessments(
        &self,
        student: StudentId,
        rows: &[EndSemAssessmentRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), None, rows, content_hash)
    }

    /// Arrears (resource 61). Replaces all of the student's rows; an empty slice = no arrears.
    pub fn replace_arrears(
        &self,
        student: StudentId,
        rows: &[ArrearRow],
        content_hash: &str,
    ) -> Result<ChangeSet> {
        self.replace(Some(student), None, rows, content_hash)
    }

    /// The mentor (resource 41 / 43). `None` = no mentor shown.
    pub fn replace_mentor(
        &self,
        student: StudentId,
        row: Option<&MentorRow>,
        content_hash: &str,
    ) -> Result<ChangeSet> {
        let rows: Vec<MentorRow> = row.cloned().into_iter().collect();
        self.replace(Some(student), None, &rows, content_hash)
    }

    /// End-semester assessment rows in portal order.
    pub fn end_sem_assessments(&self, student: StudentId) -> Result<Vec<EndSemAssessmentRow>> {
        let conn = self.conn();
        EndSemAssessmentRow::load(&conn, &Scope::student(student))
    }

    /// Courses not yet cleared, in portal order.
    pub fn arrears(&self, student: StudentId) -> Result<Vec<ArrearRow>> {
        let conn = self.conn();
        ArrearRow::load(&conn, &Scope::student(student))
    }

    /// The student's mentor, if synced.
    pub fn mentor(&self, student: StudentId) -> Result<Option<MentorRow>> {
        let conn = self.conn();
        Ok(conn
            .query_row(
                "SELECT staff_code, name, designation, school, email, phone
                 FROM mentors WHERE student_id = ?1",
                [student.0],
                mentor_from_row,
            )
            .optional()?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{content_hash, CourseRow, StudentRecord};

    /// Rows in every table of migration 0006 (used by `populate_everything`).
    pub(crate) fn populate(store: &Store, s: StudentId) {
        let a = vec![EndSemAssessmentRow {
            course_code: "CSE307R01".into(),
            assessment_type: Some("Conventional".into()),
            ..Default::default()
        }];
        store
            .replace_end_sem_assessments(s, &a, &content_hash(&a).unwrap())
            .unwrap();
        let r = vec![ArrearRow {
            course_code: "MAT101".into(),
            semester_no: Some(1),
            grade: Some("F".into()),
            ..Default::default()
        }];
        store
            .replace_arrears(s, &r, &content_hash(&r).unwrap())
            .unwrap();
        let m = MentorRow {
            name: "Mentor, A".into(),
            ..Default::default()
        };
        store
            .replace_mentor(s, Some(&m), &content_hash(&m).unwrap())
            .unwrap();
    }

    fn setup() -> (Store, StudentId) {
        let store = Store::open_in_memory().unwrap();
        let id = store
            .upsert_student(&StudentRecord {
                reg_number: "123456789".into(),
                current_semester: Some(5),
                ..Default::default()
            })
            .unwrap();
        (store, id)
    }

    #[test]
    fn courses_keep_gcr_code_and_staff_code() {
        let (store, s) = setup();
        let rows = vec![
            CourseRow {
                course_code: "ABC101".into(),
                faculty_name: Some("Teacher, A".into()),
                faculty_code: Some("C9001".into()),
                gcr_code: Some("abc12xy".into()),
                ..Default::default()
            },
            CourseRow {
                course_code: "ABC102".into(),
                faculty_name: Some("Teacher, A".into()),
                faculty_code: Some("C9001".into()),
                ..Default::default()
            },
        ];
        store
            .replace_courses(s, Some(5), &rows, &content_hash(&rows).unwrap())
            .unwrap();
        let view = store.courses(s, Some(5)).unwrap();
        assert_eq!(view[0].gcr_code.as_deref(), Some("abc12xy"));
        assert_eq!(view[1].gcr_code, None);
        assert_eq!(view[0].faculty_name.as_deref(), Some("Teacher, A"));
        let faculty: i64 = store
            .conn()
            .query_row(
                "SELECT count(*) FROM faculty WHERE staff_code = 'C9001'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(faculty, 1, "one faculty row per staff code");
        // Unchanged rows load back equal (no spurious diff on the next sync).
        let set = store
            .replace_courses(s, Some(5), &rows, "other-hash")
            .unwrap();
        assert!(set.changed.is_empty() && set.inserted.is_empty());
    }

    #[test]
    fn arrears_round_trip_and_emit_changes() {
        let (store, s) = setup();
        let rows = vec![ArrearRow {
            course_code: "MAT101".into(),
            course_title: Some("SAMPLE".into()),
            semester_no: Some(1),
            grade: Some("F".into()),
        }];
        let set = store
            .replace_arrears(s, &rows, &content_hash(&rows).unwrap())
            .unwrap();
        assert!(set.baseline);
        assert_eq!(store.arrears(s).unwrap(), rows);
        let set = store.replace_arrears(s, &[], "empty").unwrap();
        assert_eq!(set.removed, vec!["MAT101::1".to_owned()]);
        assert_eq!(store.arrears(s).unwrap().len(), 0);
        assert_eq!(store.unseen_changes(s).unwrap().len(), 1);
    }

    #[test]
    fn assessments_and_mentor_round_trip() {
        let (store, s) = setup();
        let rows = vec![
            EndSemAssessmentRow {
                course_code: "ABC101".into(),
                serial: Some(1),
                assessment_type: Some("Non-Conventional".into()),
                question_type: Some("Project".into()),
                ..Default::default()
            },
            EndSemAssessmentRow {
                course_code: "ABC101".into(),
                serial: Some(2),
                assessment_type: Some("Conventional".into()),
                ..Default::default()
            },
        ];
        store
            .replace_end_sem_assessments(s, &rows, &content_hash(&rows).unwrap())
            .unwrap();
        assert_eq!(store.end_sem_assessments(s).unwrap(), rows);

        assert_eq!(store.mentor(s).unwrap(), None);
        let m = MentorRow {
            staff_code: Some("C9001".into()),
            name: "Teacher, A".into(),
            designation: Some("Professor".into()),
            ..Default::default()
        };
        store
            .replace_mentor(s, Some(&m), &content_hash(&m).unwrap())
            .unwrap();
        assert_eq!(store.mentor(s).unwrap(), Some(m));
        store.replace_mentor(s, None, "none").unwrap();
        assert_eq!(store.mentor(s).unwrap(), None);
    }
}
