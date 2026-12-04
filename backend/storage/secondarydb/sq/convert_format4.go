package sq

import (
	"database/sql"
	"strconv"

	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// convertToFormat4 gives the status table its version column. Through
// format 3 a status had no number and the table was keyed by the time of the
// status. The last status of each instance is kept as version 0, a status
// with no number, so a node starts with the status it had. Every older row
// is dropped: the primary holds each one the node sent, and one the node had
// not sent is not sent.
func convertToFormat4(db *sql.DB) error {
	tx, err := db.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if _, err := tx.Exec(`ALTER TABLE scheduled_instance_status RENAME TO format3_scheduled_instance_status`); err != nil {
		return err
	}
	sqlitedb.ApplySchema(tx, schemaFiles, "sql/schema.sql")
	if _, err := tx.Exec(`INSERT INTO scheduled_instance_status (
    scheduled_instance_id, version, updated_at, preparer_artifact, preparer_inputs_status, preparer_image_status,
    runner_pid, runner_artifact, runner_status, runner_num_restarts, runner_last_restart_at, runner_extra_blob, runner_exit_code)
SELECT s.scheduled_instance_id, 0, s.updated_at, s.preparer_artifact, s.preparer_inputs_status, s.preparer_image_status,
    s.runner_pid, s.runner_artifact, s.runner_status, s.runner_num_restarts, s.runner_last_restart_at, s.runner_extra_blob, s.runner_exit_code
FROM format3_scheduled_instance_status s
WHERE s.updated_at = (SELECT MAX(l.updated_at) FROM format3_scheduled_instance_status l WHERE l.scheduled_instance_id = s.scheduled_instance_id)`); err != nil {
		return err
	}
	if _, err := tx.Exec(`DROP TABLE format3_scheduled_instance_status`); err != nil {
		return err
	}
	if _, err := tx.Exec(`UPDATE local_kv SET value = ? WHERE key = ?`, []byte(strconv.Itoa(4)), formatVersionKey); err != nil {
		return err
	}
	return tx.Commit()
}
