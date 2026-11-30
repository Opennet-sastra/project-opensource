<div align="center">

# sastrakit

**The open toolkit for SASTRA student apps.**
Login, on-device captcha solving and portal scraping in one Rust library.
Your data never leaves your phone. Bring your own UI.

[![CI](https://github.com/Opennet-sastra/sastrakit/actions/workflows/ci.yml/badge.svg)](https://github.com/Opennet-sastra/sastrakit/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/rust-stable-orange.svg)
![Status](https://img.shields.io/badge/status-alpha-yellow.svg)

[Quick start](#quick-start) · [Building an app](#building-an-app-on-sastrakit) · [Architecture](#architecture) · [Roadmap](docs/ROADMAP.md) · [Open tasks](docs/tasks/README.md) · [Contributing](#contributing)

</div>

---

## Why sastrakit?

Every SASTRA student app ends up re-solving the same problems: logging into
the portal, solving its captcha, and parsing fragile HTML. sastrakit solves them
**once**, in a reusable Rust library, so you can focus on your app.

This repository is **only the library**. It has no UI and no UI framework
dependencies. Apps live in their own repositories and depend on it.

- 🔒 **Private by design.** No backend, no third-party APIs, no analytics.
  The library talks only to SASTRA's own websites, and your password never goes
  anywhere else.
- 🧠 **On-device captcha solving.** A bundled ONNX OCR model reads the portal
  captcha locally, with no network round-trip.
- 🧩 **UI-agnostic.** Plain Rust types and async functions. Use them from
  Dioxus, Tauri, Slint, egui, a CLI or a bot. Bindings for Kotlin, Swift and
  Python are [planned](#using-sastrakit-from-other-languages).
- ⚡ **Fast and small.** Native code, a size-optimised release profile, and no
  JavaScript runtime.
- 🛡️ **Secure defaults.** TLS verification is always on, `unsafe` code is
  forbidden workspace-wide, and secrets are redacted from `Debug` output.

## What you get

| Source | Data |
|---|---|
| **Student portal** (`webstream.sastra.edu`, login required) | Profile · Attendance · Internal marks · Grades & GPA · Exam schedule · Hostel · Absent hours · Course history |
| **Public website** (`sastra.edu`, no login) | Academic updates · News & events · Curriculum & syllabus PDFs · Faculty directory · Academic calendar |

## Quick start

Add the library to your project. It isn't on crates.io yet, so use the git
repository (pin a tag or `rev` once releases exist):

```toml
[dependencies]
sastrakit = { git = "https://github.com/Opennet-sastra/sastrakit" }
tokio     = { version = "1", features = ["rt-multi-thread", "macros"] }
```

Log in and read your attendance:

```rust
use sastrakit::{Credentials, DomainError, SyncService};

#[tokio::main]
async fn main() -> Result<(), DomainError> {
    let svc = SyncService::default();

    // 1. Get a captcha and solve it on-device (no server involved).
    let captcha = svc.fetch_captcha().await?;
    let code = svc
        .try_solve_captcha(&captcha.data_uri)
        .unwrap_or_else(|| ask_user_to_type(&captcha.data_uri));

    // 2. Log in and scrape everything into local storage.
    let creds = Credentials {
        reg_number: "123456789".into(),
        password: "••••••••".into(),
    };
    svc.login_and_sync(&creds, &code, &captcha.session_id).await?;

    // 3. Read the cached data and render it however you like.
    let data = svc.storage().get_portal_data();
    for subject in &data.attendance {
        println!("{:<10} {:>3}%", subject.code, subject.percentage);
    }
    Ok(())
}

fn ask_user_to_type(captcha_image: &str) -> String {
    // Show `captcha_image` (a data: URI) in your UI and return what the user types.
    todo!()
}
```

Public-site data needs no login:

```rust
svc.refresh_public().await?;
let public = svc.get_public_data(); // updates, news, curriculum, faculty, calendar
```

## Building an app on sastrakit

`sastrakit::SyncService` is the only type your app needs. It re-exports every
data type from `domain` (`PortalData`, `PublicData`, `Credentials`,
`DomainError`, …), so you don't have to depend on the other crates directly.

| Method | Network | What it does |
|---|---|---|
| `fetch_captcha()` | portal | Starts a login session and returns the captcha image as a `data:` URI. |
| `try_solve_captcha(uri)` | none | Reads the captcha with the on-device model. Returns `None` if it can't, so show the image to the user. |
| `login_and_sync(creds, code, session_id)` | portal | Logs in and scrapes every portal section into storage. |
| `refresh()` | portal | Re-scrapes the portal with the stored session. Returns `DomainError::Auth` when there is no session. |
| `refresh_public()` | public site | Scrapes the public website (dozens of pages). Run it in the background. |
| `storage().get_portal_data()` / `get_public_data()` | none | Return the last cached snapshot. |

Things to know when you build a UI on it:

- **Async runtime.** The API is `async` and uses `reqwest`, so run it on a
  Tokio runtime. `SyncService` is `Clone` and cheap to share between tasks.
- **Always have a captcha fallback.** On-device OCR is good but not perfect.
  If `try_solve_captcha` returns `None` or the login fails with a captcha
  error, show `captcha.data_uri` as an image and let the user type it.
- **Logging.** The library logs through the [`log`](https://docs.rs/log)
  facade and never prints. Install a logger in your app to see its output,
  e.g. `env_logger` on desktop or `android_logger` on Android.
- **ONNX Runtime.** Captcha OCR loads ONNX Runtime dynamically, so the shared
  library must be available on the device at run time. Bundling it per
  platform is tracked in [task 03](docs/tasks/03-onnx-runtime.md). Until then,
  fall back to manual captcha entry.
- **Storage is in-memory.** Data is lost when your app exits. Persistent
  storage is tracked in [task 05](docs/tasks/05-persistent-storage.md).

## Using sastrakit from other languages

The goal is for apps in any stack to use the same Rust scraper. The plan is to
add an `ffi` crate to this repository, so bindings are versioned together with
the API:

| Target | Tool | Status |
|---|---|---|
| Kotlin (Android), Swift (iOS), Python | [UniFFI](https://github.com/mozilla/uniffi-rs) | Planned, once the API is stable |
| Node.js / Electron | [napi-rs](https://napi.rs) | On request |
| Web browsers (WASM) | — | **Not supported.** Browsers block cross-origin requests to the portal, so a web app can't log in directly. |

Until then, Rust UI frameworks (Dioxus, Tauri, Slint, egui, …) can use the
library directly.

## Architecture

The workspace has a strict layered design. Arrows point to dependencies:

```text
                ┌──────────────┐
                │   your app   │   lives in its own repository
                └──────┬───────┘
                       ▼
                ┌──────────────┐
                │  sastrakit   │   the single entry point: SyncService
                └──┬────┬────┬─┘
          ┌────────┘    │    └────────┐
          ▼             ▼             ▼
   ┌────────────┐ ┌───────────┐ ┌───────────┐
   │  scraper   │ │  captcha  │ │  storage  │
   │ portal +   │ │ on-device │ │  session  │
   │ public web │ │ ONNX OCR  │ │  + cache  │
   └─────┬──────┘ └───────────┘ └─────┬─────┘
         └──────────────┬─────────────┘
                        ▼
                 ┌────────────┐
                 │   domain   │   types, traits, errors (no I/O)
                 └────────────┘
```

| Package (folder) | Responsibility |
|---|---|
| [`sastrakit-domain`](crates/domain) | Data types (`PortalData`, `PublicData`, …), the `PortalSource`/`PublicSource` traits and `DomainError`. No I/O. |
| [`sastrakit-scraper`](crates/scraper) | HTTP and HTML parsing. `portal::student` handles the authenticated portal; `public` handles the public website. |
| [`sastrakit-captcha`](crates/captcha) | Embedded ddddocr ONNX model, image preprocessing and CTC decoding. |
| [`sastrakit-storage`](crates/storage) | Thread-safe store for the session and the latest scraped data. |
| [`sastrakit`](crates/sync) | `SyncService` wires the pieces together and re-exports every data type. **Apps depend only on this.** |

Inside the workspace the crates refer to each other by their short names
(`domain`, `scraper`, …), so the diagram uses those.

The dependency rules are enforced in review (see [CONTRIBUTING.md](CONTRIBUTING.md)).
`scraper` and `storage` never depend on each other, and only `sync` wires
concrete sources together.

## Building from source

**Prerequisites:** Rust stable. The exact toolchain is pinned in
`rust-toolchain.toml`, and `rustup` picks it up automatically. No UI
toolkit, WebView or NDK is needed.

```bash
git clone https://github.com/Opennet-sastra/sastrakit
cd sastrakit

# The same gate CI runs
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

With [`just`](https://github.com/casey/just) installed, `just check` runs all
three and `just doc` builds the API docs.

Parser tests use saved HTML in [`fixtures/`](fixtures), so they need no
network access and no SASTRA account.

## Status

sastrakit is **alpha**. The library works end to end against the student
portal, but the API may still change before `v0.1.0`. Known gaps are tracked as
assignable tasks. The main ones are:

- Public-site requests currently fail the TLS handshake ([task 01](docs/tasks/01-public-site-tls.md))
- Scrape errors are reported as empty data ([task 02](docs/tasks/02-portal-error-reporting.md))
- On phones, captcha solving needs ONNX Runtime bundled ([task 03](docs/tasks/03-onnx-runtime.md))
- Storage is in-memory only ([task 05](docs/tasks/05-persistent-storage.md))

The full plan is in [docs/ROADMAP.md](docs/ROADMAP.md).

## Contributing

Contributions are very welcome, from first-timers too.

1. Pick a task from [`docs/tasks/`](docs/tasks/README.md), or open an issue.
2. Create a branch, keep the PR focused, and use
   [conventional commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:` …).
3. Make sure the CI gate above passes.

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. **Never commit credentials,
session cookies or real student data**, including in test fixtures.

UI and app features don't belong here. Contribute them to an app repository
instead, and open an issue here if the app needs something the library
doesn't offer yet.

## Security

Found a vulnerability, for example credential handling, session leaks or TLS?
Please **don't** open a public issue. Follow [SECURITY.md](SECURITY.md).

## Responsible use

sastrakit is an unofficial, independent community project. It is **not affiliated with,
endorsed by, or supported by SASTRA Deemed University**. It only accesses data
that you can already see with your own login.

If you build on it:

- Only ever log in with the user's own account, and keep their credentials on
  their device.
- Don't scrape in bulk or poll aggressively. Refresh when the user asks, or at
  most every few hours in the background.
- Follow the university's policies.

## License

Dual-licensed under either of [MIT](https://opensource.org/licenses/MIT) or
[Apache-2.0](http://www.apache.org/licenses/LICENSE-2.0), at your option.
Unless you explicitly state otherwise, any contribution you submit is dual
licensed the same way, without additional terms.

## Acknowledgements

- [ddddocr](https://github.com/sml2h3/ddddocr) for the OCR model used to read captchas (MIT)
- [reqwest](https://github.com/seanmonstar/reqwest), [scraper](https://github.com/causal-agent/scraper)
  and [ort](https://github.com/pykeio/ort)
