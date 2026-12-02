//! Store-level tests (in-memory databases).

use chrono::{NaiveDate, NaiveTime};

use crate::store::{rerun_migrations, wipe_order};
use crate::*;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn setup() -> (Store, StudentId) {
    let store = Store::open_in_memory().unwrap();
    let id = store
        .upsert_student(&StudentRecord {
            reg_number: "123456789".into(),
            name: Some("Test Student".into()),
            current_semester: Some(5),
            residence: Some(Residence::Hosteler),
            ..Default::default()
        })
        .unwrap();
    (store, id)
}

fn mark(code: &str, component: &str, raw: &str) -> InternalMarkRow {
    InternalMarkRow {
        course_code: code.into(),
        course_title: Some(format!("Title of {code}")),
        component: component.into(),
        raw_text: raw.into(),
        marks_obtained: raw.parse().ok(),
        max_marks: Some(20.0),
    }
}

fn replace_marks(store: &Store, s: StudentId, rows: &[InternalMarkRow]) -> ChangeSet {
    store
        .replace_internal_marks(s, None, rows, &content_hash(rows).unwrap())
        .unwrap()
}

fn count(store: &Store, table: &str) -> i64 {
    store
        .conn()
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn migration_applies_on_fresh_db() {
    let store = Store::open_in_memory().unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(count(&store, "grade_scale"), 8);
    let fk: i64 = store
        .conn()
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 1);
}

#[test]
fn migrations_are_idempotent() {
    let (store, s) = setup();
    rerun_migrations(&store).unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(count(&store, "grade_scale"), 8);
    assert!(store.student("123456789").unwrap().is_some());
    let _ = s;
}

#[test]
fn file_db_reopens_and_uses_wal() {
    let dir = std::env::temp_dir().join(format!("sastrakit-storage-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("db.sqlite");
    {
        let store = Store::open(&path).unwrap();
        store
            .upsert_student(&StudentRecord {
                reg_number: "1".into(),
                name: Some("x".into()),
                ..Default::default()
            })
            .unwrap();
        let mode: String = store
            .conn()
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }
    let store = Store::open(&path).unwrap();
    assert!(store.student("1").unwrap().is_some());
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn newer_schema_is_rejected() {
    let dir = std::env::temp_dir().join(format!("sastrakit-storage-new-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("db.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
    }
    assert!(matches!(
        Store::open(&path),
        Err(Error::SchemaTooNew { found: 99, .. })
    ));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn upsert_student_keeps_optional_fields() {
    let (store, s) = setup();
    let again = store
        .upsert_student(&StudentRecord {
            reg_number: "123456789".into(),
            name: Some("Renamed".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(again, s);
    let st = store.student("123456789").unwrap().unwrap();
    assert_eq!(st.name.as_deref(), Some("Renamed"));
    assert_eq!(st.current_semester, Some(5));
    assert_eq!(st.residence, Some(Residence::Hosteler));
}

#[test]
fn same_hash_twice_is_unchanged() {
    let (store, s) = setup();
    let rows = vec![mark("CSE307R01", "Mid-term 1", "17")];
    let first = replace_marks(&store, s, &rows);
    assert!(first.baseline && !first.unchanged);
    assert_eq!(first.inserted, vec!["CSE307R01::Mid-term 1".to_owned()]);
    let second = replace_marks(&store, s, &rows);
    assert!(second.unchanged);
    assert!(second.is_empty());
    assert!(
        store.unseen_changes(s).unwrap().is_empty(),
        "baseline records no events"
    );
}

#[test]
fn changed_rows_produce_change_events() {
    let (store, s) = setup();
    replace_marks(
        &store,
        s,
        &[
            mark("CSE307R01", "Mid-term 1", "17"),
            mark("CSE307R01", "Assignment", ""),
        ],
    );
    let set = replace_marks(
        &store,
        s,
        &[
            mark("CSE307R01", "Mid-term 1", "17"),
            mark("CSE307R01", "Assignment", "8"),
            mark("CSE307R01", "Mid-term 2", "AB"),
        ],
    );
    assert!(!set.baseline);
    assert_eq!(set.inserted, vec!["CSE307R01::Mid-term 2".to_owned()]);
    assert_eq!(set.changed, vec!["CSE307R01::Assignment".to_owned()]);
    assert_eq!(set.removed, Vec::<String>::new());

    let events = store.unseen_changes(s).unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].kind, ChangeKind::Changed);
    assert_eq!(events[1].kind, ChangeKind::Added);
    assert_eq!(events[1].summary, "Mid-term 2 in Title of CSE307R01");
    assert_eq!(events[1].resource, Resource::InternalMarks);

    // AB is kept as text, never coerced to 0.
    let marks = store.internal_marks(s).unwrap();
    let mid2 = marks.iter().find(|m| m.component == "Mid-term 2").unwrap();
    assert_eq!(mid2.raw_text, "AB");
    assert_eq!(mid2.marks_obtained, None);
    assert_eq!(mid2.base_code, "CSE307");
    assert_eq!(mid2.item_key, "CSE307R01::Mid-term 2");

    assert_eq!(
        store
            .mark_resource_seen(s, Resource::InternalMarks)
            .unwrap(),
        2
    );
    assert_eq!(store.unseen_changes(s).unwrap(), vec![]);
}

#[test]
fn title_only_change_is_not_a_change() {
    let (store, s) = setup();
    replace_marks(&store, s, &[mark("CSE307R01", "Mid-term 1", "17")]);
    let mut row = mark("CSE307R01", "Mid-term 1", "17");
    row.course_title = Some("Renamed".into());
    let set = replace_marks(&store, s, &[row]);
    assert!(!set.unchanged);
    assert!(set.is_empty());
    assert_eq!(
        store.internal_marks(s).unwrap()[0].course_title.as_deref(),
        Some("Renamed")
    );
}

#[test]
fn removed_fee_and_new_due_are_recorded() {
    let (store, s) = setup();
    let due = |key: &str, amount: i64, date: Option<NaiveDate>| FeeDueRow {
        demand_key: key.into(),
        source: Some("sastra".into()),
        fee_type: format!("Fee {key}"),
        amount_paise: amount,
        due_date: date,
        status: Some("pending".into()),
        ..Default::default()
    };
    let v1 = vec![due("tuition", 100_000, Some(d(2026, 12, 15)))];
    store
        .replace_fee_dues(s, Resource::FeeDuesSastra, &v1, &content_hash(&v1).unwrap())
        .unwrap();
    let v2 = vec![due("hostel", 50_050, None)];
    let set = store
        .replace_fee_dues(s, Resource::FeeDuesSastra, &v2, &content_hash(&v2).unwrap())
        .unwrap();
    assert_eq!(set.inserted, vec!["hostel".to_owned()]);
    assert_eq!(set.removed, vec!["tuition".to_owned()]);
    let events = store.unseen_changes(s).unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].summary, "Fee hostel: ₹500.50");
    assert_eq!(events[1].kind, ChangeKind::Removed);
    let n = store.mark_changes_seen(&[events[0].id]).unwrap();
    assert_eq!(n, 1);
    assert_eq!(store.unseen_changes(s).unwrap().len(), 1);
    assert_eq!(store.fees(s).unwrap().dues[0].amount_paise, 50_050);
}

#[test]
fn fee_columns_from_0005_round_trip() {
    let (store, s) = setup();
    let dues = vec![FeeDueRow {
        demand_key: "sastra:1".into(),
        source: Some("sastra".into()),
        fee_type: "Tuition Fees".into(),
        amount_paise: 100,
        semester: Some(3),
        ..Default::default()
    }];
    store
        .replace_fee_dues(
            s,
            Resource::FeeDuesSastra,
            &dues,
            &content_hash(&dues).unwrap(),
        )
        .unwrap();
    let receipts = vec![ReceiptRow {
        receipt_no: "c-1".into(),
        amount_paise: 200,
        source: Some("hostel".into()),
        category: Some("mess".into()),
        semester: Some(2),
        ..Default::default()
    }];
    store
        .replace_payment_receipts(s, &receipts, &content_hash(&receipts).unwrap())
        .unwrap();
    let fees = store.fees(s).unwrap();
    assert_eq!(fees.dues[0].semester, Some(3));
    assert_eq!(fees.receipts[0].source.as_deref(), Some("hostel"));
    assert_eq!(fees.receipts[0].category.as_deref(), Some("mess"));
    assert_eq!(fees.receipts[0].semester, Some(2));
    // A re-sync with the same rows is unchanged.
    let set = store
        .replace_payment_receipts(s, &receipts, &content_hash(&receipts).unwrap())
        .unwrap();
    assert!(set.inserted.is_empty() && set.removed.is_empty());
}

#[test]
fn fee_dues_are_replaced_per_source() {
    let (store, s) = setup();
    let due = |source: &str, key: &str| FeeDueRow {
        demand_key: format!("{source}:{key}"),
        source: Some(source.into()),
        fee_type: key.into(),
        amount_paise: 100,
        ..Default::default()
    };
    let sastra = vec![due("sastra", "tuition"), due("sastra", "exam")];
    let hostel = vec![due("hostel", "mess")];
    let write = |r: Resource, rows: &[FeeDueRow]| {
        store
            .replace_fee_dues(s, r, rows, &content_hash(&rows).unwrap())
            .unwrap()
    };
    write(Resource::FeeDuesSastra, &sastra);
    write(Resource::FeeDuesHostel, &hostel);
    assert_eq!(store.fees(s).unwrap().dues.len(), 3);
    // An empty hostel tab clears only the hostel dues.
    let set = write(Resource::FeeDuesHostel, &[]);
    assert_eq!(set.removed, vec!["hostel:mess".to_owned()]);
    let keys: Vec<String> = store
        .fees(s)
        .unwrap()
        .dues
        .into_iter()
        .map(|d| d.demand_key)
        .collect();
    assert_eq!(keys, ["sastra:tuition", "sastra:exam"]);
    // A sastra re-sync diffs against sastra rows only (no "removed" for other sources).
    write(Resource::FeeDuesHostel, &hostel);
    let set = write(Resource::FeeDuesSastra, &sastra[..1]);
    assert_eq!(set.removed, vec!["sastra:exam".to_owned()]);
    assert_eq!(set.inserted, Vec::<String>::new());
    // Each source has its own sync_state row.
    let status = store.sync_status(s).unwrap();
    for r in [Resource::FeeDuesSastra, Resource::FeeDuesHostel] {
        assert!(status
            .iter()
            .any(|x| x.resource == r && x.last_success_at.is_some()));
    }
    // A row of another source is refused (it would never be cleared by its own tab).
    let err = store
        .replace_fee_dues(s, Resource::FeeDuesSastra, &hostel, "x")
        .unwrap_err();
    assert!(matches!(err, Error::OutOfScope { .. }));
    assert_eq!(store.fees(s).unwrap().dues.len(), 2);
}

#[test]
fn fee_due_resources_map_to_sources() {
    for r in Resource::FEE_DUES {
        let source = r.fee_due_source().unwrap();
        assert_eq!(Resource::fee_dues_for_source(source), Some(r));
        assert!(r.emits_changes());
    }
    assert_eq!(Resource::Grades.fee_due_source(), None);
    assert_eq!(Resource::fee_dues_for_source("arg_9"), None);
    // SRC / Chennai Campus are other campuses: not synced.
    assert_eq!(Resource::fee_dues_for_source("src"), None);
    assert_eq!(Resource::fee_dues_for_source("chennai_campus"), None);
}

#[test]
fn hostel_logs_are_replaced_within_the_range() {
    let (store, s) = setup();
    let log = |m: u32, day: u32, dir: &str| HostelLogRow {
        log_date: d(2026, m, day),
        log_time: NaiveTime::from_hms_opt(21, 0, 0),
        direction: dir.into(),
    };
    let first_half = vec![log(1, 10, "In"), log(6, 30, "Out")];
    store
        .replace_hostel_logs_in_range(
            s,
            d(2026, 1, 1),
            d(2026, 6, 30),
            &first_half,
            &content_hash(&first_half).unwrap(),
        )
        .unwrap();
    let second_half = vec![log(7, 1, "In")];
    store
        .replace_hostel_logs_in_range(
            s,
            d(2026, 7, 1),
            d(2026, 12, 31),
            &second_half,
            &content_hash(&second_half).unwrap(),
        )
        .unwrap();
    assert_eq!(store.hostel_logs(s).unwrap().len(), 3);
    // Re-fetching the second half with no rows keeps the first half.
    let set = store
        .replace_hostel_logs_in_range(s, d(2026, 7, 1), d(2026, 12, 31), &[], "empty")
        .unwrap();
    assert_eq!(set.removed.len(), 1);
    assert_eq!(store.hostel_logs(s).unwrap().len(), 2);
    // Rows outside the range are refused.
    let err = store
        .replace_hostel_logs_in_range(s, d(2026, 7, 1), d(2026, 12, 31), &first_half, "y")
        .unwrap_err();
    assert!(matches!(err, Error::OutOfScope { .. }));
    assert_eq!(store.hostel_logs(s).unwrap().len(), 2);
}

#[test]
fn failure_keeps_data() {
    let (store, s) = setup();
    let rows = vec![AttendanceSummaryRow {
        course_code: "CSE307R01".into(),
        course_title: Some("DS".into()),
        total_hours: 40,
        present_hours: 36,
        absent_hours: 4,
        portal_percentage: Some(90.0),
    }];
    store
        .replace_attendance_summary(s, None, &rows, &content_hash(&rows).unwrap())
        .unwrap();
    store
        .record_sync_failure(
            Some(s),
            Resource::AttendanceSummary,
            SyncFailure::NetworkError,
            "timeout",
        )
        .unwrap();
    let att = store.attendance_summary(s).unwrap();
    assert_eq!(att.len(), 1);
    assert_eq!(att[0].present_hours, 36);
    assert_eq!(att[0].semester_no, Some(5));

    let status = store.sync_status(s).unwrap();
    let st = status
        .iter()
        .find(|x| x.resource == Resource::AttendanceSummary)
        .unwrap();
    assert_eq!(st.freshness, Freshness::Failed);
    assert_eq!(st.last_status.as_deref(), Some("network_error"));
    assert!(st.last_success_at.is_some());
    assert_eq!(st.row_count, Some(1));
    let never = status
        .iter()
        .find(|x| x.resource == Resource::Grades)
        .unwrap();
    assert_eq!(never.freshness, Freshness::Never);
    assert_eq!(status.len(), Resource::ALL.len());

    // A later success flips it back to fresh.
    let rows2 = vec![AttendanceSummaryRow {
        present_hours: 37,
        total_hours: 41,
        ..rows[0].clone()
    }];
    store
        .replace_attendance_summary(s, None, &rows2, &content_hash(&rows2).unwrap())
        .unwrap();
    let st = store.sync_status(s).unwrap();
    let st = st
        .iter()
        .find(|x| x.resource == Resource::AttendanceSummary)
        .unwrap();
    assert_eq!(st.freshness, Freshness::Fresh);
    let later = store
        .sync_status_at(s, st.last_success_at.unwrap() + 7 * 3600)
        .unwrap();
    let later = later
        .iter()
        .find(|x| x.resource == Resource::AttendanceSummary)
        .unwrap();
    assert_eq!(later.freshness, Freshness::Stale);
    // Attendance does not toast.
    assert_eq!(store.unseen_changes(s).unwrap(), vec![]);
}

#[test]
fn empty_result_is_status_empty() {
    let (store, s) = setup();
    let rows: Vec<ExamRow> = vec![];
    let set = store
        .replace_exam_schedule(s, None, &rows, &content_hash(&rows).unwrap())
        .unwrap();
    assert!(set.is_empty());
    let st = store.sync_status(s).unwrap();
    let st = st
        .iter()
        .find(|x| x.resource == Resource::ExamSchedule)
        .unwrap();
    assert_eq!(st.last_status.as_deref(), Some("empty"));
    assert_eq!(st.freshness, Freshness::Fresh);
}

struct XorVault;

impl Vault for XorVault {
    fn encrypt(&self, plaintext: &[u8]) -> Result<Sealed, VaultError> {
        Ok(Sealed {
            ciphertext: plaintext.iter().map(|b| b ^ 0x5a).collect(),
            nonce: vec![1, 2, 3],
            key_alias: "test".into(),
        })
    }
    fn decrypt(&self, sealed: &Sealed) -> Result<Vec<u8>, VaultError> {
        Ok(sealed.ciphertext.iter().map(|b| b ^ 0x5a).collect())
    }
}

#[allow(clippy::too_many_lines)] // one write per resource, linear
fn populate_everything(store: &Store, s: StudentId) {
    let h = |v: &dyn erased::Hashable| v.hash();
    let courses = vec![CourseRow {
        course_code: "CSE307R01".into(),
        course_title: Some("DS".into()),
        credits: Some(4),
        category: Some("core".into()),
        section: Some("A".into()),
        faculty_name: Some("Dr. X".into()),
        ..Default::default()
    }];
    store
        .replace_courses(s, None, &courses, &h(&courses))
        .unwrap();
    let att = vec![AttendanceSummaryRow {
        course_code: "CSE307R01".into(),
        total_hours: 10,
        present_hours: 9,
        absent_hours: 1,
        ..Default::default()
    }];
    store
        .replace_attendance_summary(s, None, &att, &h(&att))
        .unwrap();
    let logs = vec![AttendanceLogRow {
        log_date: d(2026, 11, 3),
        period_no: 2,
        course_code: Some("CSE307R01".into()),
        status: "A".into(),
    }];
    store.replace_attendance_logs(s, &logs, &h(&logs)).unwrap();
    let monthly = vec![AttendanceMonthlyRow {
        month: "2026-11".into(),
        present_hours: 20,
        absent_hours: 2,
        ..Default::default()
    }];
    store
        .replace_attendance_monthly(s, &monthly, &h(&monthly))
        .unwrap();
    let marks = vec![mark("CSE307R01", "Mid-term 1", "17")];
    store
        .replace_internal_marks(s, None, &marks, &h(&marks))
        .unwrap();
    let grades = vec![GradeRow {
        course_code: "MAT101R01".into(),
        semester_no: 1,
        exam_session: "NOV 2024".into(),
        grade: "A+".into(),
        credits: Some(4),
        ..Default::default()
    }];
    store.replace_grades(s, &grades, &h(&grades)).unwrap();
    let results = vec![SemesterResultRow {
        semester_no: 1,
        sgpa: Some(9.1),
        cgpa: Some(9.1),
    }];
    store
        .replace_semester_results(s, &results, &h(&results))
        .unwrap();
    let tt = vec![TimetableSlotRow {
        course_code: "CSE307R01".into(),
        day_of_week: 1,
        period_no: 1,
        venue: Some("VKJ 101".into()),
        ..Default::default()
    }];
    store.replace_timetable(s, None, &tt, &h(&tt)).unwrap();
    let exams = vec![ExamRow {
        course_code: "CSE307R01".into(),
        exam_type: "End semester".into(),
        exam_date: Some(d(2026, 12, 8)),
        start_time: NaiveTime::from_hms_opt(10, 0, 0),
        ..Default::default()
    }];
    store
        .replace_exam_schedule(s, None, &exams, &h(&exams))
        .unwrap();
    let hostel = HostelRow {
        hostel_name: Some("Vinaya".into()),
        ..Default::default()
    };
    store.replace_hostel(s, Some(&hostel), "h").unwrap();
    let hlogs = vec![HostelLogRow {
        log_date: d(2026, 11, 1),
        log_time: NaiveTime::from_hms_opt(21, 5, 0),
        direction: "In".into(),
    }];
    store.replace_hostel_logs(s, &hlogs, &h(&hlogs)).unwrap();
    let dues = vec![FeeDueRow {
        demand_key: "k".into(),
        source: Some("sastra".into()),
        fee_type: "Tuition".into(),
        amount_paise: 1,
        ..Default::default()
    }];
    store
        .replace_fee_dues(s, Resource::FeeDuesSastra, &dues, &h(&dues))
        .unwrap();
    let dues2 = vec![FeeDueRow {
        amount_paise: 2,
        ..dues[0].clone()
    }];
    store
        .replace_fee_dues(s, Resource::FeeDuesSastra, &dues2, &h(&dues2))
        .unwrap();
    let rec = vec![ReceiptRow {
        receipt_no: "R1".into(),
        amount_paise: 1,
        ..Default::default()
    }];
    store.replace_payment_receipts(s, &rec, &h(&rec)).unwrap();
    let ann = vec![AnnouncementRow {
        url: "https://sastra.edu/a".into(),
        kind: "alert".into(),
        title: "Holiday".into(),
        published_on: Some(d(2026, 11, 30)),
    }];
    store.replace_announcements(&ann, &h(&ann)).unwrap();
    let cal = vec![CalendarEventRow {
        event: "CIA I".into(),
        start_date: Some(d(2026, 9, 1)),
        ..Default::default()
    }];
    store.replace_calendar(&cal, &h(&cal)).unwrap();
    let mess = vec![MessMenuRow {
        mess_name: "Boys Mess".into(),
        menu_date: d(2026, 12, 1),
        meal: "lunch".into(),
        items: vec!["Rice".into(), "Sambar".into()],
    }];
    store.replace_mess_menu(&mess, &h(&mess)).unwrap();
    let periods = vec![PeriodTimeRow {
        period_no: 1,
        start_time: NaiveTime::from_hms_opt(8, 45, 0).unwrap(),
        end_time: NaiveTime::from_hms_opt(9, 45, 0).unwrap(),
    }];
    store.replace_period_times(&periods, &h(&periods)).unwrap();
    let cur = vec![CurriculumRow {
        school: "SOC".into(),
        program: "B.Tech CSE".into(),
        semester_no: 1,
        course_code: "MAT101R01".into(),
        ..Default::default()
    }];
    store.replace_curriculum(&cur, &h(&cur)).unwrap();
    store
        .upsert_file(&FileRecord {
            course_code: Some("CSE307R01".into()),
            source_url: "https://x/1.pdf".into(),
            local_path: "files/1.pdf".into(),
            sha256: "0".repeat(64),
            size: 10,
            ..Default::default()
        })
        .unwrap();
    store
        .store_credential(s, CredentialKind::StudentPassword, b"hunter2", &XorVault)
        .unwrap();
    store.set_setting(s, "target", "80").unwrap();
    store
        .set_attendance_override(
            s,
            &NewAttendanceOverride {
                log_date: d(2026, 11, 3),
                period_no: 2,
                course_code: Some("CSE307R01".into()),
                status: "od".into(),
                note: None,
            },
        )
        .unwrap();
    store
        .create_grade_scenario(
            s,
            "plan",
            &[ScenarioItem {
                course_code: Some("CSE307R01".into()),
                label: "DS".into(),
                credits: 4,
                assumed_grade: "S".into(),
                included: true,
            }],
        )
        .unwrap();
    store
        .record_sync_failure(None, Resource::Calendar, SyncFailure::PortalDown, "503")
        .unwrap();
    crate::academics_extra::tests::populate(store, s);
}

mod erased {
    pub trait Hashable {
        fn hash(&self) -> String;
    }
    impl<T: serde::Serialize> Hashable for T {
        fn hash(&self) -> String {
            crate::content_hash(self).unwrap()
        }
    }
}

#[test]
fn reads_join_catalog() {
    let (store, s) = setup();
    populate_everything(&store, s);

    let tt = store.timetable(s).unwrap();
    assert_eq!(tt[0].faculty_name.as_deref(), Some("Dr. X"));
    // The catalogue keeps the latest non-empty title (internal marks wrote last).
    assert_eq!(tt[0].course_title.as_deref(), Some("Title of CSE307R01"));
    assert_eq!(tt[0].start_time, NaiveTime::from_hms_opt(8, 45, 0));

    let courses = store.courses(s, None).unwrap();
    assert_eq!(courses.len(), 1);
    assert_eq!(courses[0].credits, Some(4));
    assert_eq!(courses[0].category.as_deref(), Some("core"));

    let g = store.grades(s).unwrap();
    assert_eq!(g[0].points, Some(9.0));
    assert!(g[0].counts_in_gpa);
    assert_eq!(g[0].semester_no, Some(1));
    assert_eq!(g[0].credits, Some(4));

    let logs = store.attendance_logs(s).unwrap();
    assert_eq!(logs[0].course_title.as_deref(), Some("Title of CSE307R01"));

    assert_eq!(store.exam_schedule(s).unwrap()[0].exam_type, "End semester");
    assert_eq!(
        store.hostel(s).unwrap().unwrap().hostel_name.as_deref(),
        Some("Vinaya")
    );
    assert_eq!(store.hostel_logs(s).unwrap().len(), 1);
    assert_eq!(store.fees(s).unwrap().receipts.len(), 1);
    assert_eq!(
        store.mess_menu("Boys Mess", d(2026, 12, 1)).unwrap()[0].items,
        vec!["Rice".to_owned(), "Sambar".to_owned()]
    );
    assert_eq!(store.announcements().unwrap().len(), 1);
    assert_eq!(store.calendar().unwrap().len(), 1);
    let programs = store.programs().unwrap();
    assert_eq!(store.curriculum(programs[0].id).unwrap().len(), 1);
    assert_eq!(store.attendance_monthly(s).unwrap().len(), 1);
    assert_eq!(store.semester_results(s).unwrap()[0].sgpa, Some(9.1));
    assert_eq!(store.files(Some("CSE307R01")).unwrap().len(), 1);
    assert_eq!(store.grade_scale().unwrap()[0].grade, "S");
    assert_eq!(
        store
            .load_credential(s, CredentialKind::StudentPassword, &XorVault)
            .unwrap()
            .unwrap()
            .as_slice(),
        b"hunter2"
    );
    let raw: Vec<u8> = store
        .conn()
        .query_row("SELECT ciphertext FROM credentials", [], |r| r.get(0))
        .unwrap();
    assert_ne!(raw, b"hunter2");
}

#[test]
fn wipe_empties_every_table() {
    let (store, s) = setup();
    populate_everything(&store, s);
    let tables: Vec<String> = {
        let conn = store.conn();
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    for t in &tables {
        assert!(
            t == "grade_scale" || wipe_order().contains(&t.as_str()),
            "table {t} missing from WIPE_ORDER"
        );
        if t != "grade_scale" {
            assert!(count(&store, t) > 0, "populate_everything left {t} empty");
        }
    }
    store.wipe().unwrap();
    for t in &tables {
        let expected = if t == "grade_scale" { 8 } else { 0 };
        assert_eq!(count(&store, t), expected, "{t} after wipe");
    }
    assert!(store.student("123456789").unwrap().is_none());
}

#[test]
fn user_data_survives_resync() {
    let (store, s) = setup();
    populate_everything(&store, s);
    // Re-sync with different content for every course-keyed resource.
    let marks = vec![mark("CSE307R01", "Mid-term 2", "18")];
    replace_marks(&store, s, &marks);
    let logs: Vec<AttendanceLogRow> = vec![];
    store.replace_attendance_logs(s, &logs, "empty").unwrap();
    let courses: Vec<CourseRow> = vec![];
    store.replace_courses(s, None, &courses, "none").unwrap();

    assert_eq!(store.setting(s, "target").unwrap().as_deref(), Some("80"));
    assert_eq!(store.attendance_overrides(s).unwrap().len(), 1);
    let sc = store.grade_scenarios(s).unwrap();
    assert_eq!(sc.len(), 1);
    assert_eq!(sc[0].items[0].assumed_grade, "S");
    // Unregistered, not deleted: the scenario's enrollment link survives.
    let linked: Option<i64> = store
        .conn()
        .query_row("SELECT enrollment_id FROM user_scenario_items", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(linked.is_some());
    assert_eq!(store.courses(s, None).unwrap(), vec![]);
}

#[test]
fn user_data_crud() {
    let (store, s) = setup();
    store.set_setting(s, "a", "1").unwrap();
    store.set_setting(s, "a", "2").unwrap();
    assert_eq!(
        store.settings(s).unwrap(),
        vec![("a".to_owned(), "2".to_owned())]
    );
    assert!(store.remove_setting(s, "a").unwrap());
    assert_eq!(store.setting(s, "a").unwrap(), None);

    let o = NewAttendanceOverride {
        log_date: d(2026, 11, 3),
        period_no: 2,
        course_code: None,
        status: "od".into(),
        note: Some("symposium".into()),
    };
    let id1 = store.set_attendance_override(s, &o).unwrap();
    let id2 = store
        .set_attendance_override(
            s,
            &NewAttendanceOverride {
                status: "absent".into(),
                ..o
            },
        )
        .unwrap();
    assert_eq!(id1, id2);
    assert_eq!(store.attendance_overrides(s).unwrap()[0].status, "absent");
    assert!(store.delete_attendance_override(s, id1).unwrap());

    let id = store.create_grade_scenario(s, "a", &[]).unwrap();
    let item = ScenarioItem {
        course_code: None,
        label: "Elective".into(),
        credits: 3,
        assumed_grade: "A".into(),
        included: false,
    };
    assert!(store
        .update_grade_scenario(s, id, "b", std::slice::from_ref(&item))
        .unwrap());
    let sc = store.grade_scenarios(s).unwrap();
    assert_eq!(sc[0].name, "b");
    assert_eq!(sc[0].items, vec![item]);
    assert!(store.delete_grade_scenario(s, id).unwrap());
    assert_eq!(count(&store, "user_scenario_items"), 0, "items cascade");
}

#[test]
fn deleting_student_cascades() {
    let (store, s) = setup();
    populate_everything(&store, s);
    store
        .conn()
        .execute("DELETE FROM students WHERE id = ?1", [s.0])
        .unwrap();
    for t in [
        "credentials",
        "enrollments",
        "attendance_summary",
        "attendance_logs",
        "internal_marks",
        "grades",
        "timetable_slots",
        "exam_schedules",
        "hostel_allocations",
        "fee_dues",
        "user_settings",
        "user_grade_scenarios",
        "user_scenario_items",
    ] {
        assert_eq!(count(&store, t), 0, "{t} not cascaded");
    }
    // Public data and the catalogue are not owned by the student.
    assert_eq!(count(&store, "announcements"), 1);
    assert!(count(&store, "courses") > 0);
}

#[test]
fn strict_rejects_bad_types_and_shapes() {
    let (store, s) = setup();
    let conn = store.conn();
    // TEXT into an INTEGER column of a STRICT table.
    let err = conn.execute(
        "INSERT INTO semester_results (student_id, semester_no) VALUES (?1, 'N/A')",
        [s.0],
    );
    assert!(err.is_err());
    // Portal date shape never reaches the DB.
    let err = conn.execute(
        "INSERT INTO hostel_logs (student_id, log_date, direction) VALUES (?1, '03-11-2026', 'In')",
        [s.0],
    );
    assert!(err.is_err());
    // Range checks.
    let err = conn.execute(
        "INSERT INTO semester_results (student_id, semester_no) VALUES (?1, 13)",
        [s.0],
    );
    assert!(err.is_err());
    // FK enforcement is on.
    let err = conn.execute(
        "INSERT INTO hostel_logs (student_id, log_date, direction) VALUES (999, '2026-11-03', 'In')",
        [],
    );
    assert!(err.is_err());
}

#[test]
fn duplicate_keys_and_unknown_student_fail_loudly() {
    let (store, s) = setup();
    let rows = vec![mark("X1", "Mid", "1"), mark("X1", "Mid", "2")];
    assert!(matches!(
        store.replace_internal_marks(s, None, &rows, "h"),
        Err(Error::DuplicateKey { .. })
    ));
    assert!(store.internal_marks(s).unwrap().is_empty(), "rolled back");
    assert!(matches!(
        store.replace_internal_marks(StudentId(999), None, &[], "h"),
        Err(Error::UnknownStudent(999))
    ));
}

#[test]
fn semester_scope_keeps_other_semesters() {
    let (store, s) = setup();
    let sem4 = vec![mark("OLD101R01", "Mid-term 1", "10")];
    store
        .replace_internal_marks(s, Some(4), &sem4, &content_hash(&sem4).unwrap())
        .unwrap();
    let sem5 = vec![mark("NEW201R01", "Mid-term 1", "12")];
    replace_marks(&store, s, &sem5);
    assert_eq!(count(&store, "internal_marks"), 2);
    // Reads show the latest semester only.
    let marks = store.internal_marks(s).unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].course_code, "NEW201R01");
}

// ------------------------------------------------------------ schema 2

#[test]
fn migration_0002_keeps_v1_rows_and_widens_checks() {
    let dir = std::env::temp_dir().join(format!("sastrakit-storage-v1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("db.sqlite");
    {
        // A database written by a schema-1 build.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn.execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO students (id, reg_number, name) VALUES (7, '1', 'x');
             INSERT INTO credentials (student_id, kind, ciphertext, nonce, key_alias)
                 VALUES (7, 'student_password', x'01', x'02', 'k');
             INSERT INTO sync_state (student_id, resource, last_status, content_hash)
                 VALUES (7, 'grades', 'ok', 'h');",
        )
        .unwrap();
        // The old CHECK refuses the new values.
        assert!(conn
            .execute("UPDATE sync_state SET last_status = 'unsupported'", [])
            .is_err());
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    let s = StudentId(7);
    assert_eq!(count(&store, "credentials"), 1);
    let hash: String = store
        .conn()
        .query_row("SELECT content_hash FROM sync_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(hash, "h");
    // Indexes are back: a second public row for the same resource is refused.
    store
        .record_sync_failure(None, Resource::Calendar, SyncFailure::Unsupported, "x")
        .unwrap();
    assert!(store
        .conn()
        .execute(
            "INSERT INTO sync_state (student_id, resource) VALUES (NULL, 'calendar')",
            []
        )
        .is_err());
    store
        .store_credential(s, CredentialKind::StudentSession, b"{}", &XorVault)
        .unwrap();
    // Cascade still works after the rebuild.
    store.conn().execute("DELETE FROM students", []).unwrap();
    assert_eq!(count(&store, "credentials"), 0);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unsupported_is_recorded_but_reads_as_never() {
    let (store, s) = setup();
    store
        .record_sync_failure(Some(s), Resource::Hostel, SyncFailure::Unsupported, "none")
        .unwrap();
    let st = store
        .sync_status(s)
        .unwrap()
        .into_iter()
        .find(|x| x.resource == Resource::Hostel)
        .unwrap();
    assert_eq!(st.last_status.as_deref(), Some("unsupported"));
    assert!(st.last_attempt_at.is_some());
    assert_eq!(st.freshness, Freshness::Never);
}

#[test]
fn unsupported_does_not_clobber_a_resource_filled_by_another_sync() {
    let (store, s) = setup();
    store
        .conn()
        .execute(
            "INSERT INTO sync_state (student_id, resource, last_attempt_at, last_success_at, last_status, row_count)
             VALUES (NULL, 'period_times', 1, 1, 'ok', 11)",
            [],
        )
        .unwrap();
    store
        .record_sync_failure(
            None,
            Resource::PeriodTimes,
            SyncFailure::Unsupported,
            "none",
        )
        .unwrap();
    let st = store
        .sync_status(s)
        .unwrap()
        .into_iter()
        .find(|x| x.resource == Resource::PeriodTimes)
        .unwrap();
    assert_eq!(st.last_status.as_deref(), Some("ok"));
    assert_eq!(st.row_count, Some(11));
    // A real failure still overwrites the status.
    store
        .record_sync_failure(None, Resource::PeriodTimes, SyncFailure::PortalDown, "503")
        .unwrap();
    let st = store
        .sync_status(s)
        .unwrap()
        .into_iter()
        .find(|x| x.resource == Resource::PeriodTimes)
        .unwrap();
    assert_eq!(st.last_status.as_deref(), Some("portal_down"));
}

#[test]
fn session_kinds_round_trip_and_are_wiped() {
    let (store, s) = setup();
    for kind in [
        CredentialKind::StudentSession,
        CredentialKind::ParentSession,
    ] {
        store
            .store_credential(s, kind, b"{\"cookies\":{}}", &XorVault)
            .unwrap();
        let back = store.load_credential(s, kind, &XorVault).unwrap().unwrap();
        assert_eq!(&back[..], b"{\"cookies\":{}}");
    }
    assert!(store
        .delete_credential(s, CredentialKind::ParentSession)
        .unwrap());
    store.wipe().unwrap();
    assert_eq!(count(&store, "credentials"), 0);
}

#[test]
fn upsert_without_name_keeps_the_stored_name() {
    let store = Store::open_in_memory().unwrap();
    assert!(store.current_student().unwrap().is_none());
    let bare = StudentRecord {
        reg_number: "123456789".into(),
        ..Default::default()
    };
    let id = store.upsert_student(&bare).unwrap();
    assert_eq!(store.student("123456789").unwrap().unwrap().name, None);
    store
        .upsert_student(&StudentRecord {
            name: Some("Real Name".into()),
            ..bare.clone()
        })
        .unwrap();
    // A later bare upsert (next login) keeps it.
    assert_eq!(store.upsert_student(&bare).unwrap(), id);
    let current = store.current_student().unwrap().unwrap();
    assert_eq!(current.id, id);
    assert_eq!(current.name.as_deref(), Some("Real Name"));
    assert_eq!(store.students().unwrap().len(), 1);
}

#[test]
fn replace_profile_updates_row_and_sync_state() {
    let store = Store::open_in_memory().unwrap();
    let id = store
        .upsert_student(&StudentRecord {
            reg_number: "000000001".into(),
            residence: Some(Residence::Hosteler),
            ..Default::default()
        })
        .unwrap();
    let profile = StudentRecord {
        reg_number: "000000001".into(),
        name: Some("Test Student".into()),
        program: Some("B.Tech.Example".into()),
        current_semester: Some(5),
        ..Default::default()
    };
    let first = store.replace_profile(id, &profile, "h1").unwrap();
    assert!(first.baseline);
    let s = store.student("000000001").unwrap().unwrap();
    assert_eq!(s.name.as_deref(), Some("Test Student"));
    assert_eq!(s.current_semester, Some(5));
    assert_eq!(s.residence, Some(Residence::Hosteler), "None keeps stored");
    let again = store.replace_profile(id, &profile, "h1").unwrap();
    assert!(again.is_empty());
    let status = store.sync_status(id).unwrap();
    assert!(status.iter().any(|st| st.resource == Resource::Profile));
}
