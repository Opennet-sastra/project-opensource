# Models

| File | Used by | Source | License |
|------|---------|--------|---------|
| `sastrakit.onnx` | `crates/captcha` (embedded with `include_bytes!`) | [ddddocr](https://github.com/sml2h3/ddddocr), the "old" general-purpose OCR model (upstream file name `common_old.onnx`) | MIT |

The model is embedded in the binary at compile time, so captchas are solved
fully on-device. Nothing is sent to a server.

This file is stored in plain git, not Git LFS, on purpose: Cargo does not fetch
LFS objects for git dependencies, and `include_bytes!` would then embed an LFS
pointer file instead of the model.
