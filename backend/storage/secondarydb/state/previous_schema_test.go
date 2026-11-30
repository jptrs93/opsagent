package state

import (
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/apigen/apigentest"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// The status table of a worker on a release up to v0.0.635.
const previousStatusTable = `CREATE TABLE scheduled_instance_status (
    scheduled_instance_id   INTEGER NOT NULL,
    updated_at              INTEGER NOT NULL,
    preparer_spec_version   INTEGER,
    preparer_artifact       TEXT,
    preparer_inputs_status  INTEGER NOT NULL DEFAULT 0,
    preparer_image_status   INTEGER NOT NULL DEFAULT 0,
    runner_spec_version     INTEGER,
    runner_pid              INTEGER,
    runner_artifact         TEXT,
    runner_status           INTEGER,
    runner_num_restarts     INTEGER,
    runner_last_restart_at  INTEGER,
    runner_extra_blob       BLOB    NOT NULL DEFAULT x'',
    runner_exit_code        INTEGER,
    PRIMARY KEY (scheduled_instance_id, updated_at)
)`

func TestAWorkerDatabaseOfThePreviousSchemaOpens(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	cached := apigen.InstanceState{
		Instance: apigen.Instance{ID: 11, NodeID: 23, Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: 9}, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING},
		Config: apigen.DeploymentRecord{
			Deployment: apigen.Deployment{ID: 7, Scheduling: apigen.DedicatedScheduling(true, 23), SpaceID: 1, Name: "api", Spec: *testSpecWithVersion("v3")},
			Meta:       apigen.EntityMeta{Version: 9, UpdatedTime: 1000},
		},
	}
	blob := apigentest.WithVarint(cached.Encode(), 6, 4, 2, 2)
	db := sqlitedb.MustOpen(dbPath)
	for _, stmt := range []string{
		`CREATE TABLE local_kv (key TEXT PRIMARY KEY, value BLOB NOT NULL)`,
		`INSERT INTO local_kv (key, value) VALUES ('format_version', '2')`,
		`CREATE TABLE local_scheduled_instance_cache (instance_id INTEGER PRIMARY KEY, blob BLOB NOT NULL)`,
		previousStatusTable,
		`INSERT INTO scheduled_instance_status (scheduled_instance_id, updated_at, preparer_spec_version, preparer_artifact, preparer_inputs_status, preparer_image_status)
VALUES (11, 1000, 4, '', 1, 0)`,
		`INSERT INTO scheduled_instance_status (scheduled_instance_id, updated_at, preparer_spec_version, preparer_artifact, preparer_inputs_status, preparer_image_status,
 runner_spec_version, runner_pid, runner_artifact, runner_status, runner_num_restarts)
VALUES (11, 2000, 4, 'example/app:v3', 2, 4, 4, 812, 'example/app:v3', 2, 3)`,
	} {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("%s: %v", stmt, err)
		}
	}
	if _, err := db.Exec(`INSERT INTO local_scheduled_instance_cache (instance_id, blob) VALUES (11, ?)`, blob); err != nil {
		t.Fatal(err)
	}
	db.Close()

	for range 2 {
		store := Open(dbPath)
		got := store.FetchScheduledSnapshot(nil)
		if len(got) != 1 || got[0].Instance.ID != 11 || got[0].Config.Meta.Version != 9 || got[0].Config.Deployment.Name != "api" || got[0].Config.WorkloadVersion() != "v3" {
			t.Fatalf("assignments after the open = %+v, want instance 11 at version 9", got)
		}
		status := got[0].Status.Value
		if !status.Preparer.Present || status.Preparer.Value.Artifact != "example/app:v3" || status.Preparer.Value.Rollup() != apigen.PreparationStatus_PREPARATION_STATUS_READY {
			t.Fatalf("preparer after the open = %+v, want the ready artifact", status.Preparer)
		}
		if r := status.Runner.Value; !status.Runner.Present || r.RunningPid.Value != 812 || r.NumberOfRestarts != 3 || r.RunningArtifact != "example/app:v3" {
			t.Fatalf("runner after the open = %+v, want pid 812 on its fourth run", status.Runner)
		}
		store.MustWriteInstanceStatus(11, func(s *apigen.InstanceStatus) bool {
			s.BumpUpdatedAt()
			return true
		})
		if err := store.Close(); err != nil {
			t.Fatal(err)
		}
	}
	check := sqlitedb.MustOpen(dbPath)
	defer check.Close()
	var columns int
	if err := check.QueryRow(`SELECT COUNT(*) FROM pragma_table_info('scheduled_instance_status') WHERE name LIKE '%spec_version'`).Scan(&columns); err != nil {
		t.Fatal(err)
	}
	if columns != 0 {
		t.Fatalf("scheduled_instance_status kept %d spec version columns", columns)
	}
}
