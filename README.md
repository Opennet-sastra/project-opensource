<div align="center">

# opennet

**An open-source Rust core for building SASTRA student apps.**
It logs in, solves the captcha and scrapes your data entirely on your device.
Bring your own UI.

[![CI](https://github.com/Opennet-sastra/project-opensource/actions/workflows/ci.yml/badge.svg)](https://github.com/Opennet-sastra/project-opensource/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/rust-stable-orange.svg)
![Status](https://img.shields.io/badge/status-alpha-yellow.svg)

[Quick start](#quick-start) · [Architecture](#architecture) · [Roadmap](docs/ROADMAP.md) · [Open tasks](docs/tasks/README.md) · [Contributing](#contributing)

</div>

---

## Why opennet?

Every SASTRA student app ends up re-solving the same problems: logging into
the portal, solving its captcha, and parsing fragile HTML. opennet solves them
**once**, in a reusable Rust library, so you can focus on the app.

- 🔒 **Private by design.** No backend, no third-party APIs, no analytics.
  The library talks only to SASTRA's own websites, and your password never goes
  anywhere else.
- 🧠 **On-device captcha solving.** A bundled ONNX OCR model reads the portal
  captcha locally, with no network round-trip.
- 🧩 **UI-agnostic core.** Plain Rust types and async functions. Use them from
  Dioxus, Tauri, Slint, egui or a CLI, or wrap them over FFI for
  Kotlin/Swift/Flutter.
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

Add the core to your project. It isn't on crates.io yet, so use the git
repository:

```toml
[dependencies]
sync  = { git = "https://github.com/Opennet-sastra/project-opensource" }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

Log in and read your attendance:

```rust
use sync::{Credentials, DomainError, SyncService};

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

## Architecture

The workspace is a strict layered design. Arrows point to dependencies:

```text
                ┌──────────────┐
                │  your app /  │   Dioxus demo in crates/app
                │     UI       │
                └──────┬───────┘
                       ▼
                ┌──────────────┐
                │     sync     │   the single entry point: SyncService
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

| Crate | Responsibility |
|---|---|
| [`domain`](crates/domain) | Data types (`PortalData`, `PublicData`, …), the `PortalSource`/`PublicSource` traits and `DomainError`. No I/O. |
| [`scraper`](crates/scraper) | HTTP and HTML parsing. `portal::student` handles the authenticated portal; `public` handles the public website. |
| [`captcha`](crates/captcha) | Embedded ddddocr ONNX model, image preprocessing and CTC decoding. |
| [`storage`](crates/storage) | Thread-safe store for the session and the latest scraped data. |
| [`sync`](crates/sync) | `SyncService` wires the pieces together. **Apps depend only on this.** |
| [`app`](crates/app) | Reference Dioxus UI for Android and desktop. It will move to its own repository. |

The dependency rules are enforced in review (see [CONTRIBUTING.md](CONTRIBUTING.md)).
`scraper` and `storage` never depend on each other, and only `sync` wires
concrete sources together.

## Building from source

**Prerequisites:** Rust stable. The exact toolchain is pinned in
`rust-toolchain.toml`, and `rustup` picks it up automatically. To work on the
demo app you also need the [Dioxus CLI](https://dioxuslabs.com/) (`dx`), and
for Android the NDK (r26 or r27).

```bash
git clone https://github.com/Opennet-sastra/project-opensource
cd project-opensource

# Core library: the same gate CI runs
cargo fmt --all -- --check
cargo clippy --workspace --exclude app --all-targets -- -D warnings
cargo test --workspace --exclude app
```

Demo app (needs [`just`](https://github.com/casey/just)):

```bash
just run      # Windows desktop
just apk      # Android APK (arm64)
```

Parser tests use saved HTML in [`fixtures/`](fixtures), so they need no
network access and no SASTRA account.

## Status

opennet is **alpha**. The core works end to end against the student portal.
Known gaps are tracked as assignable tasks. The main ones are:

- Public-site requests currently fail the TLS handshake ([task 01](docs/tasks/01-public-site-tls.md))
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

## Security

Found a vulnerability, for example credential handling, session leaks or TLS?
Please **don't** open a public issue. Follow [SECURITY.md](SECURITY.md).

## Disclaimer

opennet is an independent, community project. It is **not affiliated with,
endorsed by, or supported by SASTRA Deemed University**. It only accesses data
that you can already see with your own login. Use it with your own account,
responsibly, and in line with the university's policies.

## License

Dual-licensed under either of [MIT](https://opensource.org/licenses/MIT) or
[Apache-2.0](http://www.apache.org/licenses/LICENSE-2.0), at your option.
Unless you explicitly state otherwise, any contribution you submit is dual
licensed the same way, without additional terms.

## Acknowledgements

- [ddddocr](https://github.com/sml2h3/ddddocr) for the OCR model used to read captchas (MIT)
- [reqwest](https://github.com/seanmonstar/reqwest), [scraper](https://github.com/causal-agent/scraper),
  [ort](https://github.com/pykeio/ort) and [Dioxus](https://github.com/DioxusLabs/dioxus)
