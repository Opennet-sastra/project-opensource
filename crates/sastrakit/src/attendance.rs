//! Attendance and hostel resources (portal resources 7, 25 and 3).
//!
//! * [`AttendanceSummary`] and [`AttendanceMonthly`] both read resource 7 (two tables on one
//!   page). Each fetches it on its own, so a full sync requests that page twice (G54: no
//!   response sharing between resources yet).
//! * [`AttendanceLogs`] reads resource 25 (absent details): one row per **absent** hour, stored
//!   with status [`ABSENT`]. Present hours are not on any page that works (the hour-wise pages
//!   return 404), so `attendance_logs` holds absences only.
//! * [`Hostel`] reads resource 3. A row also marks the student as a hosteler; an empty page
//!   clears the allocation but leaves the residence alone (no page states "day scholar").

use crate::registry::PortalResource;
use async_trait::async_trait;
use sastrakit_storage::{
    AttendanceLogRow, AttendanceMonthlyRow, AttendanceSummaryRow, ChangeSet, HostelRow, Residence,
    Resource, Store, StudentId, StudentRecord,
};
use swi_core::{FetchResult, Session};
use swi_portal::{
    modules::{
        absent_hours::{self, AbsentHour},
        attendance::{self, AttendanceReport},
        hostel::{self, HostelAllocation},
    },
    PortalClient,
};

/// Status stored for an absent hour from resource 25.
pub const ABSENT: &str = "A";

/// The stored current semester of `student`, so course-wise attendance lands on the same
/// enrollments as the current-semester course list. `None` until the profile is synced.
fn current_semester(store: &Store, student: StudentId) -> sastrakit_storage::Result<Option<u8>> {
    Ok(store
        .students()?
        .into_iter()
        .find(|s| s.id == student)
        .and_then(|s| s.current_semester))
}

/// Resource 7, course-wise table → `attendance_summary`.
pub(crate) struct AttendanceSummary;

#[async_trait]
impl PortalResource for AttendanceSummary {
    type Output = AttendanceReport;
    type Rows = Vec<AttendanceSummaryRow>;

    fn resource(&self) -> Resource {
        Resource::AttendanceSummary
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<AttendanceReport>> {
        client.fetch::<attendance::Attendance>(session).await
    }

    fn to_rows(&self, page: AttendanceReport) -> Self::Rows {
        summary_rows(page)
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        let semester = current_semester(store, student)?;
        store.replace_attendance_summary(student, semester, rows, content_hash)
    }
}

fn summary_rows(page: AttendanceReport) -> Vec<AttendanceSummaryRow> {
    page.courses
        .into_iter()
        .map(|c| AttendanceSummaryRow {
            course_code: c.course_code,
            course_title: c.title,
            total_hours: c.total_hours.value,
            present_hours: c.present_hours.value,
            absent_hours: c.absent_hours.value,
            portal_percentage: c
                .percentage
                .map(|p| p.value)
                .filter(|p| (0.0..=100.0).contains(p)),
        })
        .collect()
}

/// Resource 7, cumulative table → `attendance_monthly`.
pub(crate) struct AttendanceMonthly;

#[async_trait]
impl PortalResource for AttendanceMonthly {
    type Output = AttendanceReport;
    type Rows = Vec<AttendanceMonthlyRow>;

    fn resource(&self) -> Resource {
        Resource::AttendanceMonthly
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<AttendanceReport>> {
        client.fetch::<attendance::Attendance>(session).await
    }

    fn to_rows(&self, page: AttendanceReport) -> Self::Rows {
        monthly_rows(page)
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_attendance_monthly(student, rows, content_hash)
    }
}

fn monthly_rows(page: AttendanceReport) -> Vec<AttendanceMonthlyRow> {
    page.monthly
        .into_iter()
        .map(|m| AttendanceMonthlyRow {
            month: m.month.value,
            present_hours: m.present,
            absent_hours: m.absent,
            od_present_hours: m.od_present,
            od_absent_hours: m.od_absent,
            medical_hours: m.medical,
        })
        .collect()
}

/// Resource 25 (absent hours) → `attendance_logs`.
pub(crate) struct AttendanceLogs;

#[async_trait]
impl PortalResource for AttendanceLogs {
    type Output = Vec<AbsentHour>;
    type Rows = Vec<AttendanceLogRow>;

    fn resource(&self) -> Resource {
        Resource::AttendanceLogs
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Vec<AbsentHour>>> {
        client.fetch::<absent_hours::AbsentHours>(session).await
    }

    fn to_rows(&self, page: Vec<AbsentHour>) -> Self::Rows {
        log_rows(page)
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        store.replace_attendance_logs(student, rows, content_hash)
    }
}

/// One row per (date, hour); the table is unique on that pair, so a repeated portal row keeps
/// its first occurrence.
fn log_rows(page: Vec<AbsentHour>) -> Vec<AttendanceLogRow> {
    let mut seen = std::collections::HashSet::new();
    page.into_iter()
        .filter(|a| seen.insert((a.date.value, a.hour.value)))
        .map(|a| AttendanceLogRow {
            log_date: a.date.value,
            period_no: a.hour.value,
            course_code: Some(a.course_code),
            status: ABSENT.to_owned(),
        })
        .collect()
}

/// Resource 3 (room details) → `hostel_allocations` (+ residence).
pub(crate) struct Hostel;

#[async_trait]
impl PortalResource for Hostel {
    type Output = Vec<HostelAllocation>;
    type Rows = Option<HostelRow>;

    fn resource(&self) -> Resource {
        Resource::Hostel
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<Vec<HostelAllocation>>> {
        client.fetch::<hostel::Hostel>(session).await
    }

    fn to_rows(&self, page: Vec<HostelAllocation>) -> Self::Rows {
        hostel_row(page)
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        row: &Self::Rows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        let changes = store.replace_hostel(student, row.as_ref(), content_hash)?;
        if row.is_some() {
            if let Some(s) = store.students()?.into_iter().find(|s| s.id == student) {
                if s.residence != Some(Residence::Hosteler) {
                    store.upsert_student(&StudentRecord {
                        reg_number: s.reg_number,
                        residence: Some(Residence::Hosteler),
                        ..StudentRecord::default()
                    })?;
                }
            }
        }
        Ok(changes)
    }
}

/// The current allocation: the latest by date (the last row when dates are missing).
fn hostel_row(page: Vec<HostelAllocation>) -> Option<HostelRow> {
    page.into_iter()
        .enumerate()
        .max_by_key(|(i, a)| (a.allocated_on.as_ref().map(|d| d.value), *i))
        .map(|(_, a)| HostelRow {
            hostel_name: a.hostel_name,
            room_no: a.room_no,
            mess_name: a.mess_name,
            allocated_on: a.allocated_on.map(|d| d.value),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use swi_core::Raw;
    use swi_portal::modules::attendance::{CourseAttendance, MonthlyAttendance};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn maps_attendance_tables() {
        let report = AttendanceReport {
            courses: vec![CourseAttendance {
                course_code: "XYZ101R01".into(),
                base_code: "XYZ101".into(),
                title: Some("SAMPLE".into()),
                total_hours: Raw::new("10", 10),
                present_hours: Raw::new("9", 9),
                absent_hours: Raw::new("1", 1),
                percentage: Some(Raw::new("90", 90.0)),
            }],
            monthly: vec![MonthlyAttendance {
                month: Raw::new("Jul - 2030", "2030-07".into()),
                present: 9,
                absent: 1,
                od_present: Some(0),
                od_absent: None,
                medical: Some(0),
            }],
        };
        let s = summary_rows(report.clone());
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].course_code, "XYZ101R01");
        assert_eq!(
            (s[0].total_hours, s[0].present_hours, s[0].absent_hours),
            (10, 9, 1)
        );
        assert_eq!(s[0].portal_percentage, Some(90.0));
        let m = monthly_rows(report);
        assert_eq!(m[0].month, "2030-07");
        assert_eq!(m[0].od_absent_hours, None);
    }

    #[test]
    fn absent_hours_dedupe_on_date_and_period() {
        let hour = |day, h: u8, code: &str| AbsentHour {
            serial: None,
            date: Raw::new("x", d(2030, 2, day)),
            course_code: code.into(),
            base_code: code.into(),
            title: None,
            hour: Raw::new(h.to_string(), h),
        };
        let rows = log_rows(vec![hour(3, 2, "A1"), hour(3, 2, "B2"), hour(3, 3, "A1")]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].course_code.as_deref(), Some("A1"));
        assert_eq!(rows[0].status, ABSENT);
    }

    #[test]
    fn picks_latest_allocation() {
        let a = |name: &str, date: Option<NaiveDate>| HostelAllocation {
            hostel_name: Some(name.into()),
            room_no: None,
            allocated_on: date.map(|v| Raw::new("x", v)),
            mess_name: None,
        };
        assert_eq!(hostel_row(vec![]), None);
        let row = hostel_row(vec![
            a("new", Some(d(2030, 7, 1))),
            a("old", Some(d(2029, 7, 1))),
        ]);
        assert_eq!(row.unwrap().hostel_name.as_deref(), Some("new"));
    }

    #[test]
    fn hostel_write_marks_hosteler() {
        let store = Store::open_in_memory().unwrap();
        let id = store
            .upsert_student(&StudentRecord {
                reg_number: "000000001".into(),
                ..StudentRecord::default()
            })
            .unwrap();
        let row = Some(HostelRow {
            hostel_name: Some("Block".into()),
            ..HostelRow::default()
        });
        Hostel.write(&store, id, &row, "h1").unwrap();
        let s = store.student("000000001").unwrap().unwrap();
        assert_eq!(s.residence, Some(Residence::Hosteler));
        assert!(store.hostel(id).unwrap().is_some());
        Hostel.write(&store, id, &None, "h2").unwrap();
        assert!(store.hostel(id).unwrap().is_none());
        let s = store.student("000000001").unwrap().unwrap();
        assert_eq!(
            s.residence,
            Some(Residence::Hosteler),
            "empty page keeps residence"
        );
    }
}
