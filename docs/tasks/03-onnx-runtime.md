# 03 · Ship ONNX Runtime for apps

> **Done, differently.** ONNX Runtime is gone: `crates/captcha` runs a slimmed,
> standard-ONNX copy of the model (`models/captcha-slim.onnx`, made by
> `tools/slim_captcha_model.py`) on `tract`, a pure-Rust runtime compiled into
> the app. Nothing to ship per platform. Kept below for the history.

**Owner:** _unassigned_ · **Area:** `crates/captcha`

## Problem

`crates/captcha/Cargo.toml` uses:

```toml
ort = { version = "2.0.0-rc.15", default-features = false, features = ["load-dynamic"] }
```

`load-dynamic` loads the ONNX Runtime shared library (`onnxruntime.dll`,
`libonnxruntime.so`, …) from the device **at run time**. On a phone it is not
there, so `get_session()` fails and the captcha is never auto-solved.

## Options to evaluate

| Option | Pros | Cons |
|---|---|---|
| A. Bundle the ONNX Runtime library per platform (Android `.so` in the APK, DLL next to the exe) | Keeps the current, proven model code | Adds ~10–20 MB per platform; packaging work for each target |
| B. `ort` with static linking or `download-binaries` | No separate file | Needs prebuilt binaries for every target; check Android/iOS support |
| C. A pure-Rust runtime (`tract-onnx`) | No native library, works on every Rust target, smaller | Must confirm the ddddocr model's ops are supported; rewrite `get_session` and inference |

Option C fits the project best (one Rust binary, no native dependencies) if the
model runs on it. Try it first.

## Done when

- [ ] Captcha solving works on Android and Windows with no extra install step
- [ ] Accuracy check: add 10–20 labelled captcha images to `fixtures/captcha/`
      and a test that asserts at least 90 % are solved correctly
- [ ] Record the binary size before and after in the PR
- [ ] Update `models/README.md` if the model or runtime changes
