# 05 · Persistent on-device storage

**Owner:** _unassigned_ · **Area:** `crates/storage`

## Problem

`storage::Storage` keeps the session, `PortalData` and `PublicData` in memory
only. Every app restart means logging in and scraping everything again, and
the app shows nothing while offline.

## Proposed design

- Keep the current API (`set_*` / `get_*` / `clear_session`) so `sync` and
  apps don't change.
- Add `Storage::open(dir: &Path)`. The app passes its platform data directory;
  core must not guess paths. Keep `Storage::new()` as in-memory, for tests.
- Serialise with `serde` (add `Serialize`/`Deserialize` derives in `domain`
  behind a `serde` feature) to JSON or a compact format. Write atomically
  (temp file + rename).
- **Security:** the session cookie grants account access, so store it
  encrypted, or keep it in the OS keystore (Android Keystore / Windows
  Credential Manager) and only the cached data on disk. Never store the
  password.
- Version the file format so future schema changes can migrate or discard
  old data.

## Done when

- [ ] Data survives restarting the process (test with a temp dir)
- [ ] A corrupt or old-version file is discarded cleanly, without crashing
- [ ] The session is not stored in plain text
- [ ] `clear_session()` also removes it from disk
