# Models

| File | Used by | Source | License |
|------|---------|--------|---------|
| `captcha-slim.onnx` | `crates/captcha` (embedded with `include_bytes!`) | Generated from `sastrakit.onnx` by `tools/slim_captcha_model.py`: standard ONNX ops only (runs on `tract`), output layer trimmed to the 63 classes the decoder reads. 5.2 MB instead of 13 MB. | MIT |
| `sastrakit.onnx` | Source for `captcha-slim.onnx`; not compiled in | [ddddocr](https://github.com/sml2h3/ddddocr), the "old" general-purpose OCR model (upstream file name `common_old.onnx`) | MIT |

The model is embedded in the binary at compile time, so captchas are solved
fully on-device. Nothing is sent to a server.

This file is stored in plain git, not Git LFS, on purpose: Cargo does not fetch
LFS objects for git dependencies, and `include_bytes!` would then embed an LFS
pointer file instead of the model.
