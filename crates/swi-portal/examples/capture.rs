//! Capture tool: log in, GET every known read-only page politely, save the raw HTML locally, and
//! print one status line per path. Page bodies, credentials and cookies are never printed.
//!
//! ```text
//! # student portal
//! ORT_DYLIB_PATH=/path/to/libonnxruntime.so \
//! SWI_REG_NO=... SWI_PASSWORD=... cargo run -p swi-portal --example capture
//!
//! # parent portal (password = date of birth)
//! ORT_DYLIB_PATH=/path/to/libonnxruntime.so \
//! SWI_PORTAL=parent SWI_REG_NO=... SWI_DOB=DDMMYYYY cargo run -p swi-portal --example capture
//! ```
//!
//! * The captcha is solved by the on-device OCR (ONNX Runtime loaded from `ORT_DYLIB_PATH`).
//!   If the runtime is missing, the captcha PNG is saved into the capture directory and the
//!   answer is read from stdin. `SWI_CAPTCHA=manual` forces manual entry.
//! * Files go to `$SASTRAKIT_CAPTURE_DIR`, default `~/.sastrakit-captures/<portal>/` (created
//!   owner-only). Captures contain personal data: keep them out of the repository.
//! * Paths probed: every `PageId`, resource ids 1..=30, and the `usermanager/`-prefixed variant
//!   of each (see `swi_portal::modules::capture_paths`). An empty 404 is ambiguous (missing page
//!   or dead session), so liveness is re-checked periodically.
//! * Student portal only: the hostel attendance data for the current semester (1 Jan – 30 Jun
//!   or 1 Jul – 31 Dec, IST), via the page's read-only date-filter POST
//!   (`academy/HostelAttendanceInner.jsp`, the one POST the transport allows besides login),
//!   saved as `academy_HostelAttendanceInner.jsp.html` (`fetch --offline` page `hostel_logs`).
//! * `index.tsv` in the capture directory lists path, status, state, bytes and file name.
//!   Develop parsers against these files with `cargo run -p swi-portal --example fetch --
//!   --offline <dir>`.

mod common;

use std::fmt::Write as _;
use swi_portal::{
    http::HOSTEL_ATTENDANCE_DATA_PATH,
    modules::{capture_file_name, capture_paths, hostel_attendance},
    parse, ClientConfig, PageState, PortalClient, PortalKind, Session,
};

/// Check the session after this many requests without a check.
const LIVENESS_EVERY: usize = 12;
/// ...or sooner, after an ambiguous empty 404, once this many requests passed.
const LIVENESS_AFTER_404: usize = 4;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let kind = common::portal_kind().unwrap_or_else(|e| exit(&e));
    let creds = common::credentials(kind).unwrap_or_else(|e| exit(&e));
    let dir = common::capture_dir(kind);
    common::create_private_dir(&dir)
        .unwrap_or_else(|e| exit(&format!("cannot create {}: {e}", dir.display())));
    println!("portal: {kind} ({})", kind.base_url());
    println!("capture dir: {}", dir.display());

    let client = PortalClient::new_for(kind, ClientConfig::default())
        .unwrap_or_else(|e| exit(&format!("client: {e}")));
    let solver = common::HybridSolver::new(dir.clone());
    let session = match client.login(&creds, &solver).await {
        Ok(s) => s,
        Err(e) => exit(&format!("login failed: {e}")),
    };
    drop(creds);
    println!("login ok");

    // Liveness checks use the portal's home page. For the parent portal that path is a guess; if
    // it does not load, keep going without checks and say so.
    let liveness = match client.check_session(&session).await {
        Ok(()) => true,
        Err(e) => {
            println!(
                "warning: home page {} did not confirm the session ({e}); \
                 liveness checks disabled, treat empty 404s with care",
                kind.home_path()
            );
            false
        }
    };

    let paths = capture_paths();
    println!(
        "probing {} paths (about {} s at the polite pace)\n",
        paths.len(),
        paths.len() * 650 / 1000
    );
    println!(
        "{:<62} {:>6} {:>8}  {:<15} markers",
        "path", "status", "bytes", "state"
    );
    let mut index = String::from("path\tstatus\tstate\tbytes\tfile\n");
    let (mut saved, mut since_check) = (0usize, 0usize);
    for path in &paths {
        since_check += 1;
        let mut ambiguous = false;
        match client.get_raw(&session, path).await {
            Ok(page) => {
                let state = state_name(page.state);
                let mut file = String::new();
                let mut markers = String::new();
                if page.state == PageState::Ok && !page.body.is_empty() {
                    file = capture_file_name(path);
                    markers = summarize(&page.body);
                    match std::fs::write(dir.join(&file), &page.body) {
                        Ok(()) => saved += 1,
                        Err(e) => println!("  write failed for {file}: {e}"),
                    }
                }
                ambiguous = page.state == PageState::SessionExpired;
                let (status, bytes) = (page.status, page.body.len());
                let _ = writeln!(index, "{path}\t{status}\t{state}\t{bytes}\t{file}");
                println!("{path:<62} {status:>6} {bytes:>8}  {state:<15} {markers}");
            }
            Err(e) => {
                let _ = writeln!(index, "{path}\t-\terror\t0\t");
                println!("{path:<62} {:>6} {:>8}  error: {e}", "-", "-");
            }
        }
        let due = since_check >= LIVENESS_EVERY || (ambiguous && since_check >= LIVENESS_AFTER_404);
        if liveness && due {
            since_check = 0;
            if !alive(&client, &session).await {
                println!(
                    "\nsession is no longer accepted; rows since the previous check are unreliable. stopping."
                );
                break;
            }
        }
    }

    if kind == PortalKind::Student && capture_hostel_logs(&client, &session, &dir, &mut index).await
    {
        saved += 1;
    }

    if let Err(e) = std::fs::write(dir.join("index.tsv"), index) {
        println!("could not write index.tsv: {e}");
    }
    println!(
        "\nsaved {saved} page(s) to {}  (index: index.tsv)",
        dir.display()
    );
    match client.logout(&session).await {
        Ok(()) => println!("logout ok"),
        Err(e) => println!("logout: {e}"),
    }
}

/// The hostel attendance data: the page's own read-only date-filter POST (student portal only),
/// for the current semester. True when a file was saved.
async fn capture_hostel_logs(
    client: &PortalClient,
    session: &Session,
    dir: &std::path::Path,
    index: &mut String,
) -> bool {
    let (from, to) = hostel_attendance::semester_range(hostel_attendance::today_ist());
    let path = HOSTEL_ATTENDANCE_DATA_PATH;
    let label = format!("POST {path} ({from}..{to})");
    match client.hostel_attendance_raw(session, from, to).await {
        Ok(page) => {
            let state = state_name(page.state);
            let (mut file, mut markers, mut saved) = (String::new(), String::new(), false);
            if page.state == PageState::Ok && !page.body.is_empty() {
                file = capture_file_name(path);
                markers = summarize(&page.body);
                match std::fs::write(dir.join(&file), &page.body) {
                    Ok(()) => saved = true,
                    Err(e) => println!("  write failed for {file}: {e}"),
                }
            }
            let (status, bytes) = (page.status, page.body.len());
            let _ = writeln!(index, "{label}\t{status}\t{state}\t{bytes}\t{file}");
            println!("{label:<62} {status:>6} {bytes:>8}  {state:<15} {markers}");
            saved
        }
        Err(e) => {
            let _ = writeln!(index, "{label}\t-\terror\t0\t");
            println!("{label:<62} {:>6} {:>8}  error: {e}", "-", "-");
            false
        }
    }
}

async fn alive(client: &PortalClient, session: &Session) -> bool {
    match client.check_session(session).await {
        Ok(()) => true,
        Err(e) => {
            println!("liveness check: {e}");
            false
        }
    }
}

fn state_name(state: PageState) -> &'static str {
    match state {
        PageState::Ok => "ok",
        PageState::SessionExpired => "expired/missing",
        PageState::NotFound => "not-found",
        PageState::Unexpected(_) => "unexpected",
    }
}

/// Structural summary only: `<title>` (truncated), number of tables and forms. No body text.
fn summarize(body: &[u8]) -> String {
    let html = swi_portal::engine::decode_body(body);
    let doc = parse::document(&html);
    let title = parse::select_first(&doc, "title").map_or_else(String::new, parse::element_text);
    let title: String = title.chars().take(40).collect();
    format!(
        "title={title:?} tables={} forms={}",
        parse::select_all(&doc, "table").len(),
        parse::select_all(&doc, "form").len()
    )
}

fn exit(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}
