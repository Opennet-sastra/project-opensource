//! Captcha crate: on-device OCR for portal captchas, run by `tract` (pure Rust, no native
//! library to ship).
//!
//! The model is `models/captcha-slim.onnx`, made from ddddocr's `sastrakit.onnx` by
//! `tools/slim_captcha_model.py`: standard ONNX ops only, and only the 63 output classes the
//! decoder reads (CTC blank + the alphanumeric [`charset`]).
//!
//! Preprocessing matches the original Python reference exactly:
//!   - RGBA PNG → extract & invert alpha channel → grayscale
//!   - Else → convert to grayscale (L)
//!   - Resize to height=64, preserve aspect ratio (Lanczos)
//!   - Normalize: `(px / 255.0 - 0.5) / 0.5`  → `[-1, 1]`
//!   - Input tensor shape: `[1, 1, 64, W]` f32
//!
//! Model output shape: `(seq_len, 1, 63)` CTC logits. Greedy CTC decode: argmax over the last
//! dim, collapse repeats, skip blank (class 0).

mod charset;

use crate::charset::CHARSET;
use base64::{engine::general_purpose, Engine as _};
use image::{
    imageops::{self, FilterType},
    DynamicImage,
};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, OnceLock},
    time::Instant,
};
use tract_onnx::prelude::*;

// ── model bytes embedded at compile time ──────────────────────────────────────
static MODEL_BYTES: &[u8] = include_bytes!("../../../models/captcha-slim.onnx");

/// Input height the model expects.
const INPUT_H: usize = 64;

/// The parsed model, before its input width is fixed.
static MODEL: OnceLock<Result<InferenceModel, String>> = OnceLock::new();

/// Optimised plans by input width. Portal captchas all have the same size, so in practice this
/// holds one plan, built on the first solve (or by [`prepare`]).
static PLANS: LazyLock<Mutex<HashMap<usize, Arc<TypedRunnableModel>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Model class `i` (1-based; 0 is the CTC blank) is `CLASSES[i - 1]`. The slim model keeps the
/// charset's original class indices in ascending order, so sorting by them gives the mapping.
static CLASSES: LazyLock<Vec<char>> = LazyLock::new(|| {
    let mut by_index: Vec<(usize, char)> = CHARSET.iter().map(|(&i, &c)| (i, c)).collect();
    by_index.sort_unstable_by_key(|&(i, _)| i);
    by_index.into_iter().map(|(_, c)| c).collect()
});

// ── public types ──────────────────────────────────────────────────────────────

/// Detailed outcome from an OCR attempt — useful for UI and console debugging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OcrDebugResult {
    pub text: Option<String>,
    pub debug_info: String,
}

// ── model / plan ─────────────────────────────────────────────────────────────

fn model() -> Result<&'static InferenceModel, String> {
    MODEL
        .get_or_init(|| {
            tract_onnx::onnx()
                .model_for_read(&mut &*MODEL_BYTES)
                .map_err(|e| format!("load model: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// The optimised plan for an input `width` pixels wide, built once per width.
fn plan(width: usize) -> Result<Arc<TypedRunnableModel>, String> {
    let mut plans = PLANS.lock().map_err(|e| format!("plan cache: {e}"))?;
    if let Some(p) = plans.get(&width) {
        return Ok(Arc::clone(p));
    }
    let start = Instant::now();
    let p = model()?
        .clone()
        .with_input_fact(0, f32::fact([1, 1, INPUT_H, width]).into())
        .and_then(InferenceModelExt::into_optimized)
        .and_then(TypedModel::into_runnable)
        .map_err(|e| format!("prepare model (width {width}): {e}"))?;
    log::debug!(
        "captcha model ready for width {width} in {:?}",
        start.elapsed()
    );
    plans.insert(width, Arc::clone(&p));
    Ok(p)
}

/// Load and optimise the model ahead of the first solve, for an image `width`×`height` as the
/// portal serves it. Optional: a solve does this itself, at the cost of a slower first login.
pub fn prepare(width: u32, height: u32) -> Result<(), String> {
    plan(scaled_width(width, height)?).map(drop)
}

// ── preprocessing ─────────────────────────────────────────────────────────────

/// Width after scaling an image to the model's input height, keeping its aspect ratio.
fn scaled_width(w: u32, h: u32) -> Result<usize, String> {
    if h == 0 {
        return Err("image has zero height".to_string());
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let new_w = ((f64::from(w) * (INPUT_H as f64 / f64::from(h))).round() as usize).max(1);
    Ok(new_w)
}

/// Decode raw image bytes → grayscale f32 tensor `[1, 1, 64, W]`, and `W`.
fn preprocess(image_bytes: &[u8]) -> Result<(Tensor, usize), String> {
    let img = image::load_from_memory(image_bytes).map_err(|e| format!("image decode: {e}"))?;

    // RGBA: the text is in the alpha channel. Invert it: alpha=255 (text) → 0 (black),
    // alpha=0 (background) → 255 (white).
    let gray: image::GrayImage = match img {
        DynamicImage::ImageRgba8(ref rgba) => {
            let (w, h) = rgba.dimensions();
            let luma = rgba.pixels().map(|px| 255 - px[3]).collect();
            image::GrayImage::from_raw(w, h, luma).ok_or("alpha extract: bad buffer size")?
        }
        _ => img.to_luma8(),
    };

    let (orig_w, orig_h) = gray.dimensions();
    let new_w = scaled_width(orig_w, orig_h)?;
    #[allow(clippy::cast_possible_truncation)] // INPUT_H and image widths fit in u32
    let resized = imageops::resize(&gray, new_w as u32, INPUT_H as u32, FilterType::Lanczos3);

    // Row-major, matching the [1, 1, H, W] layout; normalised to [-1, 1].
    let data: Vec<f32> = resized
        .into_raw()
        .into_iter()
        .map(|v| (f32::from(v) / 255.0 - 0.5) / 0.5)
        .collect();
    let tensor = Tensor::from_shape(&[1, 1, INPUT_H, new_w], &data)
        .map_err(|e| format!("tensor build: {e}"))?;
    Ok((tensor, new_w))
}

// ── CTC decode ────────────────────────────────────────────────────────────────

/// Greedy CTC decode of `seq_len × num_classes` logits. Class 0 is blank; class `i` is the
/// `i`-th charset character in ascending original-index order.
pub fn ctc_decode(logits: &[f32], seq_len: usize, num_classes: usize) -> String {
    let mut result = String::new();
    let mut last_idx = 0usize;

    for row in logits.chunks_exact(num_classes).take(seq_len) {
        let idx = row
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map_or(0, |(i, _)| i);

        if idx != 0 && idx != last_idx {
            if let Some(&ch) = CLASSES.get(idx - 1) {
                result.push(ch);
            }
        }
        last_idx = idx;
    }

    result
}

// ── core solver ───────────────────────────────────────────────────────────────

fn infer(image_bytes: &[u8]) -> Result<(String, usize), String> {
    let (input, width) = preprocess(image_bytes)?;
    log::debug!("Input tensor [1, 1, {INPUT_H}, {width}]");
    let outputs = plan(width)?
        .run(tvec!(input.into()))
        .map_err(|e| format!("inference: {e}"))?;
    let logits = outputs[0]
        .to_plain_array_view::<f32>()
        .map_err(|e| format!("output extract: {e}"))?;
    // Shape (seq_len, 1, classes).
    let shape = logits.shape();
    let (seq_len, num_classes) = (shape[0], shape[shape.len() - 1]);
    let flat = logits
        .as_slice()
        .ok_or("output extract: logits are not contiguous")?;
    Ok((ctc_decode(flat, seq_len, num_classes), seq_len))
}

/// Solve raw image bytes (PNG or JPEG). Returns text + debug info.
pub fn solve_captcha_bytes_debug(image_bytes: &[u8]) -> OcrDebugResult {
    let start = Instant::now();
    log::debug!("Running inference on {} bytes", image_bytes.len());

    match infer(image_bytes) {
        Err(e) => {
            log::warn!("captcha ocr: {e}");
            OcrDebugResult {
                text: None,
                debug_info: e,
            }
        }
        Ok((text, seq_len)) if text.is_empty() => {
            let msg = format!(
                "ocr: no chars decoded (seq={seq_len}, {:?})",
                start.elapsed()
            );
            log::debug!("{msg}");
            OcrDebugResult {
                text: None,
                debug_info: msg,
            }
        }
        Ok((text, seq_len)) => {
            let msg = format!("ocr → {text:?} (seq={seq_len}, {:?})", start.elapsed());
            log::debug!("{msg}");
            OcrDebugResult {
                text: Some(text),
                debug_info: msg,
            }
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
#[cfg(test)]
mod tests {
    use super::*;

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
            "all indices must fit within the original model's 8210 classes"
        );
        assert!(
            charset.values().all(char::is_ascii_alphanumeric),
            "charset should contain only ASCII letters and digits"
        );
    }

    #[test]
    fn classes_follow_original_index_order() {
        // Smallest original indices: 78 → '2', 357 → 'F'; largest: 8196 → 'h'.
        assert_eq!(CLASSES.len(), 62);
        assert_eq!(&CLASSES[..2], &['2', 'F']);
        assert_eq!(CLASSES.last(), Some(&'h'));
    }

    #[test]
    fn ctc_decode_collapses_repeats_and_skips_blank() {
        let classes = 63;
        let one_hot = |i: usize| (0..classes).map(move |c| if c == i { 1.0 } else { 0.0 });
        // '2' '2' blank '2' 'F' blank  →  "22F"
        let logits: Vec<f32> = [1, 1, 0, 1, 2, 0].into_iter().flat_map(one_hot).collect();
        assert_eq!(ctc_decode(&logits, 6, classes), "22F");
    }

    #[test]
    fn model_loads_and_runs_on_a_blank_image() {
        let mut png = Vec::new();
        image::GrayImage::from_pixel(150, 50, image::Luma([255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (text, seq_len) = infer(&png).expect("model runs");
        assert!(seq_len > 0);
        assert!(text.is_empty(), "blank image decoded as {text:?}");
    }
}
