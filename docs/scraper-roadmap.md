# Scraper Roadmap: Private Student Portal (SWI)

Plan for the full rebuild of the authenticated student-portal scraper. Old scraper code is **not**
reused. Data scope is the "Private Data" section of `docs/Inventory.md`. Captcha/OCR is a separate
track; the scraper only sees a solver interface.

**How to use this file.** Each phase is done in its own chat session. A session reads sections 1 to 6
(common material), does its phase, then updates section 8 (status) and section 9 (session log) before
it ends. Page phases (3 to 14) run their own Q/A for that page using the template in section 7.
This file is the source of truth; do not rely on chat history.

---

## 1. Goal and constraints (apply to every phase)

- Open-source Rust crate. Third parties build their own apps on it; our own Dioxus app uses it too.
- **Serverless:** everything runs on the user's machine. No backend, no hosted API, no third-party
  services, no telemetry. Credentials go only to the official portal host.
- Rust crate only for v1: no FFI, bindings, sidecar or CLI product. (A small `examples/` binary is
  used for manual verification.)
- Platform independence comes from Dioxus; each target (desktop, Android, iOS if wanted) is
  verified by `cargo check`/manual run. **Web/WASM is unsupported** (portal is cross-origin).
- Strictly **read-only**: the scraper never calls a state-changing endpoint (leave applications,
  grievances, password change, payments, logout is the only session action allowed).
- No headless browser, ever. HTTP + HTML (or JSON where the portal offers it).
- Raw data only. Calculations, insights and business logic belong to the consuming app.

## 2. Settled decisions

| Area | Decision |
|---|---|
| Module layout | One module per SWI subpage; a module may contain several files (e.g. `attendance/{attendance_a, attendance_b, hour_wise, absent_details}.rs`) |
| Public API | Resource-based: `client.attendance().fetch().await`, `client.timetable().fetch().await`, ... |
| Result type | `FetchResult<T> = Fresh(T) / Empty / Failed(Error)`; partial results preserved; a failure is never shown as empty |
| Errors | Detailed enum with context: `Network`, `Timeout`, `SessionExpired`, `InvalidCredentials`, `WrongCaptcha`, `PortalDown`, `LayoutChanged`, `Parse`, `RateLimited`, `AccessDenied`, `AuthenticationRequired`, `Cancelled`, `Configuration`, `Unsupported` |
| Raw values | Keep original strings next to parsed values, selectively (key fields) |
| Identifiers | Course code is the stable identifier across modules |
| Derived data | None in the scraper |
| Build order | Modules follow the order in `Inventory.md` |
| Verification | Basic manual run per module; **no test fixture files for now** |

## 3. Assumed defaults (confirm or change in Phase 0)

These were recommended but not explicitly confirmed. Treat as defaults until Phase 0 records a decision.

- Async only (no blocking wrapper). `reqwest` by default behind a small `HttpClient` trait (for mocking and custom proxies).
- Cargo workspace: `core` (types, errors, `FetchResult`, `Session`, traits), `portal` (HTTP, auth, engine, modules),
  `captcha` (separate track). The fate of the existing crates is decided in Phase 0.
- HTML parsing with CSS selectors (`scraper` crate); regex only for tiny text patterns.
- Credentials never persisted by the crate (memory only, wiped after use); the app owns storage; the crate may accept a
  secure-storage callback for the session. Passwords, cookies and student data are never logged.
- Credentials are hard-pinned to the official portal host.
- Politeness on by default: rate limit, low concurrency, jitter, honest User-Agent.
- `Session` is opaque and serializable. Expiry is reported as `SessionExpired`; auto re-login is opt-in.
- Dates/times: ISO-8601 with IST made explicit (G51 still open).
- Public API is semver-versioned from 0.1, documented as unstable until 1.0.
- CI gates: `fmt`, `clippy -D warnings`, build, `cargo check` for the Android target.

## 4. Architecture overview

```text
core/      FetchResult<T>, Error (+context), Session, Raw<T> (raw string + parsed), traits:
           HttpClient, CaptchaSolver, SessionStore(optional)
portal/
  http/    client setup, cookies/headers, redirects, timeouts, rate limit, read-only guard, host pin
  auth/    captcha fetch -> solver -> login -> Session; logout; expiry detection
  engine/  fetch page -> validate response (login page? error page? layout markers?) -> parse -> FetchResult
  parse/   table/row helpers, text normalisation, date/time (IST) and number helpers
  modules/ one directory per SWI subpage (profile, courses, assessment, timetable, marks, attendance, ...)
  client   Client facade: client.<resource>().fetch(), plus fetch_all() returning per-module results
examples/  manual-run binary: login, fetch a module, print JSON
```

Shared rules enforced by the engine (modules do not reimplement them):
1. Check HTTP status before parsing.
2. Detect login/redirect/error pages returned with HTTP 200 -> `SessionExpired` / `AuthenticationRequired`.
3. Check structural markers before parsing; missing markers -> `LayoutChanged` (never an empty list).
4. A page that is structurally valid but has no rows -> `Empty`.
5. One request per distinct page; one response may feed several modules or files.
6. Bounded timeouts; retry only transient network/server failures.

## 5. Conventions

- Branch per phase, PR into `main` (never push directly). Conventional commit messages. Tooling files
  (`.claude/`, `.gortex/`, `CLAUDE.md`, `AGENTS.md`, `docs/brainstrom.md`) stay out of git.
- Real student data must never be committed. Page HTML used while developing a module stays local
  (outside the repo or gitignored) and is sanitized if it is ever shared.
- Every public item has rustdoc. Library crates log through the `log` facade only.
- Done for a module: endpoint confirmed, parser returns typed data + typed errors, wired into the client facade,
  manual run verified against the real portal, rustdoc written, status table updated.

## 6. Phases

| # | Phase | Output | Depends on |
|---|---|---|---|
| 0 | Foundations and contracts | Workspace, core types, error enum, `FetchResult`, traits, politeness config, logging/redaction rules, confirmed defaults | none |
| 1 | Auth and session | Login flow (reg no + password + captcha via `CaptchaSolver`), `Session`, expiry detection, logout, retry policy | 0, a real login capture |
| 2 | Scrape engine and parse helpers | Request layer, response validation, structural-marker checks, table/text/date helpers, module template, manual-run example | 0, 1 |
| 3 | Student Profile | name, register no, photo URL, programme, specialization, current semester | 2 |
| 4 | Courses (current semester) | Table A courses; Table B GCR details | 2 |
| 5 | End Semester Assessment | Assessment rows (multiple per course preserved) | 2 |
| 6 | Timetable | Weekly grid (incl. empty periods) + course/faculty details | 2 |
| 7 | Internal Marks | CIA marks + component details | 2 |
| 8 | Attendance | Course-wise + cumulative/monthly + overall summary | 2 |
| 9 | Hour Wise Attendance | Date + period records and summary values | 2 |
| 10 | Absent Details | Every absence record (correlation with timetable is the app's job) | 2 |
| 11 | Exam Schedule | Complete schedule table | 2 |
| 12 | Credits / Marks | Marks and grades, SGPA per semester, CGPA | 2 |
| 13 | Fee Collections | Full payment history | 2 |
| 14 | Fee Due | Due records by category (SASTRA, Hostel, SRC, Chennai Campus) | 2 |
| 15 | Facade, docs, release | `Client`, `fetch_all()`, rustdoc, README + examples, CI, tag 0.1.0 | 3 to 14 |

Phases 3 to 14 are independent of each other once Phase 2 is done and may be run in any order or in parallel
sessions; the default order is the Inventory order. Pages that share one portal request (found in a page session) must
note it in section 9 so the engine reuses the response.

### Phase details

**Phase 0: Foundations and contracts.** Confirm section 3 defaults. Decide what happens to the existing crates.
Define `FetchResult`, the error enum with context fields, `Raw<T>`, `Session`, the `HttpClient` and `CaptchaSolver`
traits, config (timeouts, rate limit, User-Agent, host pin). Decide the `fetch()` return shape: `FetchResult<T>` directly,
or `Result<FetchResult<T>, Error>` with the outer error only for call-level failures (`Cancelled`, `Configuration`).
Decide date/time representation (G51) and fetch granularity / duplicate-request handling (G54).

**Phase 1: Auth and session.** Needs one real login captured in DevTools (sanitized HAR is ideal). Questions to settle:
what the token is, whether the flow is multi-step, hidden fields/CSRF, session lifetime and concurrency, lockout after wrong
attempts (sets the retry budget), logout endpoint. Captcha OCR itself is out of scope: the scraper calls `CaptchaSolver`.

**Phase 2: Engine and helpers.** Build the generic fetch -> validate -> parse -> `FetchResult` pipeline, table helpers,
normalisation (nbsp, whitespace, number/date formats), and a module template that page phases copy. Build the `examples/`
manual-run binary used to verify every later phase.

**Phases 3 to 14: one page each.** Run the page Q/A (section 7) first, then implement. Field lists come from
`docs/Inventory.md`; do not restate them here.

**Phase 15: Facade and release.** `Client` ties modules together; `fetch_all()` returns one `FetchResult` per module and
never lets one failure hide the others. Final rustdoc pass, README, examples, CI, `0.1.0` tag. Distribution-app work is separate.

## 7. Page session template (Phases 3 to 14)

Start each page session with this Q/A, record answers in section 9, then implement.

1. **Page and access:** URL, HTTP method, query/form parameters, any per-page token. Is it reached from a sidebar action or a
   direct URL? Does it require a selection first (semester, course)?
2. **Read-only check:** can this page change server state in any way? (If yes, how do we avoid it?)
3. **Format:** server-rendered HTML or a JSON/XHR response? Does any content need JavaScript?
4. **Sample response:** provide a real page response (saved HTML or pasted source). Never write selectors from the parent page's
   JavaScript alone. Provide an empty-state example if one exists.
5. **Structure and markers:** which headers/ids/table captions prove the layout is intact (used for `LayoutChanged`)?
6. **Fields:** map each Inventory field to a table/column; note anything extra worth keeping. Which fields keep a raw string?
7. **Quirks:** encoding, nbsp, date/time formats, blank cells, merged cells, pagination, multiple tables on one page.
8. **Overlap:** does this response share data/requests with another page? Reuse the response instead of re-fetching.
9. **Empty vs failed:** what does a genuinely empty result look like, and what do a logged-out or error response look like?
10. **Identifiers:** which field is the course code (or other join key) and how is it formatted?
11. **Manual verification:** exact steps to run the example against the real portal and what output proves it works.

Output of the session: the module, the example wiring, rustdoc, and a filled entry in sections 8 and 9.

## 8. Status

| # | Phase | Status | PR | Notes |
|---|---|---|---|---|
| 0 | Foundations | done | | `swi-core` crate; decisions in section 9 |
| 1 | Auth and session | done (live verified) | | `swi-portal` auth; verified with a real account on 2026-11-29 |
| 2 | Engine and helpers | done (offline-tested; capture not yet run live) | | `engine`, `parse`, `modules` (`Page`, `PageId` registry); parent portal via `PortalKind`; `capture` / `fetch --offline` examples. See 2026-12-01 log |
| 3 | Student Profile | done (offline-verified on student + parent captures) | | `modules::profile`: `Home` (home.jsp "Your/Wards Info" panel → reg no, name, programme, semester) and `GeneralProfile` (resource 1: name, reg no, photo path, gauges; DOB/parent/gender never parsed). Synced (`Home` only) via new `Store::replace_profile`. See 2026-12-02 academics log |
| 4 | Courses | done (offline-verified on student + parent captures) | | `modules::courses` (resource 4): every semester's courses + syllabus attachment link → `replace_courses` once per semester. Resource 40 "Courses (Current Semester)" (`modules::current_courses`: Table A courses + Table B faculty/GCR code) is merged into the current semester's rows (`enrollments.gcr_code`, `faculty.staff_code`, migration 0006). See 2026-12-02 academics extras log |
| 5 | End Semester Assessment | done (offline-verified on student + parent captures) | | `modules::end_sem_assessment` (resource 57): one row per assessment, a course may have a conventional and a non-conventional row (both kept) → new `end_sem_assessments` table (migration 0006). See 2026-12-02 academics extras log |
| 6 | Timetable | done (offline-verified on student + parent captures) | | `modules::timetable`: grid (day × period, `CODE-SECTION`), bell schedule (12-hour clock, normalised to 24h), course/faculty/venue table → `timetable_slots` + `period_times` |
| 7 | Internal Marks | done (offline-verified on student + parent captures) | | `modules::internal_marks` (resource 22): CIA totals + components, raw text kept (`Absent` ≠ 0) → `internal_marks` (CIA total as component `CIA Mark`) |
| 8 | Attendance | done (offline-verified on student + parent captures) | | `modules::attendance` (resource 7): course-wise + cumulative monthly; no overall row exists. Synced to `attendance_summary` + `attendance_monthly`. See 2026-12-01 attendance/hostel log |
| 9 | Hour Wise Attendance | done (offline-verified on student + parent captures) | | `modules::hour_wise` (`academy/studentHourWiseAttendance.jsp`, both portals; the earlier 404 was a wrong path): date × period grid, raw status per hour, summary from hidden inputs. Primary source of `attendance_logs` (every hour, raw status), resource 25 adds course codes / is the fallback. See 2026-12-02 hour-wise log |
| 10 | Absent Details | done (offline-verified on student + parent captures) | | `modules::absent_hours` (resource 25): one row per absent hour (date, period 1-8, course). Merged into `attendance_logs` (course codes; fallback when the hour-wise grid fails) |
| 11 | Exam Schedule | done (offline-verified on student + parent captures) | | `modules::exam_schedule`: resources 23 (schedule), 29 (nominal roll) → `exam_schedules` (hall plan 27 removed by owner decision; venue/seat stay empty) |
| 12 | Credits / Marks | done (offline-verified on student + parent captures) | | `modules::grades` (resource 28): grades, SGPA table, CGPA row → `grades` + `semester_results` |
| 13 | Fee Collections | done (offline-verified on student + parent captures) | | `modules::fee_collections` (resource 12, both portals) + `modules::fee_receipts` (resource 39, student only: real receipt numbers) → `payment_receipts`. See 2026-12-02 logs |
| 14 | Fee Due | done (offline-verified on all four tabs; SRC / Chennai only in their empty state) | | `modules::fee_due` (`Feedue.jsp?arg=N`, student; index parser-only), `modules::fee_due_resource` (resource 20, parent) → `fee_dues`, synced as two independent resources `FeeDuesSastra` (arg 1) / `FeeDuesHostel` (arg 2), each writing only its own `source`. SRC / Chennai Campus (args 4, 7) are other campuses: parser-only, not synced (owner decision). See the 2026-12-02 owner-decisions log |
| 15 | Facade, docs, release | not started | | |

## 9. Session log (append, newest last)

Each session adds an entry: date, phase, decisions made, endpoints/params confirmed, quirks found, shared-request notes,
open questions handed to later phases.

### 2026-11-29: Phases 0 and 1 (branch `scraper/phase-0-1`)

**Decisions (Phase 0)**
- Section 3 defaults confirmed. Dates/times: `chrono`, IST made explicit via `swi_core::ist()` (`+05:30`); date-only values are `NaiveDate`.
- `fetch()` returns `Result<FetchResult<T>, Error>`; outer `Err` only for call-level failures (`Cancelled`, `Configuration`).
- `FetchResult::Failed { error, partial }` (struct variant) so partial data survives a failure.
- Crates: new `swi-core` and `swi-portal` (a crate named `core` would shadow Rust's `core`). Old `scraper/src/portal` is to be deleted once `swi-portal` replaces it; `public/`, `captcha`, `domain` untouched for now.
- Transport: `HttpClient` trait (core) never follows redirects and keeps no cookies; the portal layer follows redirects manually (host re-checked each hop), owns cookies, paces requests (500 ms + up to 300 ms jitter), retries transient failures on GET only.
- Safety: https + `webstream.sastra.edu` pin on every request; only `GET` plus the single login `POST`; denylist for state-changing pages; `Credentials`/`Session`/`Secret` redact in `Debug`; password zeroed on drop; `txtPA=2` (forgot password) never sent.
- Logging: `log` facade only; never log passwords, cookies, captcha text, response bodies.

**Login flow (Phase 1, observed on the live portal)**
1. `GET /sastrapwi/` sets `JSESSIONID` (Path=/sastrapwi; Secure; HttpOnly). Form `#frmLogin`: `txtRegNumber`, `txtPwd`, `txtPA` (0 default, JS sets 1 on submit), `answer` (captcha, 5 chars enforced client-side).
2. `GET stickyImg?ms=N` with the cookie returns a 200x50 PNG. **Quirk:** the first call right after the cookie is issued returned an empty body (and rotated the cookie); the next call returned the image. Code retries up to 4 times.
3. `POST /sastrapwi/` form-encoded with `txtPA=1`. Success expected as a redirect (verified by loading the target and checking it is not the login page).
4. Failure is HTTP 200 with the login page plus `<div class="ui-state-error msg-box">Login failed, ...</div>`. Seen: "Invalid Register Number or Password!". **Pitfall:** the page's own JavaScript always contains "Invalid captcha!" / "Invalid register number!", so only the msg-box text may be inspected.
5. `GET Logout.jsp` for logout (assumed from the sidebar handler list; to confirm in the live run).
- Session = the cookie jar (`JSESSIONID`); expiry is served as the login page with HTTP 200 -> `SessionExpired` via `is_login_page`.
- Retry budget: wrong captcha retried up to 3 times with a fresh captcha; bad register number/password is never retried (lockout rule unknown).

**Live verification with a real account (2026-11-29) and corrections**
- Success: POST returns `302` with `Location: usermanager/home.jsp`; that page is `200` (~34 KB, title "Student Home Page"). Liveness page is `usermanager/home.jsp`.
- **Logout is `usermanager/Logout.jsp`** (`302` to `/sastrapwi`). `Logout.jsp` at the root is a 404. Logout is idempotent: a dead session also gets the `302`.
- **A dead or missing session gets an empty HTTP 404** on protected pages, not a redirect or login form. Expiry detection = empty 404 or login form. **Phase 2 engine must apply this rule to every page.** (Earlier draft only looked for the login form and treated 404 as success; fixed.)
- **Wrong captcha is reported as "Invalid Register Number or Password"** even with the correct password, so the portal gives no way to tell a wrong captcha from a wrong password. `captcha_attempts` therefore defaults to **1**; raising it retries on that ambiguous rejection and may count toward lockout. `InvalidCredentials` documents the ambiguity.
- Concurrent sessions for one account: both stay alive. A serialized/restored `Session` works. A made-up cookie gives `SessionExpired`. A solver returning `Cancelled` aborts the login with `Cancelled`. Honest `swi-portal/0.1` User-Agent is accepted.
- Session lifetime and the lockout threshold were not tested (deliberately: no repeated bad-password attempts on a real account). Treat lockout as unknown; keep the default budget at 1.
- Visiting the portal root (`/sastrapwi/`) with a live cookie showed the login page, and a later protected request failed; avoid touching the root while holding a session.

### 2026-12-01: Phase 2 (engine + helpers) and parent-portal support (branch from `feat/sastrakit-core`)

**Parent portal**
- `swi_core::PortalKind::{Student, Parent}` (default `Student`) gives `base_url()`, `base_path()`, `home_path()`,
  `logout_path()`. `PortalClient::new(config)` is unchanged (student); `PortalClient::new_for(kind, config)` and
  `with_http_for(kind, http, config)` pick the portal. Host pin, read-only guard, pacing and expiry rules are shared.
- Verified today by an unauthenticated GET of both login pages: `/sastraparentweb/` serves the same `#frmLogin`
  (`txtRegNumber`, `txtPwd`, `txtPA`, `answer`), the same `stickyImg` captcha and the same `msg-box` error div;
  cookie `JSESSIONID; Path=/sastraparentweb; Secure; HttpOnly`. Both pages are titled "Parent Web Interface".
- Parent password is the date of birth `DDMMYYYY`: `Credentials::parent(reg_no, NaiveDate)`.
- **TO VERIFY (parent):** post-login landing page (guess `usermanager/home.jsp`; login follows the real redirect, so
  only `check_session` depends on the guess), logout path (guess `usermanager/Logout.jsp`), and whether the page
  paths match the student registry. Run `SWI_PORTAL=parent ... --example capture` to settle all three.

**Engine rules implemented (`swi_portal::engine`)**
- Final status checked first: empty 404 or the login form -> `SessionExpired`; 404 with a body or any other
  unexpected status -> `LayoutChanged`; 401/403, 429, 5xx mapped by the transport.
- Parsers check markers first (`require_markers`, `require_selector`) -> `LayoutChanged`, never an empty list;
  `rows_or_empty` gives `Empty`. Outer `Err` only for `Cancelled` / `Configuration` (denylist, logout guard).
- Body decoding: UTF-8, falling back to ISO-8859-1 (JSP pages without a charset).
- `fetch` works on a clone of the `Session` (contract: `fetch(&client, &session)`); cookies rotated during a page
  fetch are not written back (none observed so far).
- **Caveat:** an empty 404 is also what a non-existent path returns to a dead session, so the capture tool
  re-checks liveness periodically before trusting "expired".

**Safety changes**
- Denylist widened and applied on **every redirect hop**: fragments `password`, `grievance`, `leaveapplication`,
  `studentleave`, `payment`, `paynow`, `onlinepay`, `saverequest`, `save`, `submit`, `delete`, `update`,
  `insert`, `upload` (`swi_portal::http::is_forbidden_path`). Page fetches and `get_raw` also refuse any path
  containing `logout`; only `PortalClient::logout` may request it.

**Helpers (`swi_portal::parse`)**: `normalize_text` / `non_blank` (nbsp, zero-width, whitespace, `-`/`NA`
placeholders), `value_after_label`, `table_cells` / `table_rows` (nested tables excluded, colspan kept),
`find_table_with_headers`, `column_index`, `parse_date` (`DD-MM-YYYY`, `/`, `.`, ISO, month names, 2-digit years),
`parse_time`, `parse_time_range`, `parse_number`, `parse_int`, `parse_percentage`, `parse_money_paise` (integer
paise, no floats), `course_code`, `base_code` (strips a trailing 1-2 letter + 1-3 digit revision suffix after a
digit: `CSE307R01` -> `CSE307`).

**Module template**: `swi_portal::modules` docs. Each module implements `Page` (`ID`, `Output`, pure `parse`) and
exposes `parse(html)` + `fetch(&client, &session)` (`client.fetch::<P>(session)`); one line in `PARSERS` in
`examples/fetch.rs` wires it into the example. No page module is implemented yet (no real HTML available in this
session; selectors must come from captures).

**Registry (`PageId`)**, paths relative to the base, **all unconfirmed except `home`**: home
`usermanager/home.jsp`; resources 3 hostel, 4 course history, 7 attendance, 22 internal marks, 23 exam schedule,
25 absent hours, 28 grades (`resource/StudentDetailsResources.jsp?resourceid=N`); timetable
`academy/frmStudentTimetable.jsp`; fee dues `accounts/FeedueIndex.jsp`, `accounts/Feedue.jsp?arg=1|2`;
`studentHourWiseAttendance.jsp`, `StudentCourseLogDetails.jsp`, `studentInternalMarkDetails.jsp`,
`HostelAttendance.jsp`, `StudentCourseRegistrationIndex.jsp`. `capture_paths()` adds resource ids 1..=30 and the
`usermanager/`-prefixed variant of every path (the sidebar lives in `usermanager/home.jsp`, so relative links may
resolve there).

**Manual verification tools**
- `capture`: env `SWI_PORTAL`, `SWI_REG_NO`, `SWI_PASSWORD` / `SWI_DOB`, `ORT_DYLIB_PATH`; writes raw HTML plus
  `index.tsv` (path, status, state, bytes, file) to `$SASTRAKIT_CAPTURE_DIR` (default
  `~/.sastrakit-captures/<portal>/`, mode 0700). Prints path / status / bytes / state / title + table + form counts;
  never bodies or secrets. OCR via ONNX Runtime (`ORT_DYLIB_PATH`); if it cannot load, the captcha PNG is saved in
  the capture dir and the answer is read from stdin (`SWI_CAPTCHA=manual` forces this).
- `fetch -- --offline <dir> [page|all|list]`: parses captured files through the same validation; primary path for
  page development. `fetch -- [page|all]` logs in only if a requested page has a parser.

**Open / TO VERIFY (next session, needs a live run of `capture`)**
- Which registry paths exist (root vs `usermanager/` prefix) and what resource ids 1..=30 hold.
- Parent landing page, logout path and page paths (see above).
- Whether any page rotates `JSESSIONID` during a fetch (engine currently discards rotations).
- G54 (fetch granularity / duplicate requests) stays open until captures show which pages overlap.

### 2026-12-01: Phases 8-10 attendance + hostel pages (branch `feat/attendance-hostel`)

Developed offline against captures of both portals (outside the repo). Unit tests use synthetic
HTML only.

**Resource dispatcher (`resource/StudentDetailsResources.jsp?resourceid=N`), common traits**
- Sidebar labels (from `getStudentDetails(N)` links in `usermanager/home.jsp`): 1 Profile, 3 Room
  Details, 4 Courses, 7 Attendance, 12 Fee Collections, 15 Mentor Meeting Details, 22 Internal
  Marks, 23 Exam Schedule, 25 Absent Details, 26 Activities, 27 Hall Plan, 28 Credits/Marks, 29
  Nominal Roll, 33 Absent Details (hostel section), 37 Hall Ticket, 61 Arrear Details, ...; parent
  only: 20 Fee Due, 24 Feedback, 32 Absent Abstract. Ids above 30 were not captured.
- Tables are upper-case `<TR>/<TD>` with a `ui-widget-header` title row, then a header row, then
  `tablecontentN` data rows. Every page ends with an **unclosed HTML comment** leaking JSP source
  (`<!-- else if (intResourceId == ...`); parsers work on the DOM, never on raw substrings, so
  text inside it cannot satisfy or break a marker.
- **Shared empty state:** one table whose only row is a single cell `No Record(s) Found`, no
  column headers (`modules::empty_state::is_no_records`). A page module accepts it as `Empty`
  only when its own header row is missing; anything else without markers is `LayoutChanged`.
- An unknown/unassigned id returns `Dear , Please contact admin office!` (no table) ->
  `LayoutChanged` for any parser.
- Student pages carry ~16 KB of script/CSS chrome; parent pages ~3 KB. Content is identical.

**Pages**
- **7 Attendance** (`modules::attendance`): `COURSEWISE ATTENDANCE` (`Code | Description | Total
  Hrs. | Present Hrs. | Absent Hrs. | %`, `%` inside a coloured `<font>`, trailing blank spacer
  row) and `CUMULATIVE ATTENDANCE` (`Month / Year | Present | Absent | OD (Present) | OD (Absent)
  | Medical`, month as `Mon - YYYY`, stored as `YYYY-MM`). Both header rows are markers. **No
  overall summary row** on the page. Raw kept for hours, percentage and month.
- **25 Absent Details** (`modules::absent_hours`): `ABSENT DETAILS` table, `Sl.No | Absent Date |
  Course Code | Description | Absent Hour`; one row per absent hour (`DD-MM-YYYY`, hour 1-8 seen,
  no duplicate date+hour). Granularity: **absences only**, per date and period, with course code;
  present hours are not listed anywhere reachable (`studentHourWiseAttendance.jsp`,
  `HostelAttendance.jsp`, `StudentCourseLogDetails.jsp` are 404). An earlier "0 tables" reading
  was a bad regex; the page has a normal `<table>`.
- **3 Room Details** (`modules::hostel`): `STUDENTS HOME DETAILS`, `Home Name | Room No. | Date of
  Allocate | Mess Name`. A row marks the student `hosteler` (facade); `Empty` clears the
  allocation but does not set `day_scholar` (no page says so; the empty state is the generic one).
- **15 Mentor Meeting Details** (`modules::mentor_meetings`, `PageId::MentorMeetings`): `Meeting
  Type | Meeting Date | Remarks | Organized By | Action` (`Action` is status text). Parser only;
  no storage table, not synced. *Removed by owner decision (2026-12-02).*
- **24** = Feedback (parent sidebar), **26** = Activities: both `No Record(s) Found` on both
  portals, so their columns are unknown; not implemented. **20** = Fee Due on the parent portal
  (`FEE DUE`: `Sem. | Institution | Particulars | Due Amount | Due Date` + `Total :` row); empty
  body on the student portal. Belongs to the fees pages.
- **8** = counseling request form: added to `FORBIDDEN_RESOURCE_IDS` (transport denylist, exact
  id match) and skipped by `capture_paths()`; never fetched or synced.

**Facade (`sastrakit::attendance`)**: `AttendanceSummary` and `AttendanceMonthly` both fetch
resource 7 (two requests per full sync; G54 still open), `AttendanceLogs` (resource 25, status
`A`, deduplicated on date+period), `Hostel` (resource 3, latest allocation by date). Course-wise
attendance is written to the stored `current_semester` (None until the profile is synced) so it
joins the current-semester enrollments. No migration needed: existing tables fit.

**Parent portal**: resources 3, 7, 25 (and 15) parse with the same modules (same counts as the
student captures). `sastrakit::DEFAULT_PARENT_RESOURCES` (the default `KitConfig::parent_resources`)
now lists `AttendanceSummary`, `AttendanceMonthly`, `AttendanceLogs`, `Hostel`; other page groups
add their own block.

**Open**
- Hostel in/out log: likely resource 33 ("Absent Details" under the hostel section) or 32 (parent
  "Absent Abstract"); not captured (capture probes 1..=30). Extend `CAPTURE_RESOURCE_IDS` and
  capture again before writing `hostel_logs`.
- Attendance empty state at the start of a semester is assumed (headers without rows, or the
  shared empty state); not yet observed.
### 2026-12-02: Phases 13 and 14 (fees)

**Pages (student portal unless noted; all plain GETs, server-rendered HTML)**
- `accounts/FeedueIndex.jsp`: no data; one `<div onclick="funLoadFeeDue(N)">` per institution, which
  loads `../accounts/Feedue.jsp?arg=N`. Tabs: `1` SASTRA Due, `2` Hostel Due, `4` SRC Due, `7` Chennai
  Campus Due. `modules::fee_due::FeeDueIndex` parses the tabs (markers `funLoadFeeDue`, `Feedue.jsp`),
  so a new institution is fetched without a code change. `PageId`s added: `fee_due_src` (arg 4),
  `fee_due_chennai` (arg 7) — **not captured yet**, assumed to share the arg 1/2 layout.
- `accounts/Feedue.jsp?arg=N`: `<form id="frmFeeDue">` (marker) with one table, title row `FEE DUE`,
  header row *(checkbox)* / `Sem.` / `Fee Details` / `Due Date` / `Due Amount`. Each data row's
  checkbox value is `amount,dueId,allowed` (page script: `arr[0]` amount, `arr[1]` transaction id,
  `arr[2]==1` selectable) → `FeeDue.due_id`, `FeeDue.payable`. Then a `Total :` row (2 cells), a
  gateway row (a `<TD>` outside any `<TR>`, repaired by the parser) and an "Exam Fee Split-up" notes
  row; rows whose cell count differs from the header are skipped. Hidden inputs sit inside `<TR>`
  outside `<TD>` (foster-parented; harmless).
- **Empty state** (`arg=2` for a day scholar): same form, a lone `No Record(s) Found` row and **no**
  `<table>` start tag (only a stray `</TABLE>`). A naive `<table` search finds nothing; the parser
  treats form + that text as `Empty`; form without table and without that text is `LayoutChanged`.
- `resource/StudentDetailsResources.jsp?resourceid=12` (both portals): table `FEE COLLECTIONS`,
  `Sem.` / `Institution` / `Particulars` / `Amount Collected` / `Collected Date`, one row per fee head
  (a single payment spans several rows), then a `Total :` row (3 cells, skipped). Institutions seen:
  `SASTRA`, `STUDENTS HOME` (hostel). **No receipt number** on the page. The page ends in an
  unterminated `<!-- ... intResourceId == ...` JSP comment (html5ever handles it).
- Parent portal: `accounts/Feedue*.jsp` are an empty 404 (would read as expiry!). Dues come from
  `resource/StudentDetailsResources.jsp?resourceid=20`: table `FEE DUE` with `Sem.` / `Institution` /
  `Particulars` / `Due Amount` / `Due Date`, a `Total :` row and the notes row; no checkbox, so no due
  id (`modules::fee_due_resource`). The student portal answers resource 20 with an empty body (no
  table, no empty-state text) → `LayoutChanged`; the facade never requests it there.
- Dates are `DD-MM-YYYY`, amounts `12,345.67` (Indian grouping) → `parse_money_paise`. Offline
  check: parsed sums equal each page's `Total :` row on both portals.

**Read-only**: the due page's form/script targets `online/CUBRequest.jsp`, `online/ZOHORequest.jsp`,
`online/CUBVerification.jsp`, `online/ZOHOVerification.jsp`, `online/billdeskRequest.jsp`,
`online/billdeskVerifyMode.jsp`, `accounts/PayMode.jsp`, `accounts/FeedueInner.jsp` (cancel, POST)
and `https://webstream.sastra.edu/evarsityFeePayment/`. Denylist fragments added: `online/`,
`cubrequest`, `zohorequest`, `verification`, `billdesk`, `paymode`, `feedueinner`, `feepayment`
(test `denylist_blocks_state_changing_pages`).

**Facade (`sastrakit::fees`)**
- `FeeDues` (superseded by the per-tab resources, see the owner-decisions entry): student = index → every tab → merged (any failed tab fails the resource, so stored dues
  survive); parent (`client.kind()`) = resource 20. Listed in `DEFAULT_PARENT_RESOURCES`.
- `source` = institution (`sastra`, `hostel`, `src`, `chennai_campus`, else `arg_N` / normalised
  institution text; `STUDENTS HOME` → `hostel`). `category` = mess / hostel / exam / tuition / other
  from the title (hostel source as fallback). `status` = `pending` (no processing/waived state seen).
- `demand_key` = `source:normalised title:s<sem>:<ordinal>`. The student page's due id is **not**
  used, because the parent page has none and keys must not change when the parent portal serves a
  sync.
- `PaymentReceipts`: resource 12 on either portal; `receipt_no` = `c-` + 16 hex of a hash of date +
  paise + source + normalised particulars + semester + ordinal.
- Storage migration `0005_fees.sql` (additive): `fee_dues.semester`, `payment_receipts.source`,
  `category`, `semester`.

**Open**
- SRC / Chennai Campus tabs (args 4, 7) not captured; a processing/verification row (the page has
  `funVerification` and pending-online-receipt code) and a waived state were never seen.
- Whether parent resource 20 shows `No Record(s) Found` when nothing is due (assumed, as on other
  resource pages).

### 2026-12-02: Phases 3, 4, 6, 7, 11, 12 (academics)

All pages are plain GETs of server-rendered HTML on both portals with the same layout (the parent
copies lack the student-portal head, so they are smaller). Offline `fetch --offline` gives `Fresh`
for every page below on both capture sets, except the hall plan (`Empty`, correct for now).

**Pages and markers**
- `usermanager/home.jsp` (`PageId::Home`, `modules::profile::Home`): side panel
  `div.paneltitle0N` titled `Your Info` (student) / `Wards Info` (parent), then
  `ul.leftnavlinks01` items: register no, name, programme, institution line, `<roman> Semester`.
  Markers `leftnavlinks01`, `Info`; the panel is found by its title ending in "Info".
- Resource 1 `GENERAL PROFILE` (`PageId::GeneralProfile`): label/value rows plus the photo
  (`#divImage img`, `../resource/Image/<id>.jpg`) and two gauges (`#divAttendance data-percent`,
  `#divAcademic data-text="<cgpa> CGPA"`). The page also shows date of birth (the parent portal
  password), father's name and gender: **never parsed or emitted** (only the name and register-no
  rows are looked up). Not part of the sync (home already gives the stored fields; no photo column).
- Resource 4 `COURSES`: `Code | Description | Sem. | Credit | Syllabus`; syllabus cell links to
  `../attachment/<id>` (text = file name). Lists **every semester so far**, so the facade writes one
  `replace_courses` per semester (derived hash `<hash>#<sem>`; the hash skip only holds within a
  semester, cheap at weekly staleness).
- `academy/frmStudentTimetable.jsp`: form `#frmStudentTimetable`, grid `table#courseDetails`
  (row 1: blank `rowspan=2` cell + periods 1..11; row 2: bell schedule; then `Mon`..`Sat`, cell
  `CODE-SECTION` or blank) and a `Code | Description | Section | Faculty | Venue` table (venue like
  `R101, BLOCK`). **Bell schedule is on the page**, in 12-hour clock without AM/PM
  (`12:00-01:00`, last period `07:30-08:30`): times are moved +12h whenever they go backwards.
  Written to `period_times` (public table) from the timetable sync.
- Resource 22: `CIA Marks` (`Sub Code | Description | CIA Mark`) and `INTERNAL MARK DETAILS`
  (`Sub Code | Description | Component | Mark Obtained | Max. Mark`, marks like `14.00`, absences
  as `Absent`). Both found by headers; neither table and no `No Record(s) Found` → `LayoutChanged`.
  The CIA total is the portal's own weighting (not the component sum); stored as component
  `CIA Mark` with no max.
- Resource 28 `MARKS & GRADES OBTAINED` (inside `div#mark`): `Sem | Mon./Year | Code | Description |
  CIA | Credit | Grade` (session `Nov / 2024` → `NOV 2024`), a `CGPA` row (label cell spans 6
  columns), and an `SGPA` table (`SEM. | SGPA`) that the raw HTML opens **inside** the first table
  without a cell; html5ever closes the outer table, so it is found by headers. CGPA is stored on the
  latest semester's `semester_results` row.
- Resource 23 `EXAMINATION SCHEDULE`: `Exam Date | Exam Time | Subject Code | Description | Status`
  (`05-11-2030`, `09:30 AM - 12:30 PM`, status `Present`), a footnote row spanning all columns, and
  **no closing `</TABLE>`** (why a naive regex found 0 tables). Only end-semester theory papers;
  practicals/projects are "contact your school".
- Resource 29 `NOMINAL ROLL - SUBJECTS APPEARING FOR END SEMESTER EXAMINATIONS`:
  `Sl.No. | Exam Month / Year | Sub.Code | Sub. Description`. Subjects not in resource 23 are stored
  as TBA (`exam_date` NULL), `exam_type` `End semester`.
- Resource 27 Hall Plan: empty state is a single header row `Hall Plan not yet scheduled` → `Empty`.
  The published layout was never captured: the parser takes the first table whose header row has a
  code column and a hall/venue/room/seat column and keeps every column; the facade ignores a hall-plan
  failure (logged) so it can never block the schedule. *Removed by owner decision (2026-12-02).*
- Every resource page ends in a leaked, unterminated JSP comment (`<!-- else if (intResourceId ==
  20) ...`); text checks must not look inside comments (empty state uses
  `empty_state::is_no_records`).

**Other resource ids (1..30, both portals)**: 2, 5, 6, 9, 10, 11, 14, 16, 17, 18, 19, 21 are an
identical shell whose only content is `Dear , Please contact admin office!`; 20 (student) is the
shell with an empty body (20 is the parent's fee-due page); 30 is a bare `No Record(s) Found` row
with no title. None carries academics data. Resource 8 is the counseling request form and **13 its
save handler** (student: empty body; parent: "Counseling Request Not Saved ....!"): both are now in
`FORBIDDEN_RESOURCE_IDS` and no longer captured. The sidebar also links resources 35, 37 (hall ticket), 40 (current-semester courses),
43, 57 (end-sem assessment), 61 (arrears), 64 — not captured yet.

**Facade (`sastrakit::academics`)**: `Profile` (home), `Courses`, `Timetable`, `InternalMarks`,
`Grades`, `SemesterResults` (fetches resource 28 again, G54), `ExamSchedule` (23 + 29 + 27). All in
`DEFAULT_PARENT_RESOURCES`. `Profile` now runs **first** in `SYNC_PRIORITY`: it stores
`current_semester`, and every current-semester write (attendance, timetable, marks, exams) uses that
stored value, so they share enrollments with the current semester's courses.

**Storage**: no migration. Added `Store::replace_profile(student, &StudentRecord, hash)` (a `Row`
impl over the student's own row, `None` keeps the stored value, `sync_state` bookkeeping).

**Open**
- Hall plan and a populated "not yet published" exam schedule have not been seen; nor an internal
  marks page before any mark is entered.
- Photo URL and syllabus links are parsed but not stored (no columns); the syllabus attachment id
  could feed the file downloader (`files.attachment_id`).
- Resources 40, 57, 61 (current-semester courses, end-sem assessment, arrears) need a capture
  (done: see the academics extras entry below).

### 2026-12-02: Academics extras (phases 4 Table B, 5; resources 37, 40, 41/43, 57, 61; course log)

Captured with the sidebar ids beyond 30 (round 2, both portals). All are plain GETs of the resource
dispatcher, same layout on both portals unless noted. Offline `fetch --offline ... all` on both
capture sets: `current_courses` Fresh (7 rows), `end_sem_assessment` Fresh (8 rows), `hall_ticket`
Fresh, `course_log` Fresh (landing info), `arrears` Empty ("No Arrear(s) Found"); mentor: student
portal `mentor_student` Fresh / `mentor_parent` Empty, parent portal `mentor_parent` Fresh /
`mentor_student` LayoutChanged ("contact admin office" shell), as expected.

**Pages and markers**
- Resource 40 `COURSES (CURRENT SEMESTER)` (`PageId::CurrentCourses`,
  `modules::current_courses`): two tables. A: `Code | Description | Sem. | Syllabus` (attachment
  link, **no credit column**). B: caption `GCR Code`, `Code | Description | Faculty | GCR Code`;
  faculty cell `<staff code> - <Surname, Initials>` (split by `tables::split_staff`), GCR cell
  blank on the captures. B is joined to A by code and is optional. Marker `CURRENT SEMESTER`;
  dispatcher `No Record(s) Found` → Empty.
- Resource 57 `End Semester Assessment` (`PageId::EndSemAssessment`): `Sl.No. | Course Code |
  Course Description | Assessment Type | Question Type | Description`. Lab courses have the three
  assessment cells blank; a course can appear twice (`Conventional` + `Non-Conventional`). Natural
  key `(code, assessment type)`.
- Resource 37 `HALL TICKET INSTRUCTIONS` (`PageId::HallTicket`, `modules::hall_ticket`): **no exam
  rows** (no per-subject date, venue or seat). It has a link to the public instructions page, an
  acknowledgement checkbox and a disabled `Print Hall Ticket` button whose script opens
  `academy/PrintReport.jsp` (enabled client-side by the checkbox). Parser only (instructions URL,
  print path, acknowledgement flag); nothing stored, ExamSchedule unchanged (venue/seat still from
  the hall plan, resource 27). `PrintReport.jsp` is not captured.
- Resource 61 `Arrear Details` (`PageId::Arrears`): `Sl.No. | Semester | Code | Description |
  Grade`. Empty state keeps the headers and adds a single-cell row `No Arrear(s) Found` (new
  `empty_state::NO_ARREARS` + `has_message_row`). Only the empty state has been seen; rows are
  parsed by the column headers.
- `MENTOR DETAILS`: resource **41 on the parent portal**, **43 on the student portal**
  (`PageId::MentorParent` / `MentorStudent`, `modules::mentor`; `mentor::fetch` picks by
  `client.kind()`). Label/value rows `Name`, `Designation`, `School`; the student portal prefixes
  the name with the staff code. The other id renders `No Record(s) Found` (41 on student) or the
  "contact admin office" shell (43 on parent). No contact rows are shown; `Email`/`Phone` labels
  would be read if added (faculty work contact only).
- `academy/StudentCourseLogDetails.jsp` `COURSE LOG DETAILS` (`PageId::CourseLog`,
  `modules::course_log`): a form (method post, never submitted) with a course autocomplete
  `#txtCourseCode`. Data needs a selection: the page script loads
  `academy/StudentCourseLogDetailsInner.jsp` by AJAX **GET** (`iden=1` course list,
  `iden=2&courseId=..` log) keyed by an internal student id in the script. Parser returns
  `needs_course_selection` + the inner path only; the inner pages are not captured.
- Index card (resource 42 parent / 59 student): personal data (sex, date of birth, family). **Not
  parsed or stored**, deliberately.

**Facade (`sastrakit::academics_extra`)**: `EndSemAssessment`, `Arrears`, `Mentor` (new
`Resource`s `end_sem_assessment`, `arrears` (emits change events), `mentor`), registered, added to
`SYNC_PRIORITY` after the main pages and to `DEFAULT_PARENT_RESOURCES` (the parent portal serves
57, 61 and 41). `academics::Courses` now fetches resource 4 **and** 40: resource 4 must succeed; a
resource-40 failure other than session expiry is logged and ignored. Current courses missing from
resource 4 are added to their semester. Reads: `Sastrakit::end_sem_assessments`, `arrears`,
`mentor`; `CourseView.gcr_code`.

**Storage (migration `0006_academics_extra.sql`, additive)**: `enrollments.gcr_code`,
`faculty.staff_code` (+ partial index; faculty matched by code first, then by uncoded name),
tables `end_sem_assessments`, `arrears` (unique per student/code/semester), `mentors` (one row per
student). `CourseRow` gains `faculty_code` and `gcr_code`. Wipe order updated.

**Open**
- `academy/PrintReport.jsp` (printable hall ticket) and `StudentCourseLogDetailsInner.jsp` (course
  list / log, AJAX GET) need captures before anything can be stored from them.
- A populated arrears page and a non-blank GCR code have not been seen.

### 2026-12-02: Phase 9 (hour-wise), hostel attendance / absences, fee receipts

Second capture round (student + parent), with the corrected `academy/...` paths and the sidebar
resources beyond 30. All plain GETs; only counts and structure are recorded here.

**Pages**
- `academy/studentHourWiseAttendance.jsp` (both portals; the old un-prefixed path was the 404).
  Title `HOUR WISE ATTENDANCE`; grid table, header `Attendance Date | 1 .. 8`, one row per working
  day (newest first). Date cell `DD-Mon-YYYY` (student appends the weekday, both carry it in a
  `title`). Period cells hold a symbol or nbsp (no class / not marked; skipped). Legend lists only
  `A` / `P`; only those were seen. The summary table (`No. Hours Present`, `No. Hours Absent
  (including Leave)`, `No. Hours Leave`) is empty HTML filled by script from hidden inputs
  `hdnWorkingDays`, `hdnHrsPresent`, `hdnHrsAbsent`, `hdnCL`, `hdnML`, `hdnOD`, `hdnDA`, `hdnLA`,
  `hdnHrsOverAllAbsent`, `hdnPresentPercentage`, which the parser reads. The parent page differs
  only in scripts/disclaimer placement and cell colouring (classes instead of inline colours).
  Offline check: the grid's `P` / `A` counts equal `hdnHrsPresent` / `hdnHrsOverAllAbsent`, and its
  `A` cells are exactly resource 25's absent hours (same date + period set) on both portals.
  `modules::hour_wise` keeps unknown symbols as raw (`HourStatus::Other`).
- `academy/HostelAttendance.jsp` (student only; parent 404): **a date-range form**, no data.
  `Generate` POSTs `iden=1`, `hdnFromDate`, `hdnToDate` (ISO) to `academy/HostelAttendanceInner.jsp`
  and injects the returned `tblInbox` fragment. We never POST, so `modules::hostel_attendance`
  parses the GET view only (default range, data endpoint from the script's `var url`).
- Resources 32 (hostel absent abstract) and 33 (hostel absent details): only the empty state was
  seen (33 on both portals, 32 on the parent; the student capture of 32 failed): one `width=97%`
  table with a lone `colspan=4` cell `No records found.` — a new wording. `empty_state` now accepts
  it, and a title row above the empty cell. The student pages are larger only
  because of the shared dispatcher scripts. Populated columns unknown → `modules::hostel_absence`
  returns a `GenericTable` (header + rows as printed). *Removed by owner decision (2026-12-02);
  covered by the hostel attendance log.*
- Resource 39 (fee receipts, student only; parent: `Dear , Please contact admin office!`): table
  `FEE Receipts`, `Receipt No. | Receipt Date | Particulars | Receipt Amount`, one row per receipt,
  then `Total :`. Each number cell has `onclick="funPrintReeipt('<no>','<kind>')"` (kind 1 → online
  receipt page, 2 → payment acknowledgement; not fetched). `Particulars` concatenates the payment's
  fee heads, sometimes without a space. `modules::fee_receipts`.
- `accounts/Feedue.jsp?arg=4` (SRC) and `arg=7` (Chennai Campus) are now captured: the same page as
  `arg=1/2` in the empty state; the existing `fee_due` parser returns `Empty` unchanged.

**Offline results (round 2)**: student — hour-wise grid, fee receipts and the hostel attendance
form parse `Fresh`; resource 33 and fee tabs 2 / 4 / 7 `Empty`. Parent — hour-wise grid
`Fresh` (identical to the student's), resources 32 / 33 `Empty`, resource 39 `LayoutChanged`
(admin-office shell, as expected).

**Facade**
- `AttendanceLogs` (`sastrakit::attendance`): fetches the grid, then resource 25. Rows = every
  marked hour with its raw status, plus resource 25's course code on the same (date, period), plus
  any resource-25 hour the grid lacks (`A`). Grid failed → resource 25 alone (old behaviour);
  resource 25 failed → grid alone (no course codes); session expiry on either fails the resource.
  Still in `DEFAULT_PARENT_RESOURCES` (the parent serves both pages).
- `PaymentReceipts` (`sastrakit::fees`): student portal = resource 12 + resource 39. Matching
  (every receipt of the capture matched, every head absorbed, totals preserved): per date, a receipt takes the collection
  heads whose particulars occur in its particulars and whose amounts sum to its amount (exact text
  length preferred); a lone unmatched receipt takes the date's remaining heads when amounts agree;
  heads left on a date whose receipt total equals its collection total are dropped as covered.
  Result: one row per receipt with the **real receipt number** (repeats get `#2`), `source` /
  `semester` from its heads when unanimous; unmatched heads keep the synthetic `c-` id. Parent
  portal (no resource 39) or a failed resource 39 → the previous per-head synthetic rows. Trade-off:
  a sync served by the parent portal changes ids (and granularity) of payment rows; the per-head
  breakdown of multi-head receipts is not stored.
- Not synced: hostel attendance (needs a POST; see the next entry), hostel absences (populated
  layout never seen; no fitting table). So **no migration** was added.

**Open**
- A populated capture of resources 32 / 33, and of the hour-wise grid with `OD` / `ML` / `CL`
  hours (symbols assumed to be those codes).
- ~~Whether `HostelAttendanceInner.jsp` answers a GET~~: superseded, the owner approved the
  page's own POST (next entry).
- Student-portal capture of resource 32.

### 2026-12-02: Owner decisions: per-tab fee dues, hostel logs via POST, scope cuts

**Fee dues split per tab.** `Resource::FeeDues` is replaced by `FeeDuesSastra`
(`fee_dues_sastra`, `Feedue.jsp?arg=1`, source `sastra`) and `FeeDuesHostel` (`fee_dues_hostel`,
`arg=2`, source `hostel`). Each fetches only its own page (the index is no longer read; it stays a
parser), has its own `sync_state` row, fails on its own and writes only its own `source` rows:
`Store::replace_fee_dues(student, resource, rows, hash)` deletes/diffs only that source (a row of
another source is refused with `Error::OutOfScope`). Parent portal: each fetches resource 20 and
keeps only its own institution's rows (`SASTRA`; `STUDENTS HOME` / `HOSTEL`). Demand keys are
unchanged (`source:title:s<sem>:<ordinal>`). Both are in `SYNC_PRIORITY` (where `FeeDues` was) and
`DEFAULT_PARENT_RESOURCES`; `Sastrakit::fees()` still returns every stored due. No migration (no
schema change); an old `fee_dues` `sync_state` row is simply ignored, and the first per-tab sync
is a baseline (no change events).
**SRC (`arg=4`) and Chennai Campus (`arg=7`) are out of scope by owner decision** (other
campuses): no resource, not synced; their `PageId`s and the shared `Feedue` parser stay
(parser-only). Resource-20 rows of other institutions are ignored.

**Hostel logs through the date-filter POST (owner-approved exception to GET-only).** The
transport allows exactly one POST besides login (`http::is_allowed_read_post`): student portal,
path exactly `academy/HostelAttendanceInner.jsp`, form exactly `iden=1`, `hdnFromDate`,
`hdnToDate` (each once; strict `YYYY-MM-DD`, from ≤ to). It is read-only: it only filters the
student's own check-in/out log by date range, as the page's `funView()` does. Sent with
`X-Requested-With: XMLHttpRequest` and the form page as referer, redirects not followed (a
redirect = session expired). Any other POST, or this path with other fields/values, is refused
before a request (tests in `transport.rs` and `client.rs`).
- API: `PortalClient::hostel_attendance(&session, from, to) ->
  Result<FetchResult<Vec<HostelLogEntry>>>` (+ `hostel_attendance_raw` for capture);
  `modules::hostel_attendance::parse_logs` parses `#tblInbox` (columns by header text, else the
  last three cells = date, time, status; status kept raw). No table → `Empty` if the fragment
  says "No record" / "No data", else `LayoutChanged`; header-only table → `Empty`.
- Sync: `Resource::HostelLogs` → `hostel_logs` via `Store::replace_hostel_logs_in_range`, which
  replaces only rows dated in the requested range (earlier semesters stay). Default range: the
  current semester in IST (1 Jan–30 Jun / 1 Jul–31 Dec), configurable with
  `KitConfig::hostel_log_range` (`HostelLogRange::CurrentSemester | Fixed { from, to }`). Times
  are stored to the minute (schema `HH:MM`); two entries in the same minute keep the first.
  Student portal only (not in `DEFAULT_PARENT_RESOURCES`).
- `capture` now also saves the POST response for the current semester as
  `academy_HostelAttendanceInner.jsp.html`; `fetch --offline <dir> hostel_logs` (or `all`) parses
  it. **Not yet verified on real data**: the parser follows the page script and a reference
  implementation; run a live capture to confirm the column layout.

**Dropped / out of scope.** Resource 71 "Amount Issued" was removed (module, `PageId`, `fetch`
entry, capture id). Resources 24 (Feedback) and 26 (Activities) stay unimplemented: out of scope
by owner decision. Resource 15 (Mentor Meeting Details), resources 32 / 33 (hostel absent
abstract / details; covered by the hostel attendance log) and resource 27 (Hall Plan) were removed
the same way (modules, `PageId`s, `fetch` entries, capture ids 32 / 33; `generic_table` with them);
`ExamSchedule` is resources 23 + 29 only, venue/seat stay `None`.

## 10. Open questions still to settle (owner phase in brackets)

- Session lifetime and account lockout threshold (untested on purpose) [1]
- Fetch granularity and duplicate-request handling (G54) [2]
- Whether any page needs a selection first, uses JSON, or paginates [each page phase]
- Licence, university-policy disclaimer, release channel [15]
- Captcha runtime (ONNX vs `tract`), accuracy, retry budget, manual-entry fallback [separate captcha track]
