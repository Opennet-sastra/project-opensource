# Storage schema (owner's design)

The owner's planned SQLite schema. The migration in
`crates/storage/migrations/0001_init.sql` implements this design, plus the
additions listed at the end of this file.

## Conventions (from the owner's draft of `0001_init.sql`)

```text
dates     'YYYY-MM-DD'  (parsers normalise; the portal's DD-MM-YYYY never reaches the DB)
times     'HH:MM' 24h
instants  unix seconds, UTC
money     integer paise
STRICT tables: a parser that yields '' or 'N/A' for an INTEGER column fails loudly.
CHECKs guard structure (ranges, date shape), not portal vocabulary: an unknown
status symbol must not abort a whole sync. The domain maps it to Unknown(..).

Ownership
  sections A-F  written only by sync (scraped facts)
  section G     written only by the app / features (user data); a re-scrape never touches it

Per connection, in code: PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;
```

## Owner's SQL (the draft ends after `faculty`)

```sql
-- A. IDENTITY + SYNC BOOKKEEPING
CREATE TABLE students (
    id               INTEGER PRIMARY KEY,
    reg_number       TEXT NOT NULL UNIQUE,
    name             TEXT NOT NULL,
    program          TEXT,
    school           TEXT,
    department       TEXT,
    current_semester INTEGER CHECK (current_semester BETWEEN 1 AND 12),
    residence        TEXT CHECK (residence IN ('hosteler', 'day_scholar')),
    updated_at       INTEGER NOT NULL DEFAULT (unixepoch())
    -- date_of_birth deliberately absent: it is a login secret on this portal.
) STRICT;

-- Ciphertext only. The key lives in the Android Keystore, never in this file.
CREATE TABLE credentials (
    student_id INTEGER PRIMARY KEY REFERENCES students(id) ON DELETE CASCADE,
    ciphertext BLOB NOT NULL,
    nonce      BLOB NOT NULL,
    key_alias  TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;

CREATE TABLE sync_state (
    id              INTEGER PRIMARY KEY,
    student_id      INTEGER REFERENCES students(id) ON DELETE CASCADE,  -- NULL = public resource
    resource        TEXT NOT NULL,
    last_attempt_at INTEGER,
    last_success_at INTEGER,
    last_status     TEXT,            -- 'ok' | 'empty' | 'parse_error' | 'auth_error' | 'network_error'
    last_error      TEXT,
    row_count       INTEGER,
    content_hash    TEXT             -- unchanged => skip parse + write
) STRICT;
CREATE UNIQUE INDEX uq_sync_state_student_resource ON sync_state (student_id, resource) WHERE student_id IS NOT NULL;
CREATE UNIQUE INDEX uq_sync_state_public_resource  ON sync_state (resource) WHERE student_id IS NULL;

-- B. CATALOG (not student-specific)
CREATE TABLE courses (
    id           INTEGER PRIMARY KEY,
    code         TEXT NOT NULL UNIQUE,   -- exact portal form, e.g. 'CSE307R01'
    base_code    TEXT NOT NULL,          -- suffix stripped, e.g. 'CSE307'
    title        TEXT,
    credits      INTEGER CHECK (credits >= 0),
    syllabus_url TEXT,
    updated_at   INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE INDEX idx_courses_base ON courses (base_code);

CREATE TABLE faculty (
    id                INTEGER PRIMARY KEY,
    name              TEXT NOT NULL,
    designation       TEXT,
    department        TEXT,
    email             TEXT,
    photo_url         TEXT,
    -- (draft cut off here; ER below has profile_url UNIQUE)
```

## ER diagram (all tables)

```text
students(id PK, reg_number UK, name, program, school, current_semester, residence)
credentials(student_id PK FK, ciphertext BLOB, nonce BLOB, key_alias)
sync_state(id PK, student_id FK, resource, last_status, content_hash)
courses(id PK, code UK, base_code, title, credits)
faculty(id PK, name, profile_url UK, department)
programs(id PK, school, program, batch)
curriculum_courses(program_id PK FK, semester_no PK, course_code PK, course_title, pdf_url)
enrollments(id PK, student_id FK, course_id FK, faculty_id FK, semester_no, section)
attendance_summary(enrollment_id PK FK, total_hours, present_hours, absent_hours, portal_percentage)
attendance_logs(id PK, student_id FK, enrollment_id FK nullable, log_date, period_no, status)
attendance_monthly(student_id PK FK, month PK, present_hours, absent_hours)
internal_marks(id PK, enrollment_id FK, component, marks_obtained REAL, max_marks REAL)
grades(enrollment_id PK FK, grade, exam_session, cia_marks REAL)
grade_scale(grade PK, points REAL, counts_in_gpa INTEGER)
semester_results(student_id PK FK, semester_no PK, sgpa REAL, cgpa REAL)
timetable_slots(id PK, enrollment_id FK, day_of_week, period_no, venue)
exam_schedules(id PK, enrollment_id FK, exam_date, start_time, end_time)
hostel_allocations(student_id PK FK, hostel_name, room_no, mess_name)
hostel_logs(id PK, student_id FK, log_date, log_time, direction)
mess_menu(id PK, mess_name, menu_date, meal, items)
fee_dues(id PK, student_id FK, fee_type, amount_paise)
payment_receipts(id PK, student_id FK, receipt_no, amount_paise)
announcements(id PK, kind, title, url)
calendar_events(id PK, event, start_date, end_date)
user_settings(student_id PK FK, key PK, value)
user_attendance_overrides(id PK, student_id FK, log_date, period_no, status)
user_grade_scenarios(id PK, student_id FK, name)
user_scenario_items(id PK, scenario_id FK, enrollment_id FK nullable, label, credits, assumed_grade)

students 1─0..1 credentials · students 1─* sync_state · students 1─* enrollments
courses 1─* enrollments · faculty 0..1─* enrollments · programs 1─* curriculum_courses
enrollments 1─0..1 attendance_summary · students 1─* attendance_logs · enrollments 0..1─* attendance_logs
students 1─* attendance_monthly · enrollments 1─* internal_marks · enrollments 1─0..1 grades
students 1─* semester_results · enrollments 1─* timetable_slots · enrollments 1─* exam_schedules
students 1─0..1 hostel_allocations · students 1─* hostel_logs · students 1─* fee_dues
students 1─* payment_receipts · students 1─* user_settings · students 1─* user_attendance_overrides
students 1─* user_grade_scenarios · user_grade_scenarios 1─* user_scenario_items
enrollments 0..1─* user_scenario_items
```

## Gaps against opennet's requirements (`opennet/docs/sastrakit-requirements.md`)

These are added in the migration. Each row gives the reason.

| Gap | Requirement | Addition |
|---|---|---|
| Absent/blank mark ≠ 0 | 20c | `internal_marks.raw_text TEXT NOT NULL`; `marks_obtained` stays nullable |
| Exam type, venue, seat | 20a | `exam_schedules.exam_type`, `venue`, `seat`, `session_label` |
| Course category | 20b | `courses.category` (core/elective/non_credit, unchecked text) |
| Fee due dates / paid / receipts dates | 17 | `fee_dues.category`, `due_date`, `paid_paise`, `academic_year`; `payment_receipts.paid_on`, `fee_type`, `mode` |
| Bell schedule | 13 | `period_times(period_no PK, start_time, end_time)` |
| What changed (toasts) | 9 | `change_events(id, student_id, resource, kind, item_key, summary, created_at, seen_at)` |
| Parent-portal fallback secret (DOB) | 2, 4 | `credentials.kind` ('student_password' / 'parent_dob'); PK becomes (student_id, kind) |
| Syllabus file store | 23–27 | `files(id, course_code, source_url, local_path, sha256, size, etag, fetched_at)` |
| Monthly attendance by course (if the portal gives it) | 15 | kept per student as drafted; extend if the page is per course |
| Hour-wise grid needs the course code even when no enrollment matches | 14 | `attendance_logs.course_code TEXT` next to the nullable `enrollment_id` |
| Mess menu keyed by date + meal | — | unique (mess_name, menu_date, meal) |
| Public resources stable ids | 9 | `announcements.published_on`, unique `url`; `calendar_events` unique (event, start_date) |

## Final decisions (as implemented in `crates/storage`)

`crates/storage/migrations/0001_init.sql` implements everything above. It
differs from the draft as follows.

**Engine.** `rusqlite` 0.43 with `bundled` (SQLite 3.54), so Android gets
`STRICT` and `unixepoch()`. Every connection sets `foreign_keys=ON`,
`journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout=5s` and
`secure_delete=ON`. Migrations are embedded with `include_str!` and tracked
with `PRAGMA user_version`. Each migration runs in one transaction. A database
written by a newer build is refused (`SchemaTooNew`).

**Schema changes against the draft and the gap table**

| Table | Change | Why |
|---|---|---|
| `credentials` | PK `(student_id, kind)`, with `kind IN ('student_password','parent_dob')` | Parent-portal fallback (gap table). |
| `sync_state.last_status` | CHECK list adds `layout_changed` and `portal_down` | Matches the page-engine error kinds. This is our own vocabulary, not the portal's, so a CHECK is safe. |
| `change_events` | `kind IN ('added','changed','removed')` | Fees need "demand cleared". The app drops wipe-like removals itself. |
| `enrollments` | `semester_no` nullable; unique on `(student_id, course_id, ifnull(semester_no,0))`; new `registered` flag | The course-registration sync must not delete enrollments, because marks, attendance and scenarios hang off them. Courses dropped from registration get `registered = 0`. |
| `attendance_logs` | Unique `(student_id, log_date, period_no)`; `enrollment_id` is `ON DELETE SET NULL` | One cell per date × period. |
| `attendance_monthly` | Adds `od_present_hours`, `od_absent_hours` and `medical_hours`; `month` is `YYYY-MM` | Matches the columns of the portal's monthly table (attendance.md). |
| `internal_marks` | Unique `(enrollment_id, component)`; `raw_text NOT NULL` | Stable id `<CODE>::<raw label>` (internal-marks.md). |
| `grades` | Surrogate `id`; unique `(enrollment_id, exam_session)` instead of PK `enrollment_id` | Re-attempts are separate rows. The enrollment keeps the original semester. |
| `grade_scale` | Adds `is_pass`, `min_aggregate`, `max_aggregate` and `description`. Seeded with S10 A+9 A8 B7 C6 D5 F0 Ab0, where F and Ab count in GPA (opennet cgpa.md and the owner's ruling) | A static scale. `wipe` keeps it. Grades not on the scale (W, RA) get no points. |
| `timetable_slots` | Unique `(enrollment_id, day_of_week, period_no)`; ISO weekday 1–7. Faculty is stored on the enrollment. | |
| `exam_schedules` | Adds `status_note` (the portal's 5th column); unique `(enrollment_id, exam_type)`; `exam_date` NULL means TBA | A rescheduled exam shows up as "changed", not as remove + add. |
| `hostel_logs` | Raw `direction` text; unique `(student_id, log_date, ifnull(log_time,''))` | |
| `mess_menu` | `items` is a JSON array (`CHECK json_valid`) | Keeps the dishes as a list. |
| `fee_dues` | Adds `demand_key` (the stable FeeId; unique per student), `source` and `status` | fees.md identity rules. A title-only edit is not a change. |
| `programs` | Unique `(school, program, ifnull(batch,''))` | Idempotent re-sync. |
| `user_scenario_items` | Adds `course_code` (the durable link) and `included` | A scenario survives a wipe of its enrollment link. Matches the calculator's include switch. |
| `files` | Adds `attachment_id` | syllabus.md attachment ids. |

**Write semantics.** Each `replace_<resource>` runs in one transaction. An
unchanged content hash touches only `sync_state`. Otherwise the store diffs the
stored rows by natural key, replaces the rows in scope and records change
events. Change events are written only for marks, grades, semester results,
exams, fees, receipts, announcements and calendar (attendance would toast on
every sync). They are never written on the first successful sync, which is the
baseline. Catalogue fields (course title, credits, category, faculty,
section) update the shared tables but don't count as row changes.
Semester-scoped resources (courses, attendance summary, internal marks,
timetable, exams) replace only the given semester's rows. `None` means the
student's `current_semester`. Their reads return the latest semester that has
rows. A failed sync (`record_sync_failure`) never deletes data.

**Base code rule.** Uppercase the code and drop whitespace. Drop everything
from the first `-` (the section). Then strip a trailing `R<digits>` when the
`R` follows a digit. So `CSE307R01` → `CSE307` and `MAT101-A` → `MAT101`.

**Migration 0002 (`0002_sessions_unsupported.sql`).** Migrations are
append-only; 0001 is never edited. 0002 rebuilds two tables to widen their
CHECK lists and copies every row:

* `credentials.kind` adds `student_session` and `parent_session`
  (`CredentialKind::StudentSession` / `ParentSession`). The facade stores the
  serialized portal session sealed by the vault, so an app restart does not log
  in again.
* `sync_state.last_status` adds `unsupported` (`SyncFailure::Unsupported`) for
  resources nothing can sync yet. `sync_status` reports those as
  `Freshness::Never` (no data), not `Failed`.

API changes that go with it: `StudentRecord.name` and `Student.name` are
`Option<String>`. An upsert with `name: None` keeps the stored name (a new row
gets `''`, read back as `None`), so logging in before the profile is synced
never clobbers it. `Store::students()` and `Store::current_student()` find the
signed-in student at launch.

**Not covered yet (follow-ups).**

* The mess menu in opennet comes from Supabase as odd/even week templates with
  diet markers. This table stores dated meals only. The app keeps its
  Supabase cache until sastrakit owns that source.
* Academic-calendar day orders (working day, holiday, "Saturday follows X")
  are also from Supabase. `calendar_events` holds only the public-site entries.
* No "clear cache but keep session" call. Settings asks for one; it would be
  `wipe` minus `students`, `credentials` and `user_*`.
* `user_settings` is per student as drafted. Device-level prefs (theme) stay in
  the app, so they survive logout.
* CIA per-course dates and exam venue/seat exist in the schema but depend on
  the scrapers providing them.
