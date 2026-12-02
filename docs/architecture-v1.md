# sastrakit v1 architecture (build contract)

This is the shared contract for the v1 build. Every crate follows it so the
pieces snap together and the app (opennet) gets a plug-and-play API.

## Layers

```text
            ┌──────────────────────────── sastrakit (facade) ───────────────────────────┐
 app  ───►  │ Sastrakit::open(data_dir) · login · sync() events · typed reads · logout  │
            └───────┬──────────────────────────────┬─────────────────────────┬──────────┘
                    │                              │                         │
            swi-portal (scrape)            sastrakit-storage (SQLite)   scraper (public site)
            student + parent portals       migrations, typed writes,    sastra.edu alerts,
            engine + page modules          typed reads, sync_state      calendar, curriculum
                    │                              │
                 swi-core  (Error, FetchResult, Raw, Session, Credentials, traits)
```

* **swi-core**: contracts only. No networking, no HTML.
* **swi-portal**: read-only clients for both portals. Pages are parsed into
  typed structs. Nothing is saved here.
* **sastrakit-storage** (`crates/storage`): SQLite via `rusqlite` (bundled).
  It owns the schema and migrations. Each resource has a typed write
  (`replace_*`, which runs in a transaction and updates `sync_state`) and a
  typed read. It knows nothing about HTTP.
* **scraper** (public site): `sastra.edu`, no login.
* **sastrakit** (`crates/sastrakit`, stage 3): wires scrape → store, runs the
  priority sync, and emits events. It is the only crate an app needs.

## Portals

| Portal | Base path | Password field | Notes |
|---|---|---|---|
| Student (SWI) | `/sastrapwi/` | password | primary |
| Parent | `/sastraparentweb/` | DOB as `DDMMYYYY` | same form (`#frmLogin`: `txtRegNumber`, `txtPwd`, `txtPA`, `answer`), same `stickyImg?ms=` captcha, own `JSESSIONID` (Path=/sastraparentweb). Used as a fallback source. |

`swi-portal` takes `PortalKind::{Student, Parent}` in the client constructor.
Host pin, read-only guard, pacing and expiry detection apply to both.

## Page engine rules (swi-portal)

1. Check the HTTP status before parsing. An empty 404, or the login form, means `SessionExpired`.
2. Check the structural markers first. If they are missing, the result is `LayoutChanged`, never an empty list.
3. A structurally valid page with zero rows gives `FetchResult::Empty`.
4. Each page module exposes `parse(html: &str) -> FetchResult<T>`, which is pure and unit-testable,
   and `fetch(&client, &session) -> Result<FetchResult<T>>`.
5. Normalise dates to `NaiveDate`, times to `NaiveTime`, money to integer paise. Key fields keep their raw text (`Raw<T>`).
6. The course code is the join key. Keep the exact portal form and also derive `base_code` (suffix stripped).

## Storage rules

* Dates are stored as `YYYY-MM-DD`, times as `HH:MM`, instants as unix seconds (UTC), money as integer paise. Tables are `STRICT`.
* Sections A–F are written only by sync. Section G (`user_*`) is written only by the app. A re-scrape never touches G.
* A write takes the parsed struct plus a content hash. If the hash is unchanged, the write is skipped and only `sync_state` is touched.
* The write returns a `ChangeSet` (inserted / removed / changed keys) so the app can toast "new marks".
* `Store::wipe()` deletes everything, and is what logout calls.
* Credentials are stored as ciphertext only. Encryption goes through a `Vault` trait that the app supplies (Android Keystore, OS keyring).

## Credential vault (`sastrakit-vault`)

* `OsVault` implements `Vault` with envelope encryption: a random 32-byte data key seals each secret with AES-256-GCM (fresh 12-byte nonce, key alias bound as AAD). `Sealed.key_alias` is `sastrakit-v1:<service>:<account>`.
* The data key lives in OS secure storage: `keyring` on Linux (Secret Service, keyutils fallback), Windows and macOS; on Android it is wrapped by a non-exportable `AndroidKeyStore` AES key and the wrapped blob is a file in a host-given directory.
* Threat model: protects the SQLite file at rest (copy, backup, other apps). It does not defend against malware running as the same user (desktop) or a rooted device with the unlocked keystore. Losing the key (`forget()`, keyring wipe) makes stored credentials unreadable, so the app must treat a decrypt error as "ask the user to log in again".
* Hosts enable it with the `os-vault` feature of `sastrakit` and pass `Arc<OsVault>` to `Sastrakit::open`.

## Manual verification

* `cargo run -p swi-portal --example capture`: logs in and saves the raw HTML of every page to
  `$SASTRAKIT_CAPTURE_DIR` (default `~/.sastrakit-captures`, outside the repo). Captures are never committed.
* `cargo run -p swi-portal --example fetch -- <page|all>`: logs in and prints the parsed data as JSON.
* `cargo run -p scraper --example public`: prints public-site data.

## Build stages

1. Engine + parent login + capture/fetch examples · storage crate · public-site TLS + alerts (parallel).
2. Page modules, parsed against captured HTML (parallel, one agent per group of pages).
3. `sastrakit` facade: sync engine with priorities, change events, and offline-first reads. Then opennet migrates onto it.
