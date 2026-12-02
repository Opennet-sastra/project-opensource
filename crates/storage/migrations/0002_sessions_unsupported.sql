-- 0002: widen two CHECK lists (SQLite cannot alter a CHECK, so both tables are rebuilt).
--
-- * credentials.kind  += 'student_session', 'parent_session'
--   Sealed portal sessions, so an app restart reuses the session instead of logging in again.
-- * sync_state.last_status += 'unsupported'
--   A resource the facade cannot sync yet (no page module) is recorded instead of left blank.
--
-- Neither table is referenced by a foreign key, so dropping and renaming is safe with
-- foreign_keys = ON. Rows are copied unchanged.

CREATE TABLE credentials_v2 (
    student_id INTEGER NOT NULL REFERENCES students(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('student_password', 'parent_dob',
                                             'student_session', 'parent_session')),
    ciphertext BLOB NOT NULL,
    nonce      BLOB NOT NULL,
    key_alias  TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (student_id, kind)
) STRICT;
INSERT INTO credentials_v2 (student_id, kind, ciphertext, nonce, key_alias, created_at)
    SELECT student_id, kind, ciphertext, nonce, key_alias, created_at FROM credentials;
DROP TABLE credentials;
ALTER TABLE credentials_v2 RENAME TO credentials;

CREATE TABLE sync_state_v2 (
    id              INTEGER PRIMARY KEY,
    student_id      INTEGER REFERENCES students(id) ON DELETE CASCADE,  -- NULL = public resource
    resource        TEXT NOT NULL,
    last_attempt_at INTEGER,
    last_success_at INTEGER,
    last_status     TEXT CHECK (last_status IN ('ok', 'empty', 'parse_error', 'layout_changed',
                                                'auth_error', 'network_error', 'portal_down',
                                                'unsupported')),
    last_error      TEXT,
    row_count       INTEGER CHECK (row_count >= 0),
    content_hash    TEXT             -- unchanged => skip the write
) STRICT;
INSERT INTO sync_state_v2 (id, student_id, resource, last_attempt_at, last_success_at,
                           last_status, last_error, row_count, content_hash)
    SELECT id, student_id, resource, last_attempt_at, last_success_at,
           last_status, last_error, row_count, content_hash FROM sync_state;
DROP TABLE sync_state;
ALTER TABLE sync_state_v2 RENAME TO sync_state;
CREATE UNIQUE INDEX uq_sync_state_student_resource ON sync_state (student_id, resource) WHERE student_id IS NOT NULL;
CREATE UNIQUE INDEX uq_sync_state_public_resource  ON sync_state (resource) WHERE student_id IS NULL;
