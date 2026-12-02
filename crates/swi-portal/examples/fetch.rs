//! Run the implemented page parsers and print the results as pretty JSON.
//!
//! **Offline (primary path for page development):** parse HTML saved by the `capture` example.
//! No network, no login.
//!
//! ```text
//! cargo run -p swi-portal --example fetch -- --offline ~/.sastrakit-captures/student [page|all]
//! ```
//!
//! **Live:** log in and fetch through the engine (same env as `capture`: `SWI_PORTAL`,
//! `SWI_REG_NO`, `SWI_PASSWORD` / `SWI_DOB`, `ORT_DYLIB_PATH`, `SWI_CAPTCHA=manual`).
//!
//! ```text
//! ORT_DYLIB_PATH=/path/to/libonnxruntime.so \
//! SWI_REG_NO=... SWI_PASSWORD=... cargo run -p swi-portal --example fetch -- [page|all]
//! ```
//!
//! `page` is a `PageId` name (`home`, `attendance`, ...) or an extra capture (`hostel_logs`: the
//! hostel attendance date-filter POST, current semester); `list` prints the registry and which
//! pages have a parser. Live mode logs in only if a requested page has a parser.
//!
//! Adding a page module: add one line to [`PARSERS`].

mod common;

use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use swi_portal::modules::{
    courses,
    exam_schedule,
    grades,
    internal_marks,
    profile,
    timetable, // academics
};
use swi_portal::{
    engine,
    modules::{
        absent_hours, attendance, capture_file_name, hostel, hostel_attendance, mentor_meetings,
        Page,
    },
    ClientConfig, FetchResult, PageId, PortalClient,
};
// fees (phases 13, 14)
use swi_portal::modules as fees;
// academics extras
use swi_portal::modules as extras;
// hour-wise attendance, hostel attendance / absences, fee receipts
use swi_portal::modules as extra;

type Parser = fn(&str) -> FetchResult<Value>;

/// Implemented page modules. One entry per module: `(PageId::X, erased::<x::X>)`.
const PARSERS: &[(PageId, Parser)] = &[
    // ── attendance + hostel ──
    (PageId::Attendance, erased::<attendance::Attendance>),
    (PageId::AbsentHours, erased::<absent_hours::AbsentHours>),
    (PageId::Hostel, erased::<hostel::Hostel>),
    (
        PageId::MentorMeetings,
        erased::<mentor_meetings::MentorMeetings>,
    ),
    // ── end attendance + hostel ──
    // ── fees (phases 13, 14) ──
    (PageId::FeeDueIndex, erased::<fees::fee_due::FeeDueIndex>),
    (PageId::FeeDueCampus, erased::<fees::fee_due::FeeDueSastra>),
    (PageId::FeeDueHostel, erased::<fees::fee_due::FeeDueHostel>),
    (PageId::FeeDueSrc, erased::<fees::fee_due::FeeDueSrc>),
    (
        PageId::FeeDueChennai,
        erased::<fees::fee_due::FeeDueChennai>,
    ),
    (
        PageId::FeeCollections,
        erased::<fees::fee_collections::FeeCollections>,
    ),
    (
        PageId::FeeDueResource,
        erased::<fees::fee_due_resource::FeeDueResource>,
    ),
    // ── end fees ──
    // ── hour-wise attendance, hostel attendance / absences, fee receipts ──
    (
        PageId::HourWiseAttendance,
        erased::<extra::hour_wise::HourWiseAttendance>,
    ),
    (
        PageId::HostelAttendance,
        erased::<extra::hostel_attendance::HostelAttendance>,
    ),
    (
        PageId::HostelAbsentAbstract,
        erased::<extra::hostel_absence::HostelAbsentAbstract>,
    ),
    (
        PageId::HostelAbsentDetails,
        erased::<extra::hostel_absence::HostelAbsentDetails>,
    ),
    (
        PageId::FeeReceipts,
        erased::<extra::fee_receipts::FeeReceipts>,
    ),
    // ── end hour-wise / hostel / receipts ──
    // ── academics ──
    (PageId::Home, erased::<profile::Home>),
    (PageId::GeneralProfile, erased::<profile::GeneralProfile>),
    (PageId::CourseHistory, erased::<courses::Courses>),
    (PageId::Timetable, erased::<timetable::TimetablePage>),
    (
        PageId::InternalMarks,
        erased::<internal_marks::InternalMarksPage>,
    ),
    (PageId::Grades, erased::<grades::GradesPage>),
    (PageId::ExamSchedule, erased::<exam_schedule::ExamSchedule>),
    (PageId::NominalRoll, erased::<exam_schedule::NominalRoll>),
    (PageId::HallPlan, erased::<exam_schedule::HallPlan>),
    // ── academics extras ──
    (
        PageId::CurrentCourses,
        erased::<extras::current_courses::CurrentCourses>,
    ),
    (
        PageId::EndSemAssessment,
        erased::<extras::end_sem_assessment::EndSemAssessment>,
    ),
    (
        PageId::HallTicket,
        erased::<extras::hall_ticket::HallTicket>,
    ),
    (PageId::Arrears, erased::<extras::arrears::Arrears>),
    (PageId::MentorParent, erased::<extras::mentor::MentorParent>),
    (
        PageId::MentorStudent,
        erased::<extras::mentor::MentorStudent>,
    ),
    (
        PageId::CourseLog,
        erased::<extras::course_log::CourseLogIndex>,
    ),
    // ── end academics extras ──
];

/// Run a typed page parser and turn its output into JSON.
fn erased<P: Page>(html: &str) -> FetchResult<Value>
where
    P::Output: Serialize,
{
    P::parse(html).map(|v| serde_json::to_value(v).expect("page output serializes"))
}

fn parser_for(id: PageId) -> Option<Parser> {
    PARSERS.iter().find(|(p, _)| *p == id).map(|(_, f)| *f)
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let offline = match args.iter().position(|a| a == "--offline") {
        Some(i) => {
            if i + 1 >= args.len() {
                exit("usage: fetch --offline <capture-dir> [page|all|list]");
            }
            let dir = PathBuf::from(args.remove(i + 1));
            args.remove(i);
            Some(dir)
        }
        None => None,
    };
    let selector = args.first().map_or("all", String::as_str);
    if selector == "list" {
        print_list();
        return;
    }
    let (pages, extras): (Vec<PageId>, Vec<&Extra>) = if selector == "all" {
        (PageId::ALL.to_vec(), EXTRAS.iter().collect())
    } else if let Some(e) = EXTRAS.iter().find(|e| e.name == selector) {
        (Vec::new(), vec![e])
    } else {
        match PageId::from_name(selector) {
            Some(p) => (vec![p], Vec::new()),
            None => exit(&format!("unknown page `{selector}`; try `list`")),
        }
    };
    match offline {
        Some(dir) => run_offline(&dir, &pages, &extras),
        None => run_live(&pages, &extras).await,
    }
}

fn print_list() {
    println!("{:<24} {:<8} path", "page", "parser");
    for id in PageId::ALL {
        let has = if parser_for(*id).is_some() {
            "yes"
        } else {
            "-"
        };
        println!("{:<24} {has:<8} {}", id.name(), id.path());
    }
    for e in EXTRAS {
        println!("{:<24} {:<8} {} ({})", e.name, "yes", e.path, e.note);
    }
}

/// A capture that is not a plain `PageId` GET.
struct Extra {
    /// Selector name.
    name: &'static str,
    /// Request path (its capture file name comes from `capture_file_name`).
    path: &'static str,
    /// How it is requested.
    note: &'static str,
    parse: Parser,
}

/// Non-GET captures saved by the `capture` example.
const EXTRAS: &[Extra] = &[Extra {
    name: hostel_attendance::LOGS_PAGE,
    path: swi_portal::http::HOSTEL_ATTENDANCE_DATA_PATH,
    note: "read-only date-filter POST, current semester, student portal",
    parse: hostel_logs,
}];

fn hostel_logs(html: &str) -> FetchResult<Value> {
    hostel_attendance::parse_logs(html).map(|v| serde_json::to_value(v).expect("serializes"))
}

/// Live fetch of an extra (only `hostel_logs` so far).
async fn fetch_extra(client: &PortalClient, session: &swi_portal::Session, extra: &Extra) -> Value {
    if extra.name != hostel_attendance::LOGS_PAGE {
        return json!("no live fetch for this capture");
    }
    let (from, to) = hostel_attendance::semester_range(hostel_attendance::today_ist());
    match client.hostel_attendance(session, from, to).await {
        Ok(r) => serde_json::to_value(r).expect("result serializes"),
        Err(e) => json!({ "call_error": e }),
    }
}

/// Parse captured files. The engine's validation runs exactly as it would live (status 200).
fn run_offline(dir: &Path, pages: &[PageId], extras: &[&Extra]) {
    let mut out = Vec::new();
    for id in pages {
        let candidates = [
            capture_file_name(id.path()),
            capture_file_name(&format!("usermanager/{}", id.path())),
        ];
        let found = candidates.iter().map(|f| dir.join(f)).find(|p| p.is_file());
        let Some(file) = found else {
            out.push(json!({ "page": id.name(), "file": null, "result": "no capture" }));
            continue;
        };
        let bytes = match std::fs::read(&file) {
            Ok(b) => b,
            Err(e) => exit(&format!("cannot read {}: {e}", file.display())),
        };
        let file_name = file.file_name().map(|f| f.to_string_lossy().into_owned());
        let result = if let Some(parse) = parser_for(*id) {
            serde_json::to_value(engine::parse_validated(id.name(), 200, &bytes, parse))
                .expect("result serializes")
        } else {
            // No parser yet: still report what the engine's validation says about the file.
            let validation = match engine::validate_parts(id.name(), 200, &bytes) {
                Ok(_) => json!("valid page, no parser yet"),
                Err(e) => serde_json::to_value(e).expect("error serializes"),
            };
            json!({ "bytes": bytes.len(), "validation": validation })
        };
        out.push(json!({ "page": id.name(), "file": file_name, "result": result }));
    }
    for extra in extras {
        let file_name = capture_file_name(extra.path);
        let file = dir.join(&file_name);
        if !file.is_file() {
            out.push(json!({ "page": extra.name, "file": null, "result": "no capture" }));
            continue;
        }
        let bytes = match std::fs::read(&file) {
            Ok(b) => b,
            Err(e) => exit(&format!("cannot read {}: {e}", file.display())),
        };
        let result = serde_json::to_value(engine::parse_validated(
            extra.name,
            200,
            &bytes,
            extra.parse,
        ))
        .expect("result serializes");
        out.push(json!({ "page": extra.name, "file": file_name, "result": result }));
    }
    print_json(&Value::Array(out));
}

async fn run_live(pages: &[PageId], extras: &[&Extra]) {
    let runnable: Vec<(PageId, Parser)> = pages
        .iter()
        .filter_map(|id| parser_for(*id).map(|p| (*id, p)))
        .collect();
    if runnable.is_empty() && extras.is_empty() {
        println!("no parser implemented yet for the requested page(s); not logging in.");
        println!(
            "capture pages with the `capture` example, then develop parsers with --offline.\n"
        );
        print_list();
        return;
    }
    let kind = common::portal_kind().unwrap_or_else(|e| exit(&e));
    let creds = common::credentials(kind).unwrap_or_else(|e| exit(&e));
    let client = PortalClient::new_for(kind, ClientConfig::default())
        .unwrap_or_else(|e| exit(&format!("client: {e}")));
    let solver = common::HybridSolver::new(std::env::temp_dir().join("swi-portal-captcha"));
    let session = match client.login(&creds, &solver).await {
        Ok(s) => s,
        Err(e) => exit(&format!("login failed: {e}")),
    };
    drop(creds);
    let mut out = Vec::new();
    for (id, parse) in runnable {
        let result = match client
            .fetch_path(&session, id.name(), id.path(), parse)
            .await
        {
            Ok(r) => serde_json::to_value(r).expect("result serializes"),
            Err(e) => json!({ "call_error": e }),
        };
        out.push(json!({ "page": id.name(), "result": result }));
    }
    if kind == swi_portal::PortalKind::Student {
        for extra in extras {
            let result = fetch_extra(&client, &session, extra).await;
            out.push(json!({ "page": extra.name, "result": result }));
        }
    }
    print_json(&Value::Array(out));
    if let Err(e) = client.logout(&session).await {
        eprintln!("logout: {e}");
    }
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).expect("JSON prints")
    );
}

fn exit(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}
