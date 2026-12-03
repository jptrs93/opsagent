package sq

import (
	"bytes"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/apigen/apigentest"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func TestOpenStampsAFreshDatabaseAndReopensIt(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	Open(path).Close()
	db := sqlitedb.MustOpen(path)
	var raw []byte
	if err := db.QueryRow(`SELECT value FROM local_kv WHERE key = ?`, formatVersionKey).Scan(&raw); err != nil || string(raw) != "3" {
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
		if msg, _ := r.(string); r == nil || !strings.Contains(msg, "v0.0.616") {
			t.Fatalf("Open accepted a database without a format version: %v", r)
		}
	}()
	Open(path).Close()
}

func cachedAssignmentForTest(id uint64, version uint32) apigen.InstanceState {
	return apigen.InstanceState{
		Instance: apigen.Instance{ID: id, NodeID: 23, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: version}},
		Config: apigen.DeploymentRecord{Deployment: apigen.Deployment{
			ID: 7, SpaceID: 2, Name: "api",
			Scheduling: apigen.DedicatedScheduling(true, 23),
			Spec: apigen.DeploymentSpec{
				Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
					Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
					Version:         "v1",
					UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
				}}},
				Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST},
			},
		}},
	}
}

// A database v0.0.638 wrote is at format 2, and the assignments it cached
// hold the meta of a deployment record in field 2. Open gives each the
// metadata a record carries now, so the node reads the version it ran.
func TestOpenConvertsTheCachedAssignmentsOfFormat2(t *testing.T) {
	path := filepath.Join(t.TempDir(), "secondary.db")
	Open(path).Close()
	former := func(version uint64) []byte {
		var meta []byte
		for _, f := range []struct {
			field apigen.Number
			value uint64
		}{{1, 1000}, {2, 2000}, {3, 31}, {4, 3}, {5, version}} {
			meta = apigen.AppendVarint(apigen.AppendTag(meta, f.field, apigen.VarintType), f.value)
		}
		return meta
	}
	old := cachedAssignmentForTest(42, 9)
	current := cachedAssignmentForTest(43, 4)
	current.Config.Metadata.Authorship.Version = 4
	db := sqlitedb.MustOpen(path)
	for id, blob := range map[uint64][]byte{42: apigentest.WithBytes(old.Encode(), 2, former(9), 2), 43: current.Encode()} {
		if _, err := db.Exec(`INSERT INTO local_scheduled_instance_cache (instance_id, blob) VALUES (?, ?)`, id, blob); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := db.Exec(`UPDATE local_kv SET value = ? WHERE key = ?`, []byte("2"), formatVersionKey); err != nil {
		t.Fatal(err)
	}
	db.Close()

	read := func() (format string, blobs map[uint64][]byte) {
		t.Helper()
		db := sqlitedb.MustOpen(path)
		defer db.Close()
		var raw []byte
		if err := db.QueryRow(`SELECT value FROM local_kv WHERE key = ?`, formatVersionKey).Scan(&raw); err != nil {
			t.Fatal(err)
		}
		rows, err := db.Query(`SELECT instance_id, blob FROM local_scheduled_instance_cache`)
		if err != nil {
			t.Fatal(err)
		}
		defer rows.Close()
		blobs = map[uint64][]byte{}
		for rows.Next() {
			var id uint64
			var blob []byte
			if err := rows.Scan(&id, &blob); err != nil {
				t.Fatal(err)
			}
			blobs[id] = blob
		}
		return string(raw), blobs
	}
	Open(path).Close()
	format, converted := read()
	if format != "3" {
		t.Fatalf("format after the open = %q, want 3", format)
	}
	state, err := apigen.DecodeInstanceState(converted[42])
	if err != nil {
		t.Fatal(err)
	}
	if md := state.Config.Metadata; state.Config.Version() != 9 || md.CreatedTime != 1000 || md.Acceptance.Time != 2000 || state.Config.Deleted || state.Config.Deployment.Name != "api" || state.Instance.ID != 42 {
		t.Fatalf("the converted assignment = %+v, want the record at version 9", state.Config)
	}
	if found, err := state.Config.AdoptFormerMeta(); err != nil || found {
		t.Fatalf("the converted assignment still holds the former meta: %v, %v", found, err)
	}
	if !bytes.Equal(converted[43], current.Encode()) {
		t.Fatal("an assignment that held no former meta was rewritten")
	}
	Open(path).Close()
	if format, again := read(); format != "3" || !bytes.Equal(again[42], converted[42]) || !bytes.Equal(again[43], converted[43]) {
		t.Fatal("a second open changed the database")
	}
}
