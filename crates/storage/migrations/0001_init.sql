-- sastrakit storage, schema v1.
--
-- Conventions
--   dates     'YYYY-MM-DD'   (parsers normalise; the portal's DD-MM-YYYY never reaches the DB)
--   months    'YYYY-MM'
--   times     'HH:MM' 24h
--   instants  unix seconds, UTC
--   money     integer paise
--   STRICT tables: a parser that yields '' or 'N/A' for an INTEGER column fails loudly.
--   CHECKs guard structure (ranges, date shape), not portal vocabulary: an unknown
--   status symbol must not abort a whole sync.
--
-- Ownership
--   sections A-F  written only by sync (scraped facts)
--   section G     written only by the app (user data); a re-scrape never touches it
--
-- Per connection, in code: foreign_keys = ON, journal_mode = WAL, busy_timeout, secure_delete.

------------------------------------------------------------------------------
-- A. IDENTITY + SYNC BOOKKEEPING
------------------------------------------------------------------------------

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

-- Ciphertext only. The key lives in the platform keystore (Vault), never in this file.
-- kind: 'student_password' (SWI) or 'parent_dob' (parent-portal fallback, DDMMYYYY).
CREATE TABLE credentials (
    student_id INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('student_password', 'parent_dob')),
    ciphertext BLOB NOT NULL,
    nonce      BLOB NOT NULL,
    key_alias  TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (student_id, kind)
) STRICT;

CREATE TABLE sync_state (
    id              INTEGER PRIMARY KEY,
    student_id      INTEGER REFERENCES students(id) ON DELETE CASCADE,  -- NULL = public resource
    resource        TEXT NOT NULL,
    last_attempt_at INTEGER,
    last_success_at INTEGER,
    last_status     TEXT CHECK (last_status IN ('ok', 'empty', 'parse_error', 'layout_changed',
                                                'auth_error', 'network_error', 'portal_down')),
    last_error      TEXT,
    row_count       INTEGER CHECK (row_count >= 0),
    content_hash    TEXT             -- unchanged => skip the write
) STRICT;
CREATE UNIQUE INDEX uq_sync_state_student_resource ON sync_state (student_id, resource) WHERE student_id IS NOT NULL;
CREATE UNIQUE INDEX uq_sync_state_public_resource  ON sync_state (resource) WHERE student_id IS NULL;

-- What changed in a sync, for toasts and "New" badges. Never written on a
-- resource's first successful sync (that sync is the baseline).
CREATE TABLE change_events (
    id         INTEGER PRIMARY KEY,
    student_id INTEGER REFERENCES students(id) ON DELETE CASCADE,       -- NULL = public resource
    resource   TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('added', 'changed', 'removed')),
    item_key   TEXT NOT NULL,       -- stable id, e.g. internal marks '<CODE>::<raw label>'
    summary    TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    seen_at    INTEGER
) STRICT;
CREATE INDEX idx_change_events_unseen ON change_events (student_id, resource) WHERE seen_at IS NULL;

------------------------------------------------------------------------------
-- B. CATALOG (not student-specific)
------------------------------------------------------------------------------

CREATE TABLE courses (
    id           INTEGER PRIMARY KEY,
    code         TEXT NOT NULL UNIQUE,   -- exact portal form, e.g. 'CSE307R01'
    base_code    TEXT NOT NULL,          -- suffix stripped, e.g. 'CSE307'
    title        TEXT,
    credits      INTEGER CHECK (credits >= 0),
    category     TEXT,                   -- core / elective / non_credit ... (portal vocabulary, unchecked)
    syllabus_url TEXT,
    updated_at   INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE INDEX idx_courses_base ON courses (base_code);

CREATE TABLE faculty (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    designation TEXT,
    department  TEXT,
    email       TEXT,
    photo_url   TEXT,
    profile_url TEXT UNIQUE,
    updated_at  INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE INDEX idx_faculty_name ON faculty (name);

-- Bell schedule, if the portal publishes one. Empty => the app uses its constant.
CREATE TABLE period_times (
    period_no  INTEGER PRIMARY KEY CHECK (period_no BETWEEN 1 AND 12),
    start_time TEXT NOT NULL CHECK (start_time GLOB '[0-2][0-9]:[0-5][0-9]'),
    end_time   TEXT NOT NULL CHECK (end_time   GLOB '[0-2][0-9]:[0-5][0-9]')
) STRICT;

-- Downloaded documents (syllabus PDFs). local_path is inside the app data dir.
CREATE TABLE files (
    id            INTEGER PRIMARY KEY,
    course_code   TEXT,
    attachment_id TEXT,
    source_url    TEXT NOT NULL UNIQUE,
    local_path    TEXT NOT NULL,
    sha256        TEXT NOT NULL CHECK (length(sha256) = 64),
    size          INTEGER NOT NULL CHECK (size >= 0),
    etag          TEXT,
    fetched_at    INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE INDEX idx_files_course ON files (course_code);

------------------------------------------------------------------------------
-- C. ACADEMICS
------------------------------------------------------------------------------

-- One row per (student, course, semester). Created on demand by every
-- course-keyed write; `registered` = present in the last course-registration sync.
CREATE TABLE enrollments (
    id          INTEGER PRIMARY KEY,
    student_id  INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    course_id   INTEGER NOT NULL REFERENCES courses(id) ON DELETE CASCADE,
    faculty_id  INTEGER REFERENCES faculty(id) ON DELETE SET NULL,
    semester_no INTEGER CHECK (semester_no BETWEEN 1 AND 12),
    section     TEXT,
    registered  INTEGER NOT NULL DEFAULT 0 CHECK (registered IN (0, 1)),
    updated_at  INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE UNIQUE INDEX uq_enrollments ON enrollments (student_id, course_id, ifnull(semester_no, 0));
CREATE INDEX idx_enrollments_course ON enrollments (course_id);

CREATE TABLE attendance_summary (
    enrollment_id     INTEGER PRIMARY KEY REFERENCES enrollments(id) ON DELETE CASCADE,
    total_hours       INTEGER NOT NULL CHECK (total_hours >= 0),
    present_hours     INTEGER NOT NULL CHECK (present_hours >= 0),
    absent_hours      INTEGER NOT NULL CHECK (absent_hours >= 0),
    portal_percentage REAL CHECK (portal_percentage BETWEEN 0 AND 100)
) STRICT;

-- Hour-wise grid (or absent-hours list). course_code is kept even when no
-- enrollment matches; status is the raw portal symbol (P / A / OD / ...).
CREATE TABLE attendance_logs (
    id            INTEGER PRIMARY KEY,
    student_id    INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    enrollment_id INTEGER REFERENCES enrollments(id) ON DELETE SET NULL,
    course_code   TEXT,
    log_date      TEXT NOT NULL CHECK (log_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    period_no     INTEGER NOT NULL CHECK (period_no BETWEEN 1 AND 12),
    status        TEXT NOT NULL,
    UNIQUE (student_id, log_date, period_no)
) STRICT;

CREATE TABLE attendance_monthly (
    student_id       INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    month            TEXT NOT NULL CHECK (month GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]'),
    present_hours    INTEGER NOT NULL CHECK (present_hours >= 0),
    absent_hours     INTEGER NOT NULL CHECK (absent_hours >= 0),
    od_present_hours INTEGER CHECK (od_present_hours >= 0),
    od_absent_hours  INTEGER CHECK (od_absent_hours >= 0),
    medical_hours    INTEGER CHECK (medical_hours >= 0),
    PRIMARY KEY (student_id, month)
) STRICT;

-- One row per (course, component). raw_text is the portal cell as shown
-- ('AB', '', '-', '17.5'); marks_obtained is NULL unless it is a number.
CREATE TABLE internal_marks (
    id             INTEGER PRIMARY KEY,
    enrollment_id  INTEGER NOT NULL REFERENCES enrollments(id) ON DELETE CASCADE,
    component      TEXT NOT NULL,          -- raw portal label
    raw_text       TEXT NOT NULL,
    marks_obtained REAL CHECK (marks_obtained >= 0),
    max_marks      REAL CHECK (max_marks > 0),
    UNIQUE (enrollment_id, component)
) STRICT;

-- One row per attempt. exam_session is the portal's month/year ('NOV 2024'),
-- '' when absent. The enrollment carries the original semester.
CREATE TABLE grades (
    id            INTEGER PRIMARY KEY,
    enrollment_id INTEGER NOT NULL REFERENCES enrollments(id) ON DELETE CASCADE,
    exam_session  TEXT NOT NULL,
    grade         TEXT NOT NULL,           -- raw portal grade
    cia_marks     REAL CHECK (cia_marks >= 0),
    UNIQUE (enrollment_id, exam_session)
) STRICT;

-- Static reference data, seeded below; not touched by sync or wipe.
CREATE TABLE grade_scale (
    grade         TEXT PRIMARY KEY,
    points        REAL NOT NULL CHECK (points BETWEEN 0 AND 10),
    counts_in_gpa INTEGER NOT NULL CHECK (counts_in_gpa IN (0, 1)),
    is_pass       INTEGER NOT NULL CHECK (is_pass IN (0, 1)),
    min_aggregate INTEGER CHECK (min_aggregate BETWEEN 0 AND 100),  -- NULL for Ab
    max_aggregate INTEGER CHECK (max_aggregate BETWEEN 0 AND 100),
    description   TEXT NOT NULL
) STRICT;

-- SASTRA official scale (aggregate = internal /50 + end-sem /100 halved).
-- Per the owner's ruling F and Ab carry 0 points and still count (arrear) in GPA.
-- No E grade. Unknown grades ('W', 'RA', ...) are not in this table: not GPA-bearing.
INSERT INTO grade_scale (grade, points, counts_in_gpa, is_pass, min_aggregate, max_aggregate, description) VALUES
    ('S',  10, 1, 1, 91,  100, 'Outstanding'),
    ('A+',  9, 1, 1, 86,  90,  'Excellent'),
    ('A',   8, 1, 1, 75,  85,  'Very good'),
    ('B',   7, 1, 1, 66,  74,  'Good'),
    ('C',   6, 1, 1, 55,  65,  'Satisfactory'),
    ('D',   5, 1, 1, 50,  54,  'Pass'),
    ('F',   0, 1, 0, 0,   49,  'Fail (arrear)'),
    ('Ab',  0, 1, 0, NULL, NULL, 'Absent (arrear)');

CREATE TABLE semester_results (
    student_id  INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    semester_no INTEGER NOT NULL CHECK (semester_no BETWEEN 1 AND 12),
    sgpa        REAL CHECK (sgpa BETWEEN 0 AND 10),
    cgpa        REAL CHECK (cgpa BETWEEN 0 AND 10),
    PRIMARY KEY (student_id, semester_no)
) STRICT;

-- day_of_week: 1 = Monday .. 7 = Sunday (ISO). Faculty lives on the enrollment.
CREATE TABLE timetable_slots (
    id            INTEGER PRIMARY KEY,
    enrollment_id INTEGER NOT NULL REFERENCES enrollments(id) ON DELETE CASCADE,
    day_of_week   INTEGER NOT NULL CHECK (day_of_week BETWEEN 1 AND 7),
    period_no     INTEGER NOT NULL CHECK (period_no BETWEEN 1 AND 12),
    venue         TEXT,
    UNIQUE (enrollment_id, day_of_week, period_no)
) STRICT;
CREATE INDEX idx_timetable_day ON timetable_slots (day_of_week, period_no);

-- exam_type: portal/derived label ('CIA I', 'End semester', 'Lab', '' if unknown).
-- exam_date NULL = TBA. status_note is the portal's unexplained 5th column.
CREATE TABLE exam_schedules (
    id            INTEGER PRIMARY KEY,
    enrollment_id INTEGER NOT NULL REFERENCES enrollments(id) ON DELETE CASCADE,
    exam_type     TEXT NOT NULL,
    exam_date     TEXT CHECK (exam_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    start_time    TEXT CHECK (start_time GLOB '[0-2][0-9]:[0-5][0-9]'),
    end_time      TEXT CHECK (end_time   GLOB '[0-2][0-9]:[0-5][0-9]'),
    session_label TEXT,                  -- FN / AN
    venue         TEXT,
    seat          TEXT,
    status_note   TEXT,
    UNIQUE (enrollment_id, exam_type)
) STRICT;
CREATE INDEX idx_exam_date ON exam_schedules (exam_date);

------------------------------------------------------------------------------
-- D. HOSTEL + MESS
------------------------------------------------------------------------------

CREATE TABLE hostel_allocations (
    student_id   INTEGER PRIMARY KEY REFERENCES students(id) ON DELETE CASCADE,
    hostel_name  TEXT,
    room_no      TEXT,
    mess_name    TEXT,
    allocated_on TEXT CHECK (allocated_on GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]')
) STRICT;

-- direction: raw portal status (In / Out / Present / Absent / Permission ...).
CREATE TABLE hostel_logs (
    id         INTEGER PRIMARY KEY,
    student_id INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    log_date   TEXT NOT NULL CHECK (log_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    log_time   TEXT CHECK (log_time GLOB '[0-2][0-9]:[0-5][0-9]'),
    direction  TEXT NOT NULL
) STRICT;
CREATE UNIQUE INDEX uq_hostel_logs ON hostel_logs (student_id, log_date, ifnull(log_time, ''));

-- items: JSON array of dish names, kept as a list.
CREATE TABLE mess_menu (
    id        INTEGER PRIMARY KEY,
    mess_name TEXT NOT NULL,
    menu_date TEXT NOT NULL CHECK (menu_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    meal      TEXT NOT NULL,
    items     TEXT NOT NULL CHECK (json_valid(items) AND json_type(items) = 'array'),
    UNIQUE (mess_name, menu_date, meal)
) STRICT;

------------------------------------------------------------------------------
-- E. FEES
------------------------------------------------------------------------------

-- demand_key: the stable FeeId (portal demand id, or source + normalised title
-- + academic term + ordinal). Never contains the amount or due date.
CREATE TABLE fee_dues (
    id            INTEGER PRIMARY KEY,
    student_id    INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    demand_key    TEXT NOT NULL,
    source        TEXT,                  -- which portal page
    category      TEXT,                  -- tuition / hostel / mess / ...
    fee_type      TEXT NOT NULL,         -- title as shown
    academic_year TEXT,
    amount_paise  INTEGER NOT NULL CHECK (amount_paise >= 0),
    paid_paise    INTEGER CHECK (paid_paise >= 0),
    due_date      TEXT CHECK (due_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    status        TEXT,                  -- pending / processing / waived (portal vocabulary)
    UNIQUE (student_id, demand_key)
) STRICT;

CREATE TABLE payment_receipts (
    id           INTEGER PRIMARY KEY,
    student_id   INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    receipt_no   TEXT NOT NULL,
    paid_on      TEXT CHECK (paid_on GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    fee_type     TEXT,
    mode         TEXT,
    amount_paise INTEGER NOT NULL CHECK (amount_paise >= 0),
    UNIQUE (student_id, receipt_no)
) STRICT;

------------------------------------------------------------------------------
-- F. PUBLIC (sastra.edu, no login)
------------------------------------------------------------------------------

CREATE TABLE announcements (
    id           INTEGER PRIMARY KEY,
    kind         TEXT NOT NULL,          -- alert / news / circular ...
    title        TEXT NOT NULL,
    url          TEXT NOT NULL UNIQUE,
    published_on TEXT CHECK (published_on GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]')
) STRICT;

CREATE TABLE calendar_events (
    id         INTEGER PRIMARY KEY,
    event      TEXT NOT NULL,
    start_date TEXT CHECK (start_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    end_date   TEXT CHECK (end_date   GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    pdf_url    TEXT
) STRICT;
CREATE UNIQUE INDEX uq_calendar_events ON calendar_events (event, ifnull(start_date, ''));

CREATE TABLE programs (
    id      INTEGER PRIMARY KEY,
    school  TEXT NOT NULL,
    program TEXT NOT NULL,
    batch   TEXT
) STRICT;
CREATE UNIQUE INDEX uq_programs ON programs (school, program, ifnull(batch, ''));

CREATE TABLE curriculum_courses (
    program_id   INTEGER NOT NULL REFERENCES programs(id) ON DELETE CASCADE,
    semester_no  INTEGER NOT NULL CHECK (semester_no BETWEEN 1 AND 12),
    course_code  TEXT NOT NULL,
    course_title TEXT,
    credits      INTEGER CHECK (credits >= 0),
    pdf_url      TEXT,
    PRIMARY KEY (program_id, semester_no, course_code)
) STRICT;

------------------------------------------------------------------------------
-- G. USER DATA (written only by the app; a re-scrape never touches it)
------------------------------------------------------------------------------

CREATE TABLE user_settings (
    student_id INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    key        TEXT NOT NULL,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (student_id, key)
) STRICT;

-- status: the user's claim for that hour ('od', 'absent', ...). Keyed by
-- date + period so it survives a re-scrape of attendance_logs.
CREATE TABLE user_attendance_overrides (
    id          INTEGER PRIMARY KEY,
    student_id  INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    log_date    TEXT NOT NULL CHECK (log_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    period_no   INTEGER NOT NULL CHECK (period_no BETWEEN 1 AND 12),
    course_code TEXT,
    status      TEXT NOT NULL,
    note        TEXT,
    created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
    UNIQUE (student_id, log_date, period_no)
) STRICT;

CREATE TABLE user_grade_scenarios (
    id         INTEGER PRIMARY KEY,
    student_id INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE INDEX idx_user_grade_scenarios_student ON user_grade_scenarios (student_id);

-- course_code is the durable link; enrollment_id is a best-effort join.
CREATE TABLE user_scenario_items (
    id            INTEGER PRIMARY KEY,
    scenario_id   INTEGER NOT NULL REFERENCES user_grade_scenarios(id) ON DELETE CASCADE,
    enrollment_id INTEGER REFERENCES enrollments(id) ON DELETE SET NULL,
    course_code   TEXT,
    label         TEXT NOT NULL,
    credits       INTEGER NOT NULL CHECK (credits >= 0),
    assumed_grade TEXT NOT NULL,
    included      INTEGER NOT NULL DEFAULT 1 CHECK (included IN (0, 1))
) STRICT;
CREATE INDEX idx_user_scenario_items_scenario ON user_scenario_items (scenario_id);
