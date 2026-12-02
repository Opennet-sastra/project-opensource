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
4. The root `README.md` already has the crate diagram, a quick-start snippet
   and an API table. Link the example from it and keep the table in sync with
   the rustdoc.

## Done when

- [ ] `cargo doc --workspace --no-deps` has no warnings
- [ ] `cargo run -p sastrakit --example cli` works against the real portal
- [ ] The README quick-start compiles (use a doctest where possible)
