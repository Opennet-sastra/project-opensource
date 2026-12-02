//! Section G: user data written only by the app. No `replace_*` write ever
//! touches these tables; only [`Store::wipe`] (logout) clears them.

use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::store::{ensure_student, Store};
use crate::util::{col_date, date_sql, query_vec};
use crate::views::StudentId;

/// A user attendance override for one hour (e.g. "this absent hour was OD").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttendanceOverride {
    pub id: i64,
    pub log_date: NaiveDate,
    pub period_no: u8,
    pub course_code: Option<String>,
    /// The user's claim, e.g. `od` or `absent` (app vocabulary).
    pub status: String,
    pub note: Option<String>,
    pub created_at: i64,
}

/// Input for [`Store::set_attendance_override`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAttendanceOverride {
    pub log_date: NaiveDate,
    pub period_no: u8,
    pub course_code: Option<String>,
    pub status: String,
    pub note: Option<String>,
}

/// A saved "what-if" GPA scenario.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradeScenario {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub items: Vec<ScenarioItem>,
}

/// One course row of a scenario. `course_code` links it to an enrollment
/// (best effort); the scenario stays valid if the course disappears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioItem {
    pub course_code: Option<String>,
    pub label: String,
    pub credits: u32,
    pub assumed_grade: String,
    pub included: bool,
}

impl Store {
    // --------------------------------------------------------------- settings

    pub fn setting(&self, student: StudentId, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT value FROM user_settings WHERE student_id = ?1 AND key = ?2",
                params![student.0, key],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_setting(&self, student: StudentId, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO user_settings (student_id, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT (student_id, key) DO UPDATE SET value = excluded.value, updated_at = unixepoch()",
            params![student.0, key, value],
        )?;
        Ok(())
    }

    pub fn remove_setting(&self, student: StudentId, key: &str) -> Result<bool> {
        Ok(self.conn().execute(
            "DELETE FROM user_settings WHERE student_id = ?1 AND key = ?2",
            params![student.0, key],
        )? > 0)
    }

    /// All settings as `(key, value)`, sorted by key.
    pub fn settings(&self, student: StudentId) -> Result<Vec<(String, String)>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT key, value FROM user_settings WHERE student_id = ?1 ORDER BY key",
            [student.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    // ---------------------------------------------------- attendance overrides

    /// Create or replace the override for (date, period). Returns its id.
    pub fn set_attendance_override(
        &self,
        student: StudentId,
        o: &NewAttendanceOverride,
    ) -> Result<i64> {
        Ok(self.conn().query_row(
            "INSERT INTO user_attendance_overrides (student_id, log_date, period_no, course_code, status, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (student_id, log_date, period_no) DO UPDATE SET
                 course_code = excluded.course_code, status = excluded.status, note = excluded.note
             RETURNING id",
            params![student.0, date_sql(o.log_date), o.period_no, o.course_code, o.status, o.note],
            |r| r.get(0),
        )?)
    }

    pub fn attendance_overrides(&self, student: StudentId) -> Result<Vec<AttendanceOverride>> {
        let conn = self.conn();
        query_vec(
            &conn,
            "SELECT id, log_date, period_no, course_code, status, note, created_at
             FROM user_attendance_overrides WHERE student_id = ?1 ORDER BY log_date, period_no",
            [student.0],
            |r| {
                Ok(AttendanceOverride {
                    id: r.get(0)?,
                    log_date: col_date(r, 1)?,
                    period_no: r.get(2)?,
                    course_code: r.get(3)?,
                    status: r.get(4)?,
                    note: r.get(5)?,
                    created_at: r.get(6)?,
                })
            },
        )
    }

    pub fn delete_attendance_override(&self, student: StudentId, id: i64) -> Result<bool> {
        Ok(self.conn().execute(
            "DELETE FROM user_attendance_overrides WHERE student_id = ?1 AND id = ?2",
            params![student.0, id],
        )? > 0)
    }

    // --------------------------------------------------------- grade scenarios

    pub fn create_grade_scenario(
        &self,
        student: StudentId,
        name: &str,
        items: &[ScenarioItem],
    ) -> Result<i64> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        ensure_student(&tx, student)?;
        tx.execute(
            "INSERT INTO user_grade_scenarios (student_id, name) VALUES (?1, ?2)",
            params![student.0, name],
        )?;
        let id = tx.last_insert_rowid();
        insert_items(&tx, student, id, items)?;
        tx.commit()?;
        Ok(id)
    }

    /// Rename a scenario and replace its items. Returns false if it does not exist.
    pub fn update_grade_scenario(
        &self,
        student: StudentId,
        id: i64,
        name: &str,
        items: &[ScenarioItem],
    ) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let n = tx.execute(
            "UPDATE user_grade_scenarios SET name = ?3, updated_at = unixepoch()
             WHERE student_id = ?1 AND id = ?2",
            params![student.0, id, name],
        )?;
        if n == 0 {
            return Ok(false);
        }
        tx.execute(
            "DELETE FROM user_scenario_items WHERE scenario_id = ?1",
            [id],
        )?;
        insert_items(&tx, student, id, items)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn grade_scenarios(&self, student: StudentId) -> Result<Vec<GradeScenario>> {
        let conn = self.conn();
        let mut scenarios = query_vec(
            &conn,
            "SELECT id, name, created_at, updated_at FROM user_grade_scenarios
             WHERE student_id = ?1 ORDER BY id",
            [student.0],
            |r| {
                Ok(GradeScenario {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    created_at: r.get(2)?,
                    updated_at: r.get(3)?,
                    items: Vec::new(),
                })
            },
        )?;
        for s in &mut scenarios {
            s.items = query_vec(
                &conn,
                "SELECT course_code, label, credits, assumed_grade, included
                 FROM user_scenario_items WHERE scenario_id = ?1 ORDER BY id",
                [s.id],
                |r| {
                    Ok(ScenarioItem {
                        course_code: r.get(0)?,
                        label: r.get(1)?,
                        credits: r.get(2)?,
                        assumed_grade: r.get(3)?,
                        included: r.get::<_, i64>(4)? == 1,
                    })
                },
            )?;
        }
        Ok(scenarios)
    }

    pub fn delete_grade_scenario(&self, student: StudentId, id: i64) -> Result<bool> {
        Ok(self.conn().execute(
            "DELETE FROM user_grade_scenarios WHERE student_id = ?1 AND id = ?2",
            params![student.0, id],
        )? > 0)
    }
}

fn insert_items(
    conn: &Connection,
    student: StudentId,
    scenario: i64,
    items: &[ScenarioItem],
) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO user_scenario_items (scenario_id, enrollment_id, course_code, label, credits, assumed_grade, included)
         VALUES (?1,
                 (SELECT e.id FROM enrollments e JOIN courses c ON c.id = e.course_id
                   WHERE e.student_id = ?2 AND c.code = ?3
                   ORDER BY ifnull(e.semester_no, 0) DESC LIMIT 1),
                 ?3, ?4, ?5, ?6, ?7)",
    )?;
    for it in items {
        stmt.execute(params![
            scenario,
            student.0,
            it.course_code,
            it.label,
            it.credits,
            it.assumed_grade,
            i64::from(it.included)
        ])?;
    }
    Ok(())
}
