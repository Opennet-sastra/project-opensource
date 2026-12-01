//! Log in, run a full sync, print every event, then print the stored data as JSON.
//!
//! ```text
//! ORT_DYLIB_PATH=/path/to/libonnxruntime.so \
//! SWI_REG_NO=... SWI_PASSWORD=... cargo run -p sastrakit --example sync
//! ```
//!
//! | Variable | Meaning |
//! |---|---|
//! | `SWI_REG_NO`, `SWI_PASSWORD` | student-portal login. Without them, an account already stored in the data dir is reused (silent re-login with its stored password). |
//! | `SWI_DOB` | optional parent-portal fallback secret: `DDMMYYYY` or `YYYY-MM-DD` |
//! | `SASTRAKIT_DATA_DIR` | database directory (default: `<tmp>/sastrakit-example`) |
//! | `ORT_DYLIB_PATH` | ONNX Runtime for the OCR captcha solver; otherwise the captcha is typed on stdin |
//! | `SWI_CAPTCHA=manual` | always type the captcha |
//! | `SASTRAKIT_LOGOUT=1` | log out (wipe the data dir's database) at the end |
//!
//! **The vault here is NOT encryption** (`PlainVault`): it exists so the example runs without an
//! OS keystore. Never use it in an app; the stored password is readable by anyone with the file.

use async_trait::async_trait;
use sastrakit::{
    CaptchaImage, CaptchaSolver, Event, KitConfig, PortalError, Sastrakit, Sealed, SyncOptions,
    Vault, VaultError,
};
use serde_json::json;
use std::{
    io::Write as _,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

/// INSECURE, EXAMPLE ONLY: stores the "ciphertext" as the plaintext XOR 0x5A. This only keeps
/// the password from showing up in `strings`; it is not encryption.
struct PlainVault;

impl Vault for PlainVault {
    fn encrypt(&self, plaintext: &[u8]) -> Result<Sealed, VaultError> {
        Ok(Sealed {
            ciphertext: plaintext.iter().map(|b| b ^ 0x5A).collect(),
            nonce: Vec::new(),
            key_alias: "example-insecure-xor".into(),
        })
    }

    fn decrypt(&self, sealed: &Sealed) -> Result<Vec<u8>, VaultError> {
        Ok(sealed.ciphertext.iter().map(|b| b ^ 0x5A).collect())
    }
}

/// OCR first (ONNX Runtime via `ORT_DYLIB_PATH`); if unavailable or `SWI_CAPTCHA=manual`, the
/// PNG is saved to the data dir and the answer is read from stdin. Same approach as the
/// swi-portal examples. The answer is never printed.
struct HybridSolver {
    scratch_dir: PathBuf,
    ocr_broken: AtomicBool,
}

impl HybridSolver {
    fn new(scratch_dir: PathBuf) -> Self {
        let manual = std::env::var("SWI_CAPTCHA").is_ok_and(|v| v.eq_ignore_ascii_case("manual"));
        Self {
            scratch_dir,
            ocr_broken: AtomicBool::new(manual),
        }
    }

    fn try_ocr(&self, bytes: &[u8]) -> Option<String> {
        if self.ocr_broken.load(Ordering::Relaxed) {
            return None;
        }
        // `ort` (load-dynamic) panics when the runtime library is missing; contain that.
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let outcome = std::panic::catch_unwind(|| captcha::solve_captcha_bytes(bytes));
        std::panic::set_hook(previous);
        match outcome {
            Ok(Ok(text)) if !text.trim().is_empty() => Some(text),
            Ok(_) => None,
            Err(_) => {
                eprintln!(
                    "ocr: ONNX Runtime could not be loaded (set ORT_DYLIB_PATH); typing instead"
                );
                self.ocr_broken.store(true, Ordering::Relaxed);
                None
            }
        }
    }

    fn ask(&self, bytes: &[u8]) -> Result<String, PortalError> {
        let path = self.scratch_dir.join("captcha.png");
        std::fs::write(&path, bytes).map_err(|e| PortalError::Configuration(e.to_string()))?;
        eprint!(
            "captcha saved to {}\ntype the captcha text: ",
            path.display()
        );
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        let read = std::io::stdin().read_line(&mut line);
        let _ = std::fs::remove_file(&path);
        match read {
            Ok(n) if n > 0 && !line.trim().is_empty() => Ok(line.trim().to_owned()),
            _ => Err(PortalError::Cancelled),
        }
    }
}

#[async_trait]
impl CaptchaSolver for HybridSolver {
    async fn solve(&self, image: &CaptchaImage, attempt: u32) -> Result<String, PortalError> {
        if let Some(text) = self.try_ocr(&image.bytes) {
            eprintln!("captcha attempt {attempt}: solved by OCR");
            return Ok(text);
        }
        self.ask(&image.bytes)
    }
}

fn parse_dob(text: &str) -> Option<sastrakit::NaiveDate> {
    let t = text.trim();
    sastrakit::NaiveDate::parse_from_str(t, "%d%m%Y")
        .or_else(|_| sastrakit::NaiveDate::parse_from_str(t, "%Y-%m-%d"))
        .ok()
}

fn exit(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1)
}

fn pretty<T: serde::Serialize>(value: sastrakit::Result<T>) -> serde_json::Value {
    match value {
        Ok(v) => serde_json::to_value(v).unwrap_or_else(|e| json!({ "error": e.to_string() })),
        Err(e) => json!({ "error": e.to_string() }),
    }
}

#[tokio::main]
async fn main() {
    let data_dir = std::env::var_os("SASTRAKIT_DATA_DIR")
        .filter(|d| !d.is_empty())
        .map_or_else(
            || std::env::temp_dir().join("sastrakit-example"),
            PathBuf::from,
        );
    eprintln!("data dir: {}", data_dir.display());

    let solver = Arc::new(HybridSolver::new(data_dir.clone()));
    let kit = Sastrakit::open(KitConfig::new(&data_dir), Arc::new(PlainVault), solver)
        .unwrap_or_else(|e| exit(&e.to_string()));

    // Print events as they arrive.
    let mut events = kit.subscribe();
    let printer = tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            let done = matches!(event, Event::SyncFinished(_));
            println!(
                "event: {}",
                serde_json::to_string(&event).unwrap_or_default()
            );
            if done {
                break;
            }
        }
    });

    match (std::env::var("SWI_REG_NO"), std::env::var("SWI_PASSWORD")) {
        (Ok(reg), Ok(pw)) => match kit.login(&reg, &pw).await {
            Ok(id) => eprintln!("logged in (student id {})", id.0),
            Err(e) => exit(&format!("login failed: {e}")),
        },
        _ if kit.is_logged_in() => eprintln!("reusing the stored account"),
        _ => exit("set SWI_REG_NO and SWI_PASSWORD (no stored account in the data dir)"),
    }
    if let Ok(dob) = std::env::var("SWI_DOB") {
        let date =
            parse_dob(&dob).unwrap_or_else(|| exit("SWI_DOB must be DDMMYYYY or YYYY-MM-DD"));
        kit.set_parent_dob(date)
            .unwrap_or_else(|e| exit(&e.to_string()));
    }

    let report = kit
        .sync(SyncOptions {
            force: true,
            ..SyncOptions::default()
        })
        .await
        .unwrap_or_else(|e| exit(&e.to_string()));
    let _ = printer.await;
    eprintln!(
        "sync: {} updated, {} failed, {} skipped",
        report.updated.len(),
        report.failed.len(),
        report.skipped.len()
    );

    let stored = json!({
        "profile": pretty(kit.profile()),
        "sync_status": pretty(kit.sync_status()),
        "attendance_summary": pretty(kit.attendance_summary()),
        "timetable": pretty(kit.timetable()),
        "internal_marks": pretty(kit.internal_marks()),
        "exam_schedule": pretty(kit.exam_schedule()),
        "fees": pretty(kit.fees()),
        "grades": pretty(kit.grades()),
        "semester_results": pretty(kit.semester_results()),
        "hostel": pretty(kit.hostel()),
        "courses": pretty(kit.courses(None)),
        "attendance_logs": pretty(kit.attendance_logs()),
        "attendance_monthly": pretty(kit.attendance_monthly()),
        "hostel_logs": pretty(kit.hostel_logs()),
        "unseen_changes": pretty(kit.unseen_changes()),
        "announcements": pretty(kit.announcements()),
        "calendar": pretty(kit.calendar()),
        "period_times": pretty(kit.period_times()),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&stored).unwrap_or_default()
    );

    if std::env::var("SASTRAKIT_LOGOUT").is_ok_and(|v| v == "1") {
        kit.logout().await.unwrap_or_else(|e| exit(&e.to_string()));
        eprintln!("logged out, local data wiped");
    }
}
