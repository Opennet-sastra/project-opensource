# opennet

An open-source, Android-first student portal client built in Rust and Dioxus.

## Status

Alpha / MVP — core architecture and login/portal scrapers established across a multi-crate workspace.

## Architecture

Open-source Rust crates, no backend: everything runs on the user's machine.

```
swi-portal ──► swi-core        (authenticated student portal)
scraper ─────► domain          (public sastra.edu site)
captcha                        (local OCR, used as a CaptchaSolver)
```

- **`swi-core`**: shared types, errors, `FetchResult`, `Session`, and the `HttpClient` / `CaptchaSolver` traits. No networking.
- **`swi-portal`**: read-only client for the SWI student portal (login, session, logout; page modules to come). See `docs/scraper-roadmap.md`.
- **`captcha`**: local OCR that solves the portal captcha image.
- **`scraper`**: scraper for the public SASTRA website (calendar, curriculum, faculty, banner).
- **`domain`**: data types for the public-site scraper.

## How to Build

### Commands
- Check all crates: `cargo check --workspace`
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Test: `cargo test --workspace`
- Manual portal login check: `SWI_REG_NO=... SWI_PASSWORD=... cargo run -p swi-portal --example login`
