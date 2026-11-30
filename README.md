# opennet

An open-source, Android-first student portal client built in Rust and Dioxus.

## Status

Alpha / MVP — core architecture and login/portal scrapers established across a multi-crate workspace.

## Architecture

Open-source Rust crates, no backend: everything runs on the user's machine.

```
swi-portal ──► swi-core        (authenticated student portal)
swi-testbed ─► swi-portal      (Dioxus phone app for manual testing of every module)
captcha                        (local OCR, used as a CaptchaSolver)
```

- **`swi-core`**: shared types, errors, `FetchResult`, `Session`, and the `HttpClient` / `CaptchaSolver` traits. No networking.
- **`swi-portal`**: read-only client for the SWI student portal (login, session, logout, page modules). See `docs/scraper-roadmap.md`.
- **`captcha`**: local OCR that solves the portal captcha image.
- **`swi-testbed`**: Dioxus phone app for trying the portal client on a real device. Not part of the library.

Public-site (sastra.edu) scraping was removed and will be replanned.

## How to Build

Uses [`just`](https://github.com/casey/just); the plain `cargo` commands work too.

### Check everything (static)
- `just check-all`: fmt, clippy (`-D warnings`) and tests for all crates, including `swi-testbed`.
- Same by hand: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
- Fast compile-only check: `cargo check --workspace`.

### Verify on phone (live portal)
Needs the Dioxus CLI (`dx`), the Android SDK/NDK and a phone with USB debugging.
- `just testbed-apk`: builds the `swi-testbed` APK for arm64.
- `just verify-phone`: builds, installs and launches `swi-testbed` on the connected device; enter your credentials in the app.
