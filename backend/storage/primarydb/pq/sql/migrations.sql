-- Add migrations here. Statements re-run on every startup, so each must be
-- idempotent (sqlitedb.ApplyMigrations tolerates "already applied" errors:
-- duplicate column, no such column, no such table). Comments must not contain
-- semicolons — statements are split on them.
--
-- History note: every migration up to and including v0.0.641 was removed,
-- with the conversions to storage formats 5 and 6. v0.0.641 is a required
-- release: pq.Open refuses a database below storage format 6 and names
-- v0.0.641 as the release to start first.
-- Databases migrated through v0.0.541 keep a dead NULL-only
-- nodes.enrollment_id column: its UNIQUE constraint blocks ALTER TABLE DROP
-- COLUMN, and no query references it.

-- The tables Litestream kept in a database it replicated. v0.0.641 removed
-- Litestream. The release after this one removes these statements.
DROP TABLE IF EXISTS _litestream_seq;
DROP TABLE IF EXISTS _litestream_lock;
