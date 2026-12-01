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
