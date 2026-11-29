# 06 · Public API docs and headless example

**Owner:** _unassigned_ · **Area:** `crates/sync`, all core crates, `README.md`

## Goal

Someone who has never seen this repo can build their own SASTRA app on the
core in about 15 minutes, in any UI stack.

## Steps

1. Make `sync::SyncService` the single documented entry point. Re-export what
   apps need (`domain` types, `Storage`, `OcrDebugResult`) from it, and keep
   internals (`scraper`, `captcha` internals) out of the public API.
2. Add `#![warn(missing_docs)]` to every core crate and write rustdoc for every
   public item: what it does, which errors it returns, and whether it hits the
   network.
3. Add `crates/sync/examples/cli.rs`: read the register number and password
   from stdin, solve the captcha on-device (or print it and ask), log in, and
   print attendance and marks. Initialise `env_logger` so `RUST_LOG=debug`
   works.
4. Update the root `README.md` with what the project is, the crate diagram
   (`domain ← scraper/storage/captcha ← sync ← your app`), a quick-start
   snippet, and a link to the example.

## Done when

- [ ] `cargo doc --workspace --exclude app --no-deps` has no warnings
- [ ] `cargo run -p sync --example cli` works against the real portal
- [ ] The README quick-start compiles (use a doctest where possible)
