# 09 · Split the core into its own repository

**Owner:** _unassigned_ · **Do last**, after tasks 01–08 are merged.

## Goal

Two repositories:

- **core**: `domain`, `scraper`, `captcha`, `storage`, `sync`, plus `models/`,
  `fixtures/`, `docs/` and CI. No UI dependencies.
- **distribution app**: the Dioxus UI (today's `crates/app`), depending on
  core via a git tag.

## Steps

1. Create the new GitHub repository under the `Opennet-sastra` org.
2. Extract the core with its history (preserves authorship):
   ```bash
   git clone <this-repo> core && cd core
   git filter-repo --path crates/domain --path crates/scraper \
     --path crates/captcha --path crates/storage --path crates/sync \
     --path models --path fixtures --path docs --path .github \
     --path Cargo.toml --path Cargo.lock --path rust-toolchain.toml \
     --path .gitignore --path .gitattributes --path LICENSE \
     --path README.md --path CONTRIBUTING.md --path SECURITY.md \
     --path CODEOWNERS --path CHANGELOG.md --path justfile
   ```
   Then remove `app` from `[workspace] members`.
3. Tag `v0.1.0` and write `CHANGELOG.md`.
4. In the app repository, depend on core:
   ```toml
   sync = { git = "https://github.com/Opennet-sastra/<core-repo>", tag = "v0.1.0" }
   ```
   Keep the model in plain git, **not** Git LFS: Cargo does not fetch LFS
   files for git dependencies, so `include_bytes!` would embed a pointer file
   (see `models/README.md`).
5. Move the Dioxus UI into the app repository and split `main.rs` (~78 KB)
   into components. Restore the campus-map work from the
   `college-map-backup.bundle` (ask Punith).

## Done when

- [ ] The core builds and passes CI on its own
- [ ] The app builds against the core tag
- [ ] READMEs in both repos link to each other
