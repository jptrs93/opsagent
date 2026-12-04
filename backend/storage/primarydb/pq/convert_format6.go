package pq

import (
	"bytes"
	"context"
	"database/sql"
	"fmt"
	"log/slog"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// The conversion from storage format 5, which v0.0.639 and v0.0.640 write,
// to format 6. The log is the same in both. Format 5 pruned rows from the
// entity tables: a deployment version nothing pinned, a final instance a
// newer one replaced, the instances of a deleted deployment, and the status
// of each such instance. Format 6 prunes none of them, marks the rows of the
// view state, and holds every status an instance or a node had. The
// conversion builds every entity table again from the log. It then compares
// the view state of the new tables with the tables it replaced, and the id
// counters with the ones it found, and leaves the database at format 5 when
// they differ.

const preFormat6Suffix = ".pre-format-6"

const format5Prefix = "format5_"

type format6Result struct {
	blocks, versions, instances, instanceStatuses, nodeStatuses, droppedReports int64
}

// checkFormat6Tables compares each table built from the log with the table
// it replaced, on every column the old table has. The rows that have left
// the view state are left out of the new table: format 5 did not hold them.
// A status has no id of its own, and this format counts none for it.
func checkFormat6Tables(ctx context.Context, tx *sql.Tx) error {
	if err := encodeKeptDeployments(ctx, tx, format5Prefix); err != nil {
		return err
	}
	if err := versionKeptReported(ctx, tx, format5Prefix); err != nil {
		return err
	}
	for _, table := range format5Materialised() {
		was, err := columnsOf(ctx, tx, format5Prefix+table)
		if err != nil {
			return err
		}
		cols := strings.Join(was.names, ", ")
		kept := `SELECT ` + cols + ` FROM ` + format5Prefix + table
		rebuilt := `SELECT ` + cols + ` FROM ` + table
		if view, ok := viewStateOnly[table]; ok {
			rebuilt += ` WHERE ` + view
		}
		var differing int64
		if err := tx.QueryRowContext(ctx, `SELECT (SELECT COUNT(*) FROM (`+kept+` EXCEPT `+rebuilt+`)) + (SELECT COUNT(*) FROM (`+rebuilt+` EXCEPT `+kept+`))`).Scan(&differing); err != nil {
			return fmt.Errorf("table %s: %w", table, err)
		}
		if differing != 0 {
			return fmt.Errorf("table %s: %d rows differ between the table and the view state of the table built from the log", table, differing)
		}
	}
	var differing int64
	kept := fmt.Sprintf(`SELECT entity_type, next FROM `+format5Prefix+`entity_ids WHERE entity_type NOT IN (%d, %d)`,
		int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS), int64(apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS))
	if err := tx.QueryRowContext(ctx, `SELECT (SELECT COUNT(*) FROM (`+kept+` EXCEPT SELECT entity_type, next FROM entity_ids))
 + (SELECT COUNT(*) FROM (SELECT entity_type, next FROM entity_ids EXCEPT `+kept+`))`).Scan(&differing); err != nil {
		return fmt.Errorf("table entity_ids: %w", err)
	}
	if differing != 0 {
		return fmt.Errorf("table entity_ids: %d id counters differ between the table and the table built from the log", differing)
	}
	return nil
}

// encodeKeptDeployments encodes each deployment of the table an earlier
// format kept with the encoder of this release. A release that removes a
// field of a message keeps the bytes of the field in a value it decodes and
// writes them after the fields it knows, so the table built from the log
// holds another order of bytes than the table the earlier release wrote.
func encodeKeptDeployments(ctx context.Context, tx *sql.Tx, prefix string) error {
	rows, err := tx.QueryContext(ctx, `SELECT deployment_id, version, value FROM `+prefix+`deployment_versions WHERE value IS NOT NULL`)
	if err != nil {
		return err
	}
	type again struct {
		id, version uint64
		value       []byte
	}
	var changed []again
	for rows.Next() {
		var row again
		if err := rows.Scan(&row.id, &row.version, &row.value); err != nil {
			rows.Close()
			return err
		}
		d, err := apigen.DecodeDeployment(row.value)
		if err != nil {
			rows.Close()
			return fmt.Errorf("deployment %d version %d: %w", row.id, row.version, err)
		}
		if encoded := d.Encode(); !bytes.Equal(encoded, row.value) {
			changed = append(changed, again{row.id, row.version, encoded})
		}
	}
	if err := rows.Close(); err != nil {
		return err
	}
	for _, row := range changed {
		if _, err := tx.ExecContext(ctx, `UPDATE `+prefix+`deployment_versions SET value = ? WHERE deployment_id = ? AND version = ?`, row.value, row.id, row.version); err != nil {
			return err
		}
	}
	return nil
}

// logFormat6 gives the log of a format 5 database the form of this format,
// and builds every entity table from it. An event states its operation
// group, which is none for every event written before groups. The reported
// stream is restated (restate_reported.go). The hash of a stream holds the
// place of a signature in each event and no longer in each mutation. So
// every seal is checked under the rule of format 5, before the log is
// changed, and written again under the rule of this format. It returns the
// number of reports of a status it removed.
func logFormat6(ctx context.Context, tx *sql.Tx, q *Queries) (int64, error) {
	for _, s := range Streams {
		if _, err := tx.ExecContext(ctx, `ALTER TABLE `+s.events()+` ADD COLUMN operation_group INTEGER NOT NULL DEFAULT 0`); err != nil {
			return 0, err
		}
	}
	if err := q.verifyLog(ctx, eventHashFormat5); err != nil {
		return 0, err
	}
	return restateReported(ctx, q)
}

func convertFormat5(ctx context.Context, tx *sql.Tx) (format6Result, error) {
	var out format6Result
	if _, err := tx.ExecContext(ctx, `CREATE TABLE `+format5Prefix+`entity_ids AS SELECT entity_type, next FROM entity_ids`); err != nil {
		return out, err
	}
	if err := moveTablesAside(ctx, tx, format5Materialised(), format5Prefix); err != nil {
		return out, err
	}
	q := &Queries{db: &conn{raw: tx, inTx: true}}
	dropped, err := logFormat6(ctx, tx, q)
	if err != nil {
		return out, err
	}
	out.droppedReports = dropped
	if err := checkFormat6Tables(ctx, tx); err != nil {
		return out, err
	}
	for _, table := range append(format5Materialised(), "entity_ids") {
		if _, err := tx.ExecContext(ctx, `DROP TABLE `+format5Prefix+table); err != nil {
			return out, err
		}
	}
	err = tx.QueryRowContext(ctx, `SELECT (SELECT COUNT(*) FROM blocks), (SELECT COUNT(*) FROM deployment_versions), (SELECT COUNT(*) FROM scheduled_instances),
 (SELECT COUNT(*) FROM scheduled_instance_status_history), (SELECT COUNT(*) FROM node_status_history)`).Scan(&out.blocks, &out.versions, &out.instances, &out.instanceStatuses, &out.nodeStatuses)
	return out, err
}

func runFormat6Conversion(ctx context.Context, db *sql.DB) (out format6Result, err error) {
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		return out, err
	}
	defer tx.Rollback()
	if out, err = convertFormat5(ctx, tx); err != nil {
		return out, err
	}
	if _, err := tx.ExecContext(ctx, `UPDATE format_version SET version = ? WHERE id = 1`, DataModelFormatVersion); err != nil {
		return out, err
	}
	return out, tx.Commit()
}

func convertFromFormat5(ctx context.Context, db *sql.DB, dbPath string) {
	start := time.Now()
	left := "conversion from format 5: the database is left at format 5"
	err := backupBeforeConversion(db, dbPath+preFormat6Suffix)
	if err != nil {
		err = fmt.Errorf("backup to %s: %w", dbPath+preFormat6Suffix, err)
	}
	var result format6Result
	if err == nil {
		left += ", with a copy at " + dbPath + preFormat6Suffix
		result, err = runFormat6Conversion(ctx, db)
	}
	if err != nil {
		db.Close()
		panic(fmt.Errorf("%s: %w", left, err))
	}
	slog.InfoContext(ctx, fmt.Sprintf("database converted from format 5 to format %d in %s: blocks=%d, deployment versions=%d, instances=%d, instance statuses=%d, node statuses=%d, status reports removed from the log=%d",
		DataModelFormatVersion, time.Since(start).Round(time.Millisecond), result.blocks, result.versions, result.instances, result.instanceStatuses, result.nodeStatuses, result.droppedReports))
}
