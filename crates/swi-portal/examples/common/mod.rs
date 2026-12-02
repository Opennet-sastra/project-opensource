//! Shared helpers for the `capture` and `fetch` examples: environment handling and a captcha
//! solver that uses the on-device OCR and falls back to manual entry.
//!
//! Environment:
//!
//! | Variable | Meaning |
//! |---|---|
//! | `SWI_PORTAL` | `student` (default) or `parent` |
//! | `SWI_REG_NO` | register number |
//! | `SWI_PASSWORD` | student password (student portal) |
//! | `SWI_DOB` | date of birth for the parent portal: `DDMMYYYY`, `DD-MM-YYYY` or `YYYY-MM-DD` |
//! | `ORT_DYLIB_PATH` | path to `libonnxruntime.so` / `.dylib` / `.dll` for the OCR solver |
//! | `SWI_CAPTCHA=manual` | skip OCR and always type the captcha |
//! | `SASTRAKIT_CAPTURE_DIR` | capture directory (default `~/.sastrakit-captures/<portal>/`) |

#![allow(dead_code)] // each example uses a different subset

use async_trait::async_trait;
use std::{
    io::Write as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use swi_portal::{CaptchaImage, CaptchaSolver, Credentials, Error, PortalKind};

/// Portal chosen by `SWI_PORTAL` (default student).
pub fn portal_kind() -> Result<PortalKind, String> {
    match std::env::var("SWI_PORTAL") {
        Ok(v) if !v.trim().is_empty() => v.parse().map_err(|e: Error| e.to_string()),
        _ => Ok(PortalKind::Student),
    }
}

/// Credentials from the environment. Values are never printed.
pub fn credentials(kind: PortalKind) -> Result<Credentials, String> {
    let reg = std::env::var("SWI_REG_NO").map_err(|_| "set SWI_REG_NO".to_owned())?;
    match kind {
        PortalKind::Student => {
            let pw = std::env::var("SWI_PASSWORD").map_err(|_| "set SWI_PASSWORD".to_owned())?;
            Ok(Credentials::new(reg, pw))
        }
        PortalKind::Parent => {
            if let Ok(dob) = std::env::var("SWI_DOB") {
                let date = parse_dob(&dob).ok_or_else(|| {
                    "SWI_DOB must be DDMMYYYY, DD-MM-YYYY or YYYY-MM-DD".to_owned()
                })?;
                Ok(Credentials::parent(reg, date))
            } else if let Ok(pw) = std::env::var("SWI_PASSWORD") {
                // Already in DDMMYYYY form.
                Ok(Credentials::new(reg, pw))
            } else {
                Err("set SWI_DOB (or SWI_PASSWORD as DDMMYYYY) for the parent portal".to_owned())
            }
        }
    }
}

fn parse_dob(text: &str) -> Option<chrono::NaiveDate> {
    let t = text.trim();
    if t.len() == 8 && t.bytes().all(|b| b.is_ascii_digit()) {
        return chrono::NaiveDate::parse_from_str(t, "%d%m%Y").ok();
    }
    swi_portal::parse::parse_date(t)
}

/// Capture directory: `$SASTRAKIT_CAPTURE_DIR` if set, else `~/.sastrakit-captures/<portal>/`.
pub fn capture_dir(kind: PortalKind) -> PathBuf {
    if let Some(dir) = std::env::var_os("SASTRAKIT_CAPTURE_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join(".sastrakit-captures").join(kind.as_str())
}

/// Create `dir` (owner-only on Unix: captures hold student data).
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Captcha solver: on-device OCR first (needs ONNX Runtime, found through `ORT_DYLIB_PATH` or
/// the system library path). If the runtime cannot be loaded, OCR fails, or
/// `SWI_CAPTCHA=manual`, the PNG is saved to `scratch_dir/captcha.png` and the answer is read
/// from stdin. The answer is never printed.
pub struct HybridSolver {
    scratch_dir: PathBuf,
    ocr_broken: AtomicBool,
}

impl HybridSolver {
    pub fn new(scratch_dir: PathBuf) -> Self {
        let manual = std::env::var("SWI_CAPTCHA").is_ok_and(|v| v.eq_ignore_ascii_case("manual"));
        match std::env::var_os("ORT_DYLIB_PATH") {
            Some(p) if !manual => println!(
                "ocr: ONNX Runtime from ORT_DYLIB_PATH={}",
                p.to_string_lossy()
            ),
            None if !manual => {
                println!("ocr: ORT_DYLIB_PATH not set, trying the system ONNX Runtime");
            }
            _ => println!("ocr: disabled (SWI_CAPTCHA=manual)"),
        }
        Self {
            scratch_dir,
            ocr_broken: AtomicBool::new(manual),
        }
    }

    fn try_ocr(&self, bytes: &[u8]) -> Option<String> {
        if self.ocr_broken.load(Ordering::Relaxed) {
            return None;
        }
        // `ort` (load-dynamic) panics when the runtime library is missing; contain that here
        // and silence the default panic message for the duration.
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let outcome = std::panic::catch_unwind(|| captcha::solve_captcha_bytes(bytes));
        std::panic::set_hook(previous);
        match outcome {
            Ok(Ok(text)) if !text.trim().is_empty() => Some(text),
            Ok(_) => {
                println!("ocr: no answer for this image, falling back to manual entry");
                None
            }
            Err(_) => {
                println!(
                    "ocr: ONNX Runtime could not be loaded (set ORT_DYLIB_PATH=/path/to/libonnxruntime.so); \
                     falling back to manual entry"
                );
                self.ocr_broken.store(true, Ordering::Relaxed);
                None
            }
        }
    }

    fn ask(&self, bytes: &[u8]) -> Result<String, Error> {
        create_private_dir(&self.scratch_dir).map_err(|e| Error::Configuration(e.to_string()))?;
        let path = self.scratch_dir.join("captcha.png");
        std::fs::write(&path, bytes).map_err(|e| Error::Configuration(e.to_string()))?;
        print!(
            "captcha saved to {}\ntype the captcha text: ",
            path.display()
        );
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        let read = std::io::stdin().read_line(&mut line);
        let _ = std::fs::remove_file(&path);
        match read {
            Ok(n) if n > 0 && !line.trim().is_empty() => Ok(line.trim().to_owned()),
            _ => Err(Error::Cancelled),
        }
    }
}

#[async_trait]
impl CaptchaSolver for HybridSolver {
    async fn solve(&self, image: &CaptchaImage, attempt: u32) -> Result<String, Error> {
        if let Some(text) = self.try_ocr(&image.bytes) {
            println!(
                "captcha attempt {attempt}: solved by OCR ({} chars)",
                text.len()
            );
            return Ok(text);
        }
        self.ask(&image.bytes)
    }
}
