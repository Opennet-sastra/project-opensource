# Roadmap

sastrakit is split into two parts:

1. **Core** (this repository): a UI-agnostic Rust library that logs into the
   SASTRA student portal, scrapes portal and public-site data, solves the
   captcha on-device, and caches the results. Anyone can build their own app
   on top of it. This repository contains no UI code.
2. **Distribution** (separate repository, to be created): our reference app,
   built on the core with its own UI. It depends on a tagged release of the
   core.

## Principles

- **Client-side only.** No backend servers and no third-party APIs. The app
  talks only to SASTRA's own sites, and everything else (captcha OCR, parsing,
  storage) runs on the device.
- **Secure by default.** TLS certificate verification is always on. Credentials
  never leave the device except to the official portal.
- **Fast and small.** Size-optimised release builds and no unnecessary
  dependencies.
- **Clean history.** Small, reviewable PRs with conventional commit messages
  that pass `just check` (fmt, clippy `-D warnings`, tests).

---

## Phase 1: land the current work on `main`

- [x] Rebuild the dev branch as clean commits on top of `main`
- [x] Remove the HTTP OCR fallback (`localhost:8000`); captcha OCR is on-device only
- [x] Re-enable TLS certificate verification in the public-site client
- [x] Wire up the public scraper fixture tests and fix calendar `S.No` parsing
- [ ] Merge PR `core/initial` → `main`

## Phase 2: finish the core

Open work is broken into assignable tasks in [`tasks/`](tasks/README.md).

### Networking
- [ ] **Public-site TLS** *(fixed and verified live on Linux; Android build and Windows run pending, see task 01)*. `www.sastra.edu` only negotiates
      legacy TLS 1.2 suites (RSA key exchange, or ECDHE with CBC), which
      rustls does not support. The portal (`webstream.sastra.edu`) works with
      rustls. Proposed fix: keep rustls for the portal and use
      `native-tls` (OpenSSL `vendored` on Linux/Android) for the public-site
      client only. Verify on Windows, Linux and Android.

### API quality
- [x] Replace `Result<_, String>` in `sync::SyncService` with typed `DomainError`
- [ ] Stop hiding failures as empty data: `fetch_portal_data` currently turns
      every scrape error (including an expired session) into empty lists.
      Report a partial result together with per-section errors.
- [x] Replace `println!`/`eprintln!` in library crates with the `log` facade,
      so apps decide what gets logged
- [x] Redact the password and session cookie from `Debug` output
- [ ] One documented entry point (`SyncService` or a `Client` facade) with
      rustdoc on every public item
- [ ] Add a headless example (`examples/cli.rs`) that logs in and prints data

### Captcha
- [ ] Decide how ONNX Runtime ships. `ort` uses `load-dynamic`, so the runtime
      library must be present on the device at run time. Either bundle it per
      platform or evaluate a pure-Rust runtime such as `tract`.
- [ ] Add a captcha accuracy test with a few sample images in `fixtures/`

### Storage
- [ ] Persist the session and cached data on-device; storage is currently
      in-memory only. Consider encrypting it at rest.

### Tests & CI
- [ ] Save sanitised HTML fixtures for every portal page and add parser tests
      (see `docs/portal-scraper-checklist.md`). Never commit real student data.
- [ ] GitHub Actions: fmt, clippy `-D warnings`, tests, and
      `cargo check --target aarch64-linux-android`

### Repository split
- [x] Keep this repository as the core and remove the Dioxus `app` crate
      (its history stays in git for the app repository)
- [x] Rename the project and crates to `sastrakit` / `sastrakit-*`
- [ ] Tag `v0.1.0` ([task 09](tasks/09-repo-split.md))

### Bindings for other languages
- [ ] Add an `ffi` crate with [UniFFI](https://github.com/mozilla/uniffi-rs)
      bindings for Kotlin, Swift and Python once the API is stable
- [ ] Decide how async calls cross the FFI boundary (UniFFI async support
      vs. a blocking wrapper on an internal runtime)

## Phase 3: distribution app

Tracked in [task 09](tasks/09-repo-split.md), part B.

- [ ] Create the distribution repo from the old `crates/app` history and
      depend on core through a git tag
- [ ] Move the Dioxus UI over and split `main.rs` (~78 KB) into components and views
- [ ] Bring back the offline campus map (backup of the old
      `feature/college-map` branch is kept outside the repo)
- [ ] Android and desktop release builds
