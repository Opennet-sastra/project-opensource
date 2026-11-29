# 02 · Report scrape errors instead of empty data

**Owner:** _unassigned_ · **Area:** `crates/scraper/src/portal/student.rs`,
`crates/scraper/src/public/mod.rs`, `crates/domain`, `crates/sync`

## Problem

`SastraPortalSource::fetch_portal_data` runs eight scrapers and swallows every
error:

```rust
let attendance = scrape_attendance(..).await.unwrap_or_default();
let profile    = scrape_profile(..).await.ok();
```

So an expired session, a network failure or a changed HTML layout all show up
as "you have no attendance". The app cannot tell the user to log in again, and
we cannot spot broken parsers. `SastraPublicSource::fetch_public_data` does the
same for public sections.

## Proposed fix

1. Detect an expired session. The portal redirects to the login page; check
   the response URL or a login-form marker and return
   `DomainError::Auth("session expired")`.
2. If **every** section fails with `Auth`, return `Err(DomainError::Auth(..))`
   so `SyncService::refresh` can tell the UI to log in again.
3. Otherwise return a partial result with per-section errors. Suggested shape,
   in `domain`:
   ```rust
   pub struct PortalData {
       // …existing fields…
       pub errors: Vec<SectionError>,
   }
   pub struct SectionError { pub section: Section, pub error: DomainError }
   ```
4. Apply the same pattern to `PublicData`.
5. Log each failed section with `log::warn!`.

## Done when

- [ ] An expired session surfaces as `DomainError::Auth` from `SyncService::refresh`
- [ ] A single failing section keeps the other sections' data and appears in `errors`
- [ ] Unit tests cover: all sections OK, one section failing, expired session
- [ ] `docs/scraper-plan.md` updated if the design changes
