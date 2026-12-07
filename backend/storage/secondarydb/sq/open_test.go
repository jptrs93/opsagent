package sq

import (
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func TestOpenStampsAFreshDatabaseAndReopensIt(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	Open(path).Close()
	db := sqlitedb.MustOpen(path)
	var raw []byte
	if err := db.QueryRow(`SELECT value FROM local_kv WHERE key = ?`, formatVersionKey).Scan(&raw); err != nil || string(raw) != "5" {
		t.Fatalf("format_version = %q, %v", raw, err)
	}
	db.Close()
	Open(path).Close()
}

func TestOpenRefusesADatabaseWithoutTheDataModelFormat(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	legacy := sqlitedb.MustOpen(path)
	if _, err := legacy.Exec(`CREATE TABLE local_kv (key TEXT PRIMARY KEY, value BLOB NOT NULL)`); err != nil {
		t.Fatal(err)
	}
	legacy.Close()
	defer func() {
		r := recover()
		if msg, _ := r.(string); r == nil || !strings.Contains(msg, "v0.0.641") {
			t.Fatalf("Open accepted a database without a format version: %v", r)
		}
	}()
	Open(path).Close()
}

func TestOpenRefusesADatabaseOfAnEarlierFormat(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	Open(path).Close()
	db := sqlitedb.MustOpen(path)
	if _, err := db.Exec(`UPDATE local_kv SET value = ? WHERE key = ?`, []byte("3"), formatVersionKey); err != nil {
		t.Fatal(err)
	}
	db.Close()
	defer func() {
		r := recover()
		if msg, _ := r.(string); r == nil || !strings.Contains(msg, "v0.0.641") {
			t.Fatalf("Open accepted a database of format 3: %v", r)
		}
	}()
	Open(path).Close()
}

// A worker that a release up to v0.0.643 started holds its node id in its
// cached instances alone. Format 5 stores it and drops the cache, with the
// statuses of the instances of the system deployments and the stored
// projection.
func TestOpenTakesAFormat4DatabaseToFormat5(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	Open(path).Close()
	db := sqlitedb.MustOpen(path)
	netproxy := apigen.InstanceState{
		Instance: apigen.Instance{ID: 3, NodeID: 23, Deployment: apigen.DeploymentRef{DeploymentID: 2, Version: 1}, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING},
		Config: apigen.DeploymentRecord{
			Deployment: apigen.Deployment{ID: 2, SpaceID: 1, Name: "app", Scheduling: apigen.DedicatedScheduling(false, 23), Spec: apigen.DeploymentSpec{
				Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
					Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
					Runtime:         apigen.ContainerRuntime{User: "1000"},
					UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
				}}},
				Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST},
			}},
			Metadata: apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 1}},
		},
	}
	system := netproxy
	system.Instance.ID, system.Instance.Deployment.DeploymentID = 1, 1
	system.Config.Deployment.ID, system.Config.Deployment.SpaceID, system.Config.Deployment.Name = 1, 0, "opendeploy-net"
	for _, stmt := range []string{
		`CREATE TABLE local_scheduled_instance_cache (instance_id INTEGER PRIMARY KEY, blob BLOB NOT NULL)`,
		`UPDATE local_kv SET value = '4' WHERE key = 'format_version'`,
		`INSERT INTO scheduled_instance_status (scheduled_instance_id, version, updated_at) VALUES (1, 1, 1), (1, 2, 2), (3, 1, 1)`,
		`INSERT INTO projection_tree (path, kind, leaf) VALUES (x'0000000000000001', 1, x'01')`,
		`INSERT INTO local_kv (key, value) VALUES ('projection_tree_spine', x'01')`,
	} {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatal(err)
		}
	}
	for _, st := range []apigen.InstanceState{netproxy, system} {
		if _, err := db.Exec(`INSERT INTO local_scheduled_instance_cache (instance_id, blob) VALUES (?, ?)`, st.Instance.ID, st.Encode()); err != nil {
			t.Fatal(err)
		}
	}
	db.Close()

	Open(path).Close()
	db = sqlitedb.MustOpen(path)
	defer db.Close()
	var format, nodeID []byte
	if err := db.QueryRow(`SELECT value FROM local_kv WHERE key = ?`, formatVersionKey).Scan(&format); err != nil || string(format) != "5" {
		t.Fatalf("format_version = %q, %v", format, err)
	}
	if err := db.QueryRow(`SELECT value FROM local_kv WHERE key = ?`, storage.LocalKVNodeID).Scan(&nodeID); err != nil || string(nodeID) != "23" {
		t.Fatalf("node_id = %q, %v", nodeID, err)
	}
	var tables int
	if err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE name = 'local_scheduled_instance_cache'`).Scan(&tables); err != nil || tables != 0 {
		t.Fatalf("the cache of instances is still there: %d, %v", tables, err)
	}
	var system1, app3, tree, spine int
	if err := db.QueryRow(`SELECT (SELECT COUNT(*) FROM scheduled_instance_status WHERE scheduled_instance_id = 1), (SELECT COUNT(*) FROM scheduled_instance_status WHERE scheduled_instance_id = 3),
 (SELECT COUNT(*) FROM projection_tree), (SELECT COUNT(*) FROM local_kv WHERE key = 'projection_tree_spine')`).Scan(&system1, &app3, &tree, &spine); err != nil {
		t.Fatal(err)
	}
	if system1 != 0 || app3 != 1 || tree != 0 || spine != 0 {
		t.Fatalf("statuses of the system instance %d, of the instance of a user %d, stored projection rows %d and spine %d, want 0, 1, 0 and 0", system1, app3, tree, spine)
	}
}

func TestOpenRefusesADatabaseOfALaterFormat(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	Open(path).Close()
	db := sqlitedb.MustOpen(path)
	if _, err := db.Exec(`UPDATE local_kv SET value = '6' WHERE key = ?`, formatVersionKey); err != nil {
		t.Fatal(err)
	}
	db.Close()
	defer func() {
		r := recover()
		if msg, _ := r.(string); r == nil || !strings.Contains(msg, "newer release") {
			t.Fatalf("Open accepted a database of format 6: %v", r)
		}
	}()
	Open(path).Close()
}
