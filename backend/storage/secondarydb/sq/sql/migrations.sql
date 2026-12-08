-- Add migrations here. Statements re-run on every startup, so each must be
-- idempotent (sqlitedb.ApplyMigrations tolerates "already applied" errors:
-- duplicate column, no such column, no such table). Comments must not contain
-- semicolons — statements are split on them.
--
-- History note: every migration up to and including v0.0.644 was removed,
-- with the conversions to formats 3, 4 and 5. v0.0.644 is a required
-- release: sq.Open refuses a database below format 5 and names v0.0.644 as
-- the release to start first.

-- The devices a run holds, added after v0.0.646.
ALTER TABLE scheduled_instance_status ADD COLUMN runner_devices TEXT NOT NULL DEFAULT '';
