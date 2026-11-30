# 09 · Release `v0.1.0` and start the app repository

**Owner:** _unassigned_ · **Do after** tasks 01–06 are merged.

## Background

This repository is now the library only. The Dioxus demo app that used to
live in `crates/app` was removed from the workspace. Its full history is
still in git (last present in commit `99ad12c`), so the app repository can be
started from it without losing authorship.

## Part A: release the library (this repository)

1. Make sure CI is green and the README quick-start still compiles.
2. Decide on crate names before anyone depends on them. `scraper`, `sync`,
   `storage` and `domain` are too generic for crates.io (`scraper` already
   clashes with the HTML parser we depend on). Either prefix them
   (`opennet-sync`, …) or publish one `opennet` facade crate.
3. Move the `[Unreleased]` section of `CHANGELOG.md` to `[0.1.0]`.
4. Tag `v0.1.0` and create a GitHub release.

## Part B: create the app repository

1. Create the repository under the `Opennet-sastra` org.
2. Extract the old app with its history:
   ```bash
   git clone https://github.com/Opennet-sastra/project-opensource opennet-app
   cd opennet-app
   git filter-repo --subdirectory-filter crates/app
   ```
   This keeps only the app's files and their history, moved to the
   repository root.
3. Depend on the library through the tag:
   ```toml
   sync = { git = "https://github.com/Opennet-sastra/project-opensource", tag = "v0.1.0" }
   ```
   For local work on both repositories at once, point the dependency at a
   local checkout with `[patch]` instead of editing the tag:
   ```toml
   [patch."https://github.com/Opennet-sastra/project-opensource"]
   sync = { path = "../project-opensource/crates/sync" }
   ```
4. Bring back the workspace settings the app needs (`dioxus = "=0.7.10"`
   with the `mobile` feature, the release profile, `rust-toolchain.toml`),
   and the `run` / `desktop` / `apk` recipes from the old `justfile`.
5. Split `main.rs` (~78 KB) into components and views. Restore the
   campus-map work from the `college-map-backup.bundle` (ask Punith).
6. Install a logger in `main()`: `env_logger` on desktop and
   `android_logger` on Android, behind `cfg(target_os)`. The library logs
   through `log` and prints nothing on its own.
7. Verify on Windows and Android: captcha auto-fill, login, every portal tab
   and the public tabs.

The model file is in plain git, **not** Git LFS, and must stay that way:
Cargo does not fetch LFS files for git dependencies, so `include_bytes!`
would embed a pointer file (see `models/README.md`).

## Done when

- [ ] `v0.1.0` is tagged and the CHANGELOG is updated
- [ ] The app builds against the tag on Windows and Android
- [ ] The READMEs of both repositories link to each other
