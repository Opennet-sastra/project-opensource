# 08 · Verify the demo app on Windows

**Owner:** _unassigned_ · **Area:** `crates/app`

## Why

Recent core changes compiled and passed tests, but the Dioxus `app` crate
could not be built in the Linux/WSL environment used (its desktop
dependencies need system OpenSSL/WebKit). Changes that touch the app:

- `SyncService` methods now return `DomainError` instead of `String`. The
  app only formats them with `{err}`, so this should compile unchanged.
- `try_solve_captcha` / `try_solve_captcha_debug` are no longer `async`; the
  two call sites were updated.
- The core now logs through the `log` crate instead of `println!`, so the app
  shows no OCR/scraper logs until it installs a logger.

## Steps

1. On Windows: `just run` (or `cargo run -p app`). Log in end to end: captcha
   auto-fill, login, every portal tab, and the public tabs (these need task 01).
2. Add a logger in `main()`: `env_logger` for desktop and `android_logger` for
   Android, behind `cfg(target_os)`.
3. Fix anything that doesn't compile or behave correctly.

## Done when

- [ ] `cargo clippy -p app -- -D warnings` is clean on Windows
- [ ] Manual end-to-end login works; list anything broken in the PR
