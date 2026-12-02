//! Captcha crate: local ddddocr ONNX solver using `sastrakit.onnx`.
//!
//! Preprocessing matches the original Python reference exactly:
//!   - RGBA PNG → extract & invert alpha channel → grayscale
//!   - Else → convert to grayscale (L)
//!   - Resize to height=64, preserve aspect ratio (Lanczos)
//!   - Normalize: `(px / 255.0 - 0.5) / 0.5`  → `[-1, 1]`
//!   - Input tensor shape: `[1, 1, 64, W]` f32
//!
//! Model output shape: `(seq_len, 1, 8210)` CTC logits.
//! Greedy CTC decode: argmax over last dim, collapse repeats, skip blank (idx 0).

mod charset;

use crate::charset::CHARSET;
use base64::{engine::general_purpose, Engine as _};
use image::{
    imageops::{self, FilterType},
    DynamicImage,
};
use ndarray::Array4;
use ort::{session::Session, value::Tensor};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Instant,
};

// ── model bytes embedded at compile time ──────────────────────────────────────
static MODEL_BYTES: &[u8] = include_bytes!("../../../models/sastrakit.onnx");

static SESSION: OnceLock<Result<Mutex<Session>, String>> = OnceLock::new();

// ── public types ──────────────────────────────────────────────────────────────

/// Detailed outcome from an OCR attempt — useful for UI and console debugging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OcrDebugResult {
    pub text: Option<String>,
    pub debug_info: String,
}

// ── session init ─────────────────────────────────────────────────────────────

/// Platform file name of the ONNX Runtime shared library.
fn platform_lib_name() -> String {
    format!(
        "{}onnxruntime{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}

/// Where to look for the ONNX Runtime library when `ORT_DYLIB_PATH` is unset, in priority order:
/// next to the executable, `<exe_dir>/lib`, `<cwd>/.ort/lib/`, then the bare platform file name
/// (left to the OS loader, which also covers Android's native library directory).
pub fn ort_search_paths(exe_dir: Option<&Path>, cwd: Option<&Path>) -> Vec<PathBuf> {
    let name = platform_lib_name();
    let mut paths = Vec::new();
    if let Some(dir) = exe_dir {
        paths.push(dir.join(&name));
        paths.push(dir.join("lib").join(&name));
    }
    let ort_dir = Path::new(".ort").join("lib").join(&name);
    paths.push(match cwd {
        Some(cwd) => cwd.join(ort_dir),
        None => ort_dir,
    });
    paths.push(PathBuf::from(name));
    paths
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Load the ONNX Runtime library and create the environment. `ort` panics when the library
/// cannot be loaded, so every call into it is guarded.
fn init_ort() -> Result<ort::environment::Environment, String> {
    let guarded = |f: &dyn Fn() -> Result<ort::environment::Environment, String>| {
        catch_unwind(AssertUnwindSafe(f))
            .unwrap_or_else(|p| Err(format!("ONNX Runtime failed to load: {}", panic_text(&*p))))
    };
    if std::env::var_os("ORT_DYLIB_PATH").is_some_and(|v| !v.is_empty()) {
        return guarded(&|| ort::init().build().map_err(|e| format!("ort env: {e}")));
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let cwd = std::env::current_dir().ok();
    let candidates = ort_search_paths(exe_dir.as_deref(), cwd.as_deref());
    let mut errors = Vec::new();
    for path in &candidates {
        // Only the bare name is left to the OS loader; explicit paths must exist.
        if path.parent().is_some_and(|d| !d.as_os_str().is_empty()) && !path.is_file() {
            continue;
        }
        let tried = guarded(&|| {
            ort::init_from(path)
                .map_err(|e| e.to_string())?
                .build()
                .map_err(|e| format!("ort env: {e}"))
        });
        match tried {
            Ok(env) => {
                log::debug!("loaded ONNX Runtime from {}", path.display());
                return Ok(env);
            }
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    let searched: Vec<String> = candidates.iter().map(|p| p.display().to_string()).collect();
    Err(format!(
        "ONNX Runtime library not found; set ORT_DYLIB_PATH or place {} in one of [{}]{}",
        platform_lib_name(),
        searched.join(", "),
        if errors.is_empty() {
            String::new()
        } else {
            format!(" (load errors: {})", errors.join("; "))
        }
    ))
}

fn get_session() -> Result<&'static Mutex<Session>, String> {
    SESSION
        .get_or_init(|| {
            let start = Instant::now();
            log::debug!("Initializing ddddocr session …");
            let env = init_ort()?;
            let sess = catch_unwind(AssertUnwindSafe(|| {
                Session::builder(&env)
                    .map_err(|e| format!("ort builder: {e}"))?
                    .commit_from_memory(MODEL_BYTES)
                    .map_err(|e| format!("ort load model: {e}"))
            }))
            .unwrap_or_else(|p| Err(format!("ort panicked: {}", panic_text(&*p))))?;
            log::debug!("Session ready in {:?}", start.elapsed());
            Ok(Mutex::new(sess))
        })
        .as_ref()
        .map_err(Clone::clone)
}

// ── preprocessing ─────────────────────────────────────────────────────────────

/// Decode raw image bytes → grayscale f32 tensor `[1, 1, 64, W]`.
fn preprocess(image_bytes: &[u8]) -> Result<(Array4<f32>, u32), String> {
    let img = image::load_from_memory(image_bytes).map_err(|e| format!("image decode: {e}"))?;

    // RGBA: extract alpha channel and invert (text = dark on white bg).
    let gray: image::GrayImage = match img {
        DynamicImage::ImageRgba8(ref rgba) => {
            let (w, h) = rgba.dimensions();
            let mut g = image::GrayImage::new(w, h);
            for (x, y, px) in rgba.enumerate_pixels() {
                let alpha = px[3];
                // invert: alpha=255 (text) → 0 (black), alpha=0 (bg) → 255 (white)
                g.put_pixel(x, y, image::Luma([255 - alpha]));
            }
            g
        }
        _ => img.to_luma8(),
    };

    // Resize to height=64, preserve aspect ratio.
    let (orig_w, orig_h) = gray.dimensions();
    if orig_h == 0 {
        return Err("image has zero height".to_string());
    }
    let target_h = 64_u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let new_w = ((f64::from(orig_w) * (64.0 / f64::from(orig_h))).round() as u32).max(1);

    let resized = imageops::resize(&gray, new_w, target_h, FilterType::Lanczos3);

    // Build f32 tensor [1, 1, 64, W], normalised to [-1, 1].
    let mut tensor = Array4::<f32>::zeros([1, 1, target_h as usize, new_w as usize]);
    for (y, row) in resized.rows().enumerate() {
        for (x, px) in row.enumerate() {
            let v = f32::from(px[0]);
            tensor[[0, 0, y, x]] = (v / 255.0 - 0.5) / 0.5;
        }
    }

    Ok((tensor, new_w))
}

// ── CTC decode ────────────────────────────────────────────────────────────────

/// Greedy CTC decode. Class 0 is blank; non-alphanumeric classes are ignored.
pub fn ctc_decode(logits: &[f32], seq_len: usize, num_classes: usize) -> String {
    let mut result = String::new();
    let mut last_idx = 0usize;

    for t in 0..seq_len {
        let row = &logits[t * num_classes..(t + 1) * num_classes];
        let idx = row
            .iter()
            .enumerate()
            .filter(|(i, _)| *i == 0 || CHARSET.contains_key(i))
            .max_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .map_or(0, |(i, _)| i);

        if idx != 0 && idx != last_idx {
            if let Some(ch) = CHARSET.get(&idx) {
                result.push(*ch);
            }
        }
        last_idx = idx;
    }

    result
}

// ── core solver ───────────────────────────────────────────────────────────────

/// Solve raw image bytes (PNG or JPEG). Returns text + debug info.
pub fn solve_captcha_bytes_debug(image_bytes: &[u8]) -> OcrDebugResult {
    let start = Instant::now();
    log::debug!("Running inference on {} bytes", image_bytes.len());

    let sess_mutex = match get_session() {
        Ok(s) => s,
        Err(e) => {
            log::warn!("session error: {e}");
            return OcrDebugResult {
                text: None,
                debug_info: e,
            };
        }
    };

    // Preprocess
    let (array, width) = match preprocess(image_bytes) {
        Ok(v) => v,
        Err(e) => {
            log::warn!("preprocess: {e}");
            return OcrDebugResult {
                text: None,
                debug_info: e,
            };
        }
    };
    log::debug!("Input tensor [1, 1, 64, {width}]");

    // Build ort Tensor from ndarray
    let flat: Vec<f32> = array.into_raw_vec_and_offset().0;
    let input_tensor = match Tensor::from_array(([1_usize, 1, 64, width as usize], flat)) {
        Ok(t) => t,
        Err(e) => {
            let msg = format!("tensor build: {e}");
            log::warn!("{msg}");
            return OcrDebugResult {
                text: None,
                debug_info: msg,
            };
        }
    };

    // Run
    let mut sess = match sess_mutex.lock() {
        Ok(s) => s,
        Err(e) => {
            let msg = format!("session lock: {e}");
            log::warn!("{msg}");
            return OcrDebugResult {
                text: None,
                debug_info: msg,
            };
        }
    };
    let outputs = match sess.run(ort::inputs!["input1" => input_tensor]) {
        Ok(o) => o,
        Err(e) => {
            let msg = format!("inference: {e}");
            log::warn!("{msg}");
            return OcrDebugResult {
                text: None,
                debug_info: msg,
            };
        }
    };

    // Extract output tensor — shape (seq_len, 1, 8210)
    let (shape, logits) = match outputs["387"].try_extract_tensor::<f32>() {
        Ok(t) => t,
        Err(e) => {
            let msg = format!("output extract: {e}");
            log::warn!("{msg}");
            return OcrDebugResult {
                text: None,
                debug_info: msg,
            };
        }
    };

    let seq_len = usize::try_from(shape[0]).unwrap_or(0);
    let num_classes = usize::try_from(shape[2]).unwrap_or(0);

    let text = ctc_decode(logits, seq_len, num_classes);
    let elapsed = start.elapsed();

    if text.is_empty() {
        let msg =
            format!("ddddocr: no chars decoded (seq={seq_len}, cls={num_classes}, {elapsed:?})");
        log::debug!("{msg}");
        OcrDebugResult {
            text: None,
            debug_info: msg,
        }
    } else {
        let msg = format!("ddddocr → {text:?} (seq={seq_len}, {elapsed:?})");
        log::debug!("{msg}");
        OcrDebugResult {
            text: Some(text),
            debug_info: msg,
        }
    }
}

/// Solve raw image bytes. Returns `Ok(text)` or `Err(debug_info)`.
pub fn solve_captcha_bytes(image_bytes: &[u8]) -> Result<String, String> {
    let r = solve_captcha_bytes_debug(image_bytes);
    r.text.ok_or(r.debug_info)
}

/// Solve a base64 data URI captcha. Returns text + debug info.
pub fn solve_local_ocr_debug(data_uri: &str) -> OcrDebugResult {
    if let Some(bytes) = decode_captcha_bytes(data_uri) {
        solve_captcha_bytes_debug(&bytes)
    } else {
        let msg = format!("base64 decode failed (len={})", data_uri.len());
        log::warn!("{msg}");
        OcrDebugResult {
            text: None,
            debug_info: msg,
        }
    }
}

/// Solve a base64 data URI captcha.
pub fn solve_local_ocr(data_uri: &str) -> Option<String> {
    solve_local_ocr_debug(data_uri).text
}

// ── utilities ─────────────────────────────────────────────────────────────────

/// Decode a base64 data URI into raw image bytes.
pub fn decode_captcha_bytes(data_uri: &str) -> Option<Vec<u8>> {
    let raw = data_uri.split_once(";base64,").map_or(data_uri, |(_, b)| b);
    general_purpose::STANDARD.decode(raw).ok()
}

/// Helper: load from a file path (useful in tests / CLI).
pub fn solve_captcha_file(path: &str) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    solve_captcha_bytes(&bytes)
}

// ── tests ─────────────────────────────────────────────────────────────────────
#[test]
fn charset_preserves_alphanumeric_model_indices() {
    let charset = &*charset::CHARSET;

    assert_eq!(
        charset.len(),
        62,
        "should contain 52 letters (both cases) and 10 digits"
    );

    assert!(!charset.contains_key(&0), "index 0 is the CTC blank");

    assert!(
        charset.keys().all(|&index| index < 8210),
        "all indices must fit within the model's 8210 classes"
    );

    assert!(
        charset.values().all(char::is_ascii_alphanumeric),
        "charset should contain only ASCII letters and digits"
    );
}

#[test]
fn ort_search_order_is_exe_then_exe_lib_then_cwd_then_bare_name() {
    let name = platform_lib_name();
    let paths = ort_search_paths(Some(Path::new("/app/bin")), Some(Path::new("/work")));
    assert_eq!(
        paths,
        vec![
            PathBuf::from("/app/bin").join(&name),
            PathBuf::from("/app/bin/lib").join(&name),
            PathBuf::from("/work/.ort/lib").join(&name),
            PathBuf::from(&name),
        ]
    );
}

#[test]
fn ort_search_without_known_dirs_still_ends_with_bare_name() {
    let name = platform_lib_name();
    let paths = ort_search_paths(None, None);
    assert_eq!(
        paths,
        vec![PathBuf::from(".ort/lib").join(&name), PathBuf::from(&name)]
    );
}
