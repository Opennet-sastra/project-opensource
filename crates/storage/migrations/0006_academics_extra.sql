-- 0006: academics extras seen on the real portal pages (additive only).
--
-- * enrollments.gcr_code   Google Classroom code of the course for this student
--                          ("COURSES (CURRENT SEMESTER)", resource 40). Often blank.
-- * faculty.staff_code     portal staff code (`C1234`) shown before faculty names on
--                          resources 40 and 43; lets two staff with one name stay apart.
-- * end_sem_assessments    end-semester assessment pattern per course (resource 57).
-- * arrears                courses not yet cleared (resource 61).
-- * mentors                the student's faculty mentor (resource 41 parent / 43 student);
--                          work details of the faculty member only.
--
-- New columns are nullable, so existing rows stay valid.

ALTER TABLE enrollments ADD COLUMN gcr_code TEXT;
ALTER TABLE faculty ADD COLUMN staff_code TEXT;
CREATE INDEX idx_faculty_staff_code ON faculty (staff_code) WHERE staff_code IS NOT NULL;

-- One row per (course, assessment type); a course may have a conventional and a
-- non-conventional row. course_code is kept even when no enrollment matches.
CREATE TABLE end_sem_assessments (
    id              INTEGER PRIMARY KEY,
    student_id      INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    enrollment_id   INTEGER REFERENCES enrollments(id) ON DELETE SET NULL,
    course_code     TEXT NOT NULL,
    course_title    TEXT,
    serial          INTEGER CHECK (serial >= 0),
    assessment_type TEXT,               -- Conventional / Non-Conventional (portal vocabulary)
    question_type   TEXT,               -- Type 2 / Problem based Assessment ...
    description     TEXT
) STRICT;
CREATE INDEX idx_end_sem_assessments_student ON end_sem_assessments (student_id);

CREATE TABLE arrears (
    id            INTEGER PRIMARY KEY,
    student_id    INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    enrollment_id INTEGER REFERENCES enrollments(id) ON DELETE SET NULL,
    course_code   TEXT NOT NULL,
    course_title  TEXT,
    semester_no   INTEGER CHECK (semester_no BETWEEN 1 AND 12),
    grade         TEXT                  -- raw portal grade
) STRICT;
CREATE UNIQUE INDEX uq_arrears ON arrears (student_id, course_code, ifnull(semester_no, 0));

CREATE TABLE mentors (
    student_id   INTEGER PRIMARY KEY REFERENCES students(id) ON DELETE CASCADE,
    staff_code   TEXT,
    name         TEXT NOT NULL,
    designation  TEXT,
    school       TEXT,
    email        TEXT,                  -- work contact, only if the portal shows one
    phone        TEXT,                  -- work contact, only if the portal shows one
    updated_at   INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
