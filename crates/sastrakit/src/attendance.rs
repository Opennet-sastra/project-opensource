//! Attendance and hostel resources (portal resources 7, 25 and 3).
//!
//! * [`AttendanceSummary`] and [`AttendanceMonthly`] both read resource 7 (two tables on one
//!   page). Each fetches it on its own, so a full sync requests that page twice (G54: no
//!   response sharing between resources yet).
//! * [`AttendanceLogs`] reads the hour-wise grid (`academy/studentHourWiseAttendance.jsp`, both
//!   portals): **every** marked hour with its raw status (`P`, `A`, ...). Resource 25 (absent
//!   details) is read too: it adds the course code to the hours it lists, and is the fallback
//!   source (absences only, status [`ABSENT`]) when the grid fails. See [`merge_logs`].
//! * [`Hostel`] reads resource 3. A row also marks the student as a hosteler; an empty page
//!   clears the allocation but leaves the residence alone (no page states "day scholar").
//! * [`HostelLogs`] reads the hostel check-in/out log through the hostel attendance page's
//!   read-only date-filter POST (student portal only), for [`HostelLogRange`] (default: the
//!   current semester, IST). It replaces the stored logs **within that range only**, so earlier
//!   semesters stay. Times are stored to the minute (the schema's `HH:MM`); entries of the same
//!   date and minute keep the first one, and entries outside the range are dropped.

use crate::registry::PortalResource;
use async_trait::async_trait;
use chrono::{NaiveDate, Timelike};
use sastrakit_storage::{
    AttendanceLogRow, AttendanceMonthlyRow, AttendanceSummaryRow, ChangeSet, HostelLogRow,
    HostelRow, Residence, Resource, Store, StudentId, StudentRecord,
};
use serde::Serialize;
use std::collections::HashSet;
use swi_core::{Error as PortalError, FetchResult, Session};
use swi_portal::{
    modules::{
        absent_hours::{self, AbsentHour},
        attendance::{self, AttendanceReport},
        hostel::{self, HostelAllocation},
        hostel_attendance::{self, HostelLogEntry},
        hour_wise::{self, HourWiseReport},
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

/// The two pages behind `attendance_logs`. `None` = that page was empty or failed (see
/// [`combine_sources`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LogSources {
    /// Hour-wise grid.
    grid: Option<HourWiseReport>,
    /// Resource 25 rows.
    absences: Option<Vec<AbsentHour>>,
}

/// Hour-wise grid (+ resource 25) → `attendance_logs`.
pub(crate) struct AttendanceLogs;

#[async_trait]
impl PortalResource for AttendanceLogs {
    type Output = LogSources;
    type Rows = Vec<AttendanceLogRow>;

    fn resource(&self) -> Resource {
        Resource::AttendanceLogs
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<LogSources>> {
        let grid = client
            .fetch::<hour_wise::HourWiseAttendance>(session)
            .await?;
        if matches!(grid.error(), Some(PortalError::SessionExpired)) {
            return Ok(FetchResult::failed(PortalError::SessionExpired));
        }
        let absences = client.fetch::<absent_hours::AbsentHours>(session).await?;
        Ok(combine_sources(grid, absences))
    }

    fn to_rows(&self, sources: LogSources) -> Self::Rows {
        merge_logs(sources)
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

/// Combine the two page results:
///
/// * a session expiry on either page fails the whole resource (so the engine re-logs in);
/// * both pages failed → the grid's error (nothing is overwritten);
/// * one page failed → the other alone (grid only: no course codes; resource 25 only: absences
///   only, the pre-grid behaviour);
/// * both empty → `Empty`.
pub(crate) fn combine_sources(
    grid: FetchResult<HourWiseReport>,
    absences: FetchResult<Vec<AbsentHour>>,
) -> FetchResult<LogSources> {
    fn split<T>(r: FetchResult<T>) -> Result<Option<T>, PortalError> {
        match r {
            FetchResult::Fresh(v) => Ok(Some(v)),
            FetchResult::Empty => Ok(None),
            FetchResult::Failed { error, .. } => Err(error),
        }
    }
    match (split(grid), split(absences)) {
        (Err(PortalError::SessionExpired), _) | (_, Err(PortalError::SessionExpired)) => {
            FetchResult::failed(PortalError::SessionExpired)
        }
        (Err(e), Err(_)) => FetchResult::failed(e),
        (Ok(None), Ok(None) | Err(_)) | (Err(_), Ok(None)) => FetchResult::Empty,
        (grid, absences) => FetchResult::Fresh(LogSources {
            grid: grid.ok().flatten(),
            absences: absences.ok().flatten(),
        }),
    }
}

/// Rows for `attendance_logs`, sorted by (date, period):
///
/// * every marked hour of the grid, with its raw symbol as status;
/// * the course code from resource 25 where it lists the same (date, period);
/// * resource-25 hours the grid does not have (or all of them when the grid failed), as
///   [`ABSENT`].
///
/// When both pages mark an hour, the grid's status wins.
pub(crate) fn merge_logs(sources: LogSources) -> Vec<AttendanceLogRow> {
    let absences = log_rows(sources.absences.unwrap_or_default());
    let mut rows: std::collections::BTreeMap<(chrono::NaiveDate, u8), AttendanceLogRow> =
        std::collections::BTreeMap::new();
    if let Some(grid) = &sources.grid {
        for (date, mark) in grid.marks() {
            rows.entry((date, mark.period))
                .or_insert_with(|| AttendanceLogRow {
                    log_date: date,
                    period_no: mark.period,
                    course_code: None,
                    status: mark.raw.clone(),
                });
        }
    }
    for a in absences {
        let entry = rows
            .entry((a.log_date, a.period_no))
            .or_insert_with(|| a.clone());
        if entry.course_code.is_none() {
            entry.course_code = a.course_code;
        }
    }
    rows.into_values().collect()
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

/// Which dates [`HostelLogs`] asks the portal for, set with
/// [`KitConfig::hostel_log_range`](crate::KitConfig::hostel_log_range).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostelLogRange {
    /// The semester containing today (IST): 1 January – 30 June or 1 July – 31 December.
    #[default]
    CurrentSemester,
    /// A fixed range (inclusive). `from` after `to` fails the resource as a configuration
    /// error.
    Fixed {
        /// First day.
        from: NaiveDate,
        /// Last day.
        to: NaiveDate,
    },
}

impl HostelLogRange {
    /// The concrete range on `today` (IST).
    pub fn resolve(self, today: NaiveDate) -> (NaiveDate, NaiveDate) {
        match self {
            Self::CurrentSemester => hostel_attendance::semester_range(today),
            Self::Fixed { from, to } => (from, to),
        }
    }
}

/// The log entries of one requested range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LogPage {
    from: NaiveDate,
    to: NaiveDate,
    entries: Vec<HostelLogEntry>,
}

/// Rows for one range. `range` is always set by [`HostelLogs`]; `Default` (no range) is only
/// what the registry would store for an `Empty` page, which this resource never returns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct LogRows {
    range: Option<(NaiveDate, NaiveDate)>,
    rows: Vec<HostelLogRow>,
}

/// Hostel check-in/out log (`academy/HostelAttendanceInner.jsp`, student portal) →
/// `hostel_logs`, replaced within the requested range.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HostelLogs {
    pub(crate) range: HostelLogRange,
}

#[async_trait]
impl PortalResource for HostelLogs {
    type Output = LogPage;
    type Rows = LogRows;

    fn resource(&self) -> Resource {
        Resource::HostelLogs
    }

    async fn fetch(
        &self,
        client: &PortalClient,
        session: &Session,
    ) -> swi_core::Result<FetchResult<LogPage>> {
        let (from, to) = self.range.resolve(hostel_attendance::today_ist());
        let page = |entries| LogPage { from, to, entries };
        Ok(match client.hostel_attendance(session, from, to).await? {
            FetchResult::Fresh(entries) => FetchResult::Fresh(page(entries)),
            // Keep the range: an empty range still clears what was stored for it.
            FetchResult::Empty => FetchResult::Fresh(page(Vec::new())),
            FetchResult::Failed { error, .. } => FetchResult::failed(error),
        })
    }

    fn to_rows(&self, page: LogPage) -> LogRows {
        hostel_log_rows(page)
    }

    fn write(
        &self,
        store: &Store,
        student: StudentId,
        rows: &LogRows,
        content_hash: &str,
    ) -> sastrakit_storage::Result<ChangeSet> {
        match rows.range {
            Some((from, to)) => {
                store.replace_hostel_logs_in_range(student, from, to, &rows.rows, content_hash)
            }
            None => store.replace_hostel_logs(student, &rows.rows, content_hash),
        }
    }
}

/// Entries → rows: time to the minute, the first entry of a (date, minute) kept, entries
/// outside the range dropped.
fn hostel_log_rows(page: LogPage) -> LogRows {
    let mut seen = HashSet::new();
    let rows = page
        .entries
        .into_iter()
        .filter(|e| (page.from..=page.to).contains(&e.date.value))
        .map(|e| HostelLogRow {
            log_date: e.date.value,
            log_time: e
                .time
                .and_then(|t| t.value.with_second(0))
                .and_then(|t| t.with_nanosecond(0)),
            direction: e.status,
        })
        .filter(|r| seen.insert((r.log_date, r.log_time)))
        .collect();
    LogRows {
        range: Some((page.from, page.to)),
        rows,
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
        let rows = log_rows(vec![
            absent(3, 2, "A1"),
            absent(3, 2, "B2"),
            absent(3, 3, "A1"),
        ]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].course_code.as_deref(), Some("A1"));
        assert_eq!(rows[0].status, ABSENT);
    }

    fn grid(marks: &[(u32, u8, &str)]) -> HourWiseReport {
        use swi_portal::modules::hour_wise::{HourMark, HourStatus, HourWiseDay, HourWiseSummary};
        let mut days: Vec<HourWiseDay> = Vec::new();
        for &(day, period, raw) in marks {
            let date = d(2030, 2, day);
            let mark = HourMark {
                period,
                status: HourStatus::from_symbol(raw),
                raw: raw.into(),
            };
            match days.iter_mut().find(|x| x.date.value == date) {
                Some(x) => x.hours.push(mark),
                None => days.push(HourWiseDay {
                    date: Raw::new("x", date),
                    hours: vec![mark],
                }),
            }
        }
        HourWiseReport {
            days,
            summary: HourWiseSummary::default(),
        }
    }

    fn absent(day: u32, h: u8, code: &str) -> AbsentHour {
        AbsentHour {
            serial: None,
            date: Raw::new("x", d(2030, 2, day)),
            course_code: code.into(),
            base_code: code.into(),
            title: None,
            hour: Raw::new(h.to_string(), h),
        }
    }

    #[test]
    fn grid_rows_get_course_codes_from_resource_25() {
        let rows = merge_logs(LogSources {
            grid: Some(grid(&[(4, 2, "P"), (4, 1, "A"), (3, 5, "OD")])),
            absences: Some(vec![absent(4, 1, "XYZ101"), absent(2, 7, "XYZ202")]),
        });
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.log_date,
                    r.period_no,
                    r.status.as_str(),
                    r.course_code.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (d(2030, 2, 2), 7, "A", Some("XYZ202")),
                (d(2030, 2, 3), 5, "OD", None),
                (d(2030, 2, 4), 1, "A", Some("XYZ101")),
                (d(2030, 2, 4), 2, "P", None),
            ]
        );
        // Fallback: resource 25 alone.
        let only = merge_logs(LogSources {
            grid: None,
            absences: Some(vec![absent(4, 1, "XYZ101")]),
        });
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].status, ABSENT);
    }

    #[test]
    fn combining_page_results() {
        use swi_core::Error;
        let layout = || Error::LayoutChanged {
            page: "p".into(),
            detail: "d".into(),
        };
        let g = || FetchResult::Fresh(grid(&[(4, 1, "P")]));
        let a = || FetchResult::Fresh(vec![absent(4, 1, "X")]);
        assert!(matches!(
            combine_sources(g(), FetchResult::failed(Error::SessionExpired)),
            FetchResult::Failed {
                error: Error::SessionExpired,
                ..
            }
        ));
        assert!(matches!(
            combine_sources(
                FetchResult::failed(layout()),
                FetchResult::failed(Error::SessionExpired)
            ),
            FetchResult::Failed {
                error: Error::SessionExpired,
                ..
            }
        ));
        assert!(matches!(
            combine_sources(FetchResult::failed(layout()), FetchResult::failed(layout())),
            FetchResult::Failed {
                error: Error::LayoutChanged { .. },
                ..
            }
        ));
        assert_eq!(
            combine_sources(FetchResult::Empty, FetchResult::Empty),
            FetchResult::Empty
        );
        assert_eq!(
            combine_sources(FetchResult::failed(layout()), FetchResult::Empty),
            FetchResult::Empty
        );
        let FetchResult::Fresh(s) = combine_sources(FetchResult::failed(layout()), a()) else {
            panic!("fallback to resource 25");
        };
        assert!(s.grid.is_none() && s.absences.is_some());
        let FetchResult::Fresh(s) = combine_sources(g(), FetchResult::failed(layout())) else {
            panic!("grid alone");
        };
        assert!(s.grid.is_some() && s.absences.is_none());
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

    #[test]
    fn hostel_log_range_and_rows() {
        assert_eq!(
            HostelLogRange::CurrentSemester.resolve(d(2026, 12, 2)),
            (d(2026, 7, 1), d(2026, 12, 31))
        );
        assert_eq!(
            HostelLogRange::Fixed {
                from: d(2026, 1, 5),
                to: d(2026, 1, 9)
            }
            .resolve(d(2030, 1, 1)),
            (d(2026, 1, 5), d(2026, 1, 9))
        );
        let entry = |day: u32, time: &str, status: &str| HostelLogEntry {
            date: Raw::new("x", d(2026, 7, day)),
            time: swi_portal::parse::parse_time(time).map(|t| Raw::new(time, t)),
            status: status.into(),
        };
        let rows = hostel_log_rows(LogPage {
            from: d(2026, 7, 2),
            to: d(2026, 7, 3),
            entries: vec![
                entry(1, "21:00", "IN"),
                entry(2, "21:00:59", "IN"),
                entry(2, "21:00:05", "OUT"),
                entry(3, "", "Absent"),
            ],
        });
        assert_eq!(rows.range, Some((d(2026, 7, 2), d(2026, 7, 3))));
        assert_eq!(rows.rows.len(), 2);
        assert_eq!(
            rows.rows[0].log_time,
            chrono::NaiveTime::from_hms_opt(21, 0, 0)
        );
        assert_eq!(rows.rows[0].direction, "IN");
        assert_eq!(rows.rows[1].log_time, None);
    }
}
