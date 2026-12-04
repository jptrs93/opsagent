package pq

import (
	"bytes"
	"context"
	"encoding/binary"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// stateForTest writes, after seedBlocksForTest, a deployment whose first
// version and first instance leave the view state, a deployment that is
// deleted with its instance, a report on an instance that is not in the
// tables, which gives it no status, and the statuses of a node.
func stateForTest(t *testing.T, q *Queries) {
	t.Helper()
	seedBlocksForTest(t, q)
	user, primary, worker := apigen.UserAuthor(7).InUserSession(3), apigen.NodeAuthor(1), apigen.NodeAuthor(9)
	final, serving := apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
	instance := func(id, deployment uint64, version uint32, state apigen.InstanceTarget) *apigen.Instance {
		return &apigen.Instance{ID: id, Deployment: apigen.DeploymentRef{DeploymentID: deployment, Version: version}, NodeID: 9, State: state}
	}
	status := func(id uint64, at int64, restarts uint32) *apigen.InstanceStatus {
		return &apigen.InstanceStatus{InstanceID: id, UpdatedAt: apigen.Some(time.UnixMilli(at)), Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING, NumberOfRestarts: restarts})}
	}
	nodeStatus := func(at int64, connected bool) *apigen.NodeStatus {
		return &apigen.NodeStatus{NodeID: 9, UpdatedAt: apigen.Some(time.UnixMilli(at)), IsConnected: connected}
	}
	writeBlockForTest(t, q, by(primary, 6500, NodeMutation(Create, nodeForTest(9, "worker"))), by(worker, 6501, NodeStatusMutation(1, nodeStatus(1_800_000_000_000, true))))
	writeBlockForTest(t, q, by(user, 7000, DeploymentMutation(Update, deploymentForTest(42, "renamed"))))
	writeBlockForTest(t, q, by(primary, 7100, InstanceMutation(Update, instance(5, 42, 1, final)), InstanceMutation(Create, instance(6, 42, 2, serving))))
	writeBlockForTest(t, q, by(worker, 7200, InstanceStatusMutation(1, status(6, 1_800_000_000_500, 0))))
	writeBlockForTest(t, q, by(worker, 7300, InstanceStatusMutation(2, status(6, 1_800_000_000_900, 1)), NodeStatusMutation(2, nodeStatus(1_800_000_000_900, false))))
	writeBlockForTest(t, q, by(worker, 7400, InstanceStatusMutation(1, status(8, 1_800_000_000_950, 0))))
	writeBlockForTest(t, q, by(user, 8000, DeploymentMutation(Create, deploymentForTest(43, "gone"))), by(primary, 8000, InstanceMutation(Create, instance(7, 43, 1, serving))))
	writeBlockForTest(t, q, by(worker, 8100, InstanceStatusMutation(1, status(7, 1_800_000_001_000, 0))))
	writeBlockForTest(t, q, by(user, 8200, DeleteMutation(deploymentType, 43)))
	writeBlockForTest(t, q, by(primary, 8300, InstanceMutation(Update, instance(7, 43, 1, final))))
}

// convertedTablesForTest is what a conversion builds: the entity tables and
// the mutations of the log.
var convertedTablesForTest = append([]string{"core_write_event_mutations", "reported_write_event_mutations"}, entityTablesForTest...)

// staleReportsForTest adds to the reported event of block and stream number
// writeSeq the reports format 5 logged and gave no row: one with an older
// clock than the latest status of instance 6, before the mutations of the
// event, and one for node 9 after them.
func staleReportsForTest(t *testing.T, q *Queries, writeSeq uint64) {
	t.Helper()
	ctx := context.Background()
	final := 0
	if err := q.sqlDB().QueryRow(`SELECT COUNT(*) FROM reported_write_event_mutations WHERE write_seq = ?`, writeSeq).Scan(&final); err != nil || final == 0 {
		t.Fatalf("event %d of the reported stream holds %d mutations, %v", writeSeq, final, err)
	}
	for idx := final - 1; idx >= 0; idx-- {
		if err := q.exec(ctx, `UPDATE reported_write_event_mutations SET idx = idx + 1 WHERE write_seq = ? AND idx = ?`, writeSeq, idx); err != nil {
			t.Fatal(err)
		}
	}
	instance := InstanceStatusMutation(2, &apigen.InstanceStatus{InstanceID: 6, UpdatedAt: apigen.Some(time.UnixMilli(1_800_000_000_100))}).Wire()
	node := NodeStatusMutation(2, &apigen.NodeStatus{NodeID: 9, UpdatedAt: apigen.Some(time.UnixMilli(1_800_000_000_100)), IsConnected: true}).Wire()
	for _, at := range []struct {
		idx int
		m   apigen.Mutation
	}{{0, instance}, {final + 1, node}} {
		if err := q.insertMutation(ctx, StreamReported, writeSeq, at.idx, &storedMutation{header: at.m.Header, payload: at.m.Entity().Encode()}); err != nil {
			t.Fatal(err)
		}
	}
}

// reportedAsFormat5ForTest states the reported stream as format 5 held it:
// a status written as an update, no version in a header, and none in the
// metadata of a row.
func reportedAsFormat5ForTest(t *testing.T, q *Queries) {
	t.Helper()
	ctx := context.Background()
	if err := q.exec(ctx, `UPDATE reported_write_event_mutations SET version = 0`); err != nil {
		t.Fatal(err)
	}
	if err := q.exec(ctx, `UPDATE reported_write_event_mutations SET kind = ? WHERE kind = ? AND entity_type IN (?, ?)`, int64(Update), int64(Create),
		int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS), int64(apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS)); err != nil {
		t.Fatal(err)
	}
	for _, typ := range reportedTypes {
		table := entityTables[typ]
		rows, err := q.sqlDB().Query(`SELECT ` + table.id + `, metadata FROM ` + table.name)
		if err != nil {
			t.Fatal(err)
		}
		held := map[uint64][]byte{}
		for rows.Next() {
			var id uint64
			var md apigen.WriteMetadata
			if err := rows.Scan(&id, metadataInto(&md)); err != nil {
				t.Fatal(err)
			}
			md.Authorship.Version = 0
			held[id] = metadataBlob(&md)
		}
		if err := rows.Close(); err != nil {
			t.Fatal(err)
		}
		for id, blob := range held {
			if err := q.exec(ctx, `UPDATE `+table.name+` SET metadata = ? WHERE `+table.id+` = ?`, blob, id); err != nil {
				t.Fatal(err)
			}
		}
	}
}

// format5ForTest is a database as format 5 held it: the log of stateForTest
// with the reported stream as that format wrote it and two stale reports,
// and entity tables without the rows format 5 pruned, the marks of the view
// state, the status histories and the time of a node's last enrolment
// request. want is the entity tables and the mutations of the log of the
// writes of stateForTest at this format, without the report that gave no
// status and without its count as a pruned status.
func format5ForTest(t *testing.T) (dbPath string, want map[string][]string) {
	t.Helper()
	dbPath = filepath.Join(t.TempDir(), "primary.db")
	q := openForTest(dbPath)
	stateForTest(t, q)
	ctx := context.Background()
	if err := q.Close(); err != nil {
		t.Fatal(err)
	}
	want = dumpTablesForTest(t, dbPath, convertedTablesForTest)
	unheld := fmt.Sprintf(" entity_type=%d entity_id=8 ", int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS))
	held := want["reported_write_event_mutations"]
	want["reported_write_event_mutations"] = slices.DeleteFunc(held, func(row string) bool { return strings.Contains(row, unheld) })
	if len(held)-len(want["reported_write_event_mutations"]) != 1 {
		t.Fatalf("the fixture holds no report on an instance that is not in the tables: %v", held)
	}
	pruned := fmt.Sprintf("entity_type=%d entities=0 versions=1", int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS))
	counted := want["pruned_counts"]
	want["pruned_counts"] = slices.DeleteFunc(counted, func(row string) bool { return row == pruned })
	if len(counted)-len(want["pruned_counts"]) != 1 {
		t.Fatalf("the fixture does not count that report as one pruned status: %v", counted)
	}
	q = openForTest(dbPath)
	var stale uint64
	if err := q.sqlDB().QueryRow(`SELECT write_seq FROM reported_write_event_mutations WHERE entity_type = ? AND entity_id = 6 AND version = 2`,
		int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS)).Scan(&stale); err != nil {
		t.Fatal(err)
	}
	staleReportsForTest(t, q, stale)
	reportedAsFormat5ForTest(t, q)
	if err := q.walkLog(ctx, eventHashFormat5, func(b *storedBlock, s Stream, head *apigen.StreamHead) error {
		_, err := q.db.ExecContext(ctx, `UPDATE blocks SET `+s.String()+`_hash = ? WHERE block_seq = ?`, head.Hash, b.seq)
		return err
	}); err != nil {
		t.Fatal(err)
	}
	if err := q.Close(); err != nil {
		t.Fatal(err)
	}
	execForTest(t, dbPath,
		`ALTER TABLE core_write_events DROP COLUMN operation_group`,
		`ALTER TABLE reported_write_events DROP COLUMN operation_group`,
		`DELETE FROM scheduled_instance_status WHERE scheduled_instance_id IN (SELECT id FROM scheduled_instances WHERE in_view = 0)`,
		`DELETE FROM scheduled_instances WHERE in_view = 0`,
		`DELETE FROM deployment_versions WHERE in_view = 0`,
		`DROP INDEX idx_scheduled_instances_view`,
		`DROP INDEX idx_scheduled_instances_node`,
		`DROP INDEX idx_deployment_versions_deleted`,
		`ALTER TABLE scheduled_instances DROP COLUMN in_view`,
		`ALTER TABLE deployment_versions DROP COLUMN in_view`,
		`ALTER TABLE nodes DROP COLUMN last_enrollment_requested_at`,
		`DROP TABLE scheduled_instance_status_history`,
		`DROP TABLE node_status_history`,
		`UPDATE format_version SET version = 5 WHERE id = 1`)
	return dbPath, want
}

func TestFormat6ConversionBuildsTheTablesAgainFromTheLog(t *testing.T) {
	dbPath, want := format5ForTest(t)
	for table, rows := range map[string]int{"deployment_versions": 4, "scheduled_instances": 3, "scheduled_instance_status": 3, "scheduled_instance_status_history": 6, "node_status_history": 2} {
		if len(want[table]) != rows {
			t.Fatalf("the fixture holds %d rows of %s, want %d: %v", len(want[table]), table, rows, want[table])
		}
	}
	was := dumpTablesForTest(t, dbPath, []string{"deployment_versions", "scheduled_instances", "scheduled_instance_status"})
	if len(was["deployment_versions"]) != 1 || len(was["scheduled_instances"]) != 1 || len(was["scheduled_instance_status"]) != 1 {
		t.Fatalf("the format 5 fixture holds more than the view state: %v", was)
	}
	var logged, emptied int
	if err := sqlitedb.MustOpen(dbPath).QueryRow(`SELECT COUNT(*) FROM reported_write_event_mutations`).Scan(&logged); err != nil || logged != len(want["reported_write_event_mutations"])+3 {
		t.Fatalf("the format 5 fixture logs %d reports, want three more than the %d that gave a status, %v", logged, len(want["reported_write_event_mutations"]), err)
	}

	q := openForTest(dbPath)
	defer q.Close()
	if got := storedFormatForTest(t, dbPath); got != DataModelFormatVersion {
		t.Fatalf("the database is at format %d after the conversion", got)
	}
	if got := storedFormatForTest(t, dbPath+preFormat6Suffix); got != 5 {
		t.Fatalf("the copy beside the database is at format %d", got)
	}
	if differ := differingTablesForTest(want, dumpTablesForTest(t, dbPath, convertedTablesForTest)); len(differ) != 0 {
		t.Fatalf("the conversion gives other rows and other mutations than the writes made in %v", differ)
	}
	if err := q.sqlDB().QueryRow(`SELECT COUNT(*) FROM reported_write_events e WHERE NOT EXISTS (SELECT 1 FROM reported_write_event_mutations m WHERE m.write_seq = e.write_seq)`).Scan(&emptied); err != nil || emptied != 1 {
		t.Fatalf("%d events are left with no mutation, want the one that held the report on an instance that is not in the tables, %v", emptied, err)
	}
	var grouped int
	if err := q.sqlDB().QueryRow(`SELECT (SELECT COUNT(*) FROM core_write_events WHERE operation_group != 0) + (SELECT COUNT(*) FROM reported_write_events WHERE operation_group != 0)`).Scan(&grouped); err != nil || grouped != 0 {
		t.Fatalf("%d events of a log written before groups state a group, %v", grouped, err)
	}
	var left int
	if err := q.sqlDB().QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'format5\_%' ESCAPE '\'`).Scan(&left); err != nil || left != 0 {
		t.Fatalf("the conversion left %d of the tables it replaced, %v", left, err)
	}
	if err := q.VerifyLog(context.Background()); err != nil {
		t.Fatal(err)
	}
}

// The conversion compares the view state of each table it builds with the
// table it replaces, and leaves the database as it was when they differ.
func TestFormat6ConversionLeavesTheDatabaseWhenATableDiffers(t *testing.T) {
	for name, c := range map[string]struct{ change, want string }{
		"a column of a row":         {`UPDATE nodes SET name = 'changed' WHERE id = 9`, "table nodes: 2 rows differ"},
		"an instance of the view":   {`UPDATE scheduled_instances SET state = 1 WHERE id = 6`, "table scheduled_instances: 2 rows differ"},
		"a row the log has not":     {`INSERT INTO deployment_versions (deployment_id, version, value, deleted, metadata) SELECT 42, 9, value, 0, metadata FROM deployment_versions`, "table deployment_versions: 1 rows differ"},
		"a row format 5 had pruned": {`DELETE FROM scheduled_instance_status`, "table scheduled_instance_status: 1 rows differ"},
		"an id counter":             {`UPDATE entity_ids SET next = next + 1 WHERE entity_type = 2`, "table entity_ids: 2 id counters differ"},
		"a block of the log":        {`UPDATE core_write_event_mutations SET entity_id = 99 WHERE write_seq = 3 AND idx = 2`, "block 3: the seal of core"},
	} {
		dbPath, _ := format5ForTest(t)
		execForTest(t, dbPath, c.change)
		tables := append([]string{"nodes", "scheduled_instances", "deployment_versions", "scheduled_instance_status", "entity_ids"}, logTablesForTest...)
		before := dumpTablesForTest(t, dbPath, tables)
		for range 2 {
			message := openPanicForTest(dbPath)
			for _, want := range []string{"conversion from format 5", "left at format 5, with a copy at " + dbPath + preFormat6Suffix, c.want} {
				if !strings.Contains(message, want) {
					t.Fatalf("%s: the open stopped with %q, which does not say %q", name, message, want)
				}
			}
			if differ := differingTablesForTest(before, dumpTablesForTest(t, dbPath, tables)); len(differ) != 0 {
				t.Fatalf("%s: the stopped conversion changed %v", name, differ)
			}
			if got := storedFormatForTest(t, dbPath); got != 5 {
				t.Fatalf("%s: the database is at format %d after the stopped conversion", name, got)
			}
			if got := storedFormatForTest(t, dbPath+preFormat6Suffix); got != 5 {
				t.Fatalf("%s: the copy beside the database is at format %d", name, got)
			}
		}
		if _, err := os.Stat(dbPath + preFormat6Suffix); err != nil {
			t.Fatalf("%s: %v", name, err)
		}
	}
}

// fieldsReversedForTest is the message b with its fields in the reverse
// order: the same message to a decoder, in other bytes.
func fieldsReversedForTest(t *testing.T, b []byte) []byte {
	t.Helper()
	var fields [][]byte
	for len(b) > 0 {
		tag, n := binary.Uvarint(b)
		end := n
		switch tag & 7 {
		case 0:
			_, m := binary.Uvarint(b[end:])
			end += m
		case 1:
			end += 8
		case 2:
			size, m := binary.Uvarint(b[end:])
			end += m + int(size)
		case 5:
			end += 4
		default:
			t.Fatalf("wire type %d", tag&7)
		}
		fields = append(fields, b[:end])
		b = b[end:]
	}
	slices.Reverse(fields)
	return slices.Concat(fields...)
}

// A release that removes a field of a message writes a stored deployment in
// another order of bytes than the release before it. The conversion compares
// deployments and not their bytes.
func TestFormat6ConversionTakesADeploymentInAnotherOrderOfBytes(t *testing.T) {
	dbPath, want := format5ForTest(t)
	db := sqlitedb.MustOpenWriter(dbPath)
	var value []byte
	if err := db.QueryRow(`SELECT value FROM deployment_versions WHERE deployment_id = 42`).Scan(&value); err != nil {
		t.Fatal(err)
	}
	reversed := fieldsReversedForTest(t, value)
	if bytes.Equal(reversed, value) {
		t.Fatal("the fixture deployment has one field")
	}
	if _, err := db.Exec(`UPDATE deployment_versions SET value = ? WHERE deployment_id = 42`, reversed); err != nil {
		t.Fatal(err)
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	q := openForTest(dbPath)
	defer q.Close()
	if got := storedFormatForTest(t, dbPath); got != DataModelFormatVersion {
		t.Fatalf("the database is at format %d after the conversion", got)
	}
	if differ := differingTablesForTest(want, dumpTablesForTest(t, dbPath, convertedTablesForTest)); len(differ) != 0 {
		t.Fatalf("the conversion gives other rows than the writes made in %v", differ)
	}
}
