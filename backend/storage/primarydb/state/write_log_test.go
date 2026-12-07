package state

import (
	"context"
	"database/sql"
	"fmt"
	"path/filepath"
	"reflect"
	"sort"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

var materialisedTablesForTest = []string{
	"entity_ids", "pruned_counts", "value_keys", "secrets", "secret_versions", "configs", "config_versions", "value_directories",
	"asset_keys", "assets", "asset_versions", "asset_directories",
	"spaces", "users", "network_policies", "authz_grant_templates", "authz_grants",
	"agent_sessions", "agent_session_invites", "user_sessions", "nix_store_resets", "secret_keyslots", "root_keys", "system_config",
	"deployments", "deployment_versions", "scheduled_instances", "scheduled_instance_status", "nodes", "node_observed_status", "node_reported_status",
}

// dumpTables reads every row of the given tables through a second
// connection, as sorted text per table.
func dumpTables(t *testing.T, dbPath string, tables []string) map[string][]string {
	t.Helper()
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	out := map[string][]string{}
	for _, table := range tables {
		rows, err := db.Query(`SELECT * FROM ` + table)
		if err != nil {
			t.Fatal(err)
		}
		cols := erru.Must(rows.Columns())
		for rows.Next() {
			values := make([]any, len(cols))
			ptrs := make([]any, len(cols))
			for i := range values {
				ptrs[i] = &values[i]
			}
			if err := rows.Scan(ptrs...); err != nil {
				t.Fatal(err)
			}
			parts := make([]string, len(cols))
			for i, v := range values {
				if b, ok := v.([]byte); ok {
					v = fmt.Sprintf("%x", b)
				}
				parts[i] = fmt.Sprintf("%s=%v", cols[i], v)
			}
			out[table] = append(out[table], strings.Join(parts, " "))
		}
		if err := rows.Err(); err != nil {
			t.Fatal(err)
		}
		rows.Close()
		sort.Strings(out[table])
	}
	return out
}

func seedValueHistory(t *testing.T, s *Engine) {
	t.Helper()
	ctx := apigen.Context{}
	node := testNode(s, "node-a")
	space := createSpaceForTest(s, "team")
	deleteSpaceForTest(s, createSpaceForTest(s, "disbanded").ID)
	createUserForTest(s, "alice")
	deleteNetworkPolicyForTest(s, createNetworkPolicyForTest(s, apigen.UserAuthor(1)))
	createNetworkPolicyForTest(s, apigen.UserAuthor(1))
	deleteSpaceDomainPolicyForTest(s, createSpaceDomainPolicyForTest(s, "gone", apigen.UserAuthor(1)))
	createSpaceDomainPolicyForTest(s, "kept", apigen.UserAuthor(1))
	deleteNodeAccessPolicyForTest(s, createNodeAccessPolicyForTest(s, "gone", apigen.UserAuthor(1)))
	createNodeAccessPolicyForTest(s, "kept", apigen.UserAuthor(1))
	writeAcmeAttemptForTest(s, writeAcmeAttemptForTest(s, 0, "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED), "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED)
	writeAcmeAttemptForTest(s, 0, "kept.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED)
	deleteAcmeAttemptForTest(s, writeAcmeAttemptForTest(s, 0, "gone.test", apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_REQUESTED))
	insertGrantTemplateForTest(t, s, "ops", apigen.UserAuthor(1))
	deleteGrantForTest(t, s, insertGrantForTest(t, s, 1, apigen.UserAuthor(1), 10))
	insertGrantForTest(t, s, 1, apigen.UserAuthor(1), 11)
	insertNamedGrantForTest(t, s, "lockdown", apigen.UserAuthor(1))
	seedLatestOnlyHistory(t, s)
	dep := mustCreateDeploymentForNode(s, ctx, space.ID, "web", node.ID, testSpecWithVersion("v1"))
	pinned := createInstanceForTest(s, dep.Deployment.ID, dep.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeInstanceStatusForTest(s, pinned.ID, func(st *apigen.InstanceStatus) {
		st.BumpUpdatedAt()
		st.Runner = runnerStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING, 7)
	})
	kept := mustCreateDeploymentForNode(s, ctx, space.ID, "kept", node.ID, testSpecWithVersion("v1"))
	retired := createInstanceForTest(s, kept.Deployment.ID, kept.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	setInstanceState(s, retired.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	updateDeploymentSpec(s, ctx, kept.Deployment.ID, testSpecWithVersion("v2"))
	createInstanceForTest(s, kept.Deployment.ID, kept.Version()+1, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	setNodeObservedStatusForTest(s, "node-a", true, time.Now())
	for version, failures := range [][]apigen.ReconcileFailure{nil, {{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: "the proxy crashed"}}} {
		status := apigen.NodeReportedStatus{NodeID: node.ID, NodeVersion: 1, Failures: failures}
		op := Operation{Author: apigen.NodeAuthor(node.ID), Group: apigen.OperationGroup_OPERATION_GROUP_NODE_STATUS,
			Mutations: []apigen.Mutation{apigen.NodeReportedStatusMutationOf(uint32(version+1), status)}}
		if _, err := s.Submit(context.Background(), op).Wait(context.Background()); err != nil {
			t.Fatalf("the status of the node at version %d: %v", version+1, err)
		}
	}
	asset := setAssetByKeyForTest(s, "bundle", []byte("x"))
	setAssetByKeyForTest(s, "bundle", []byte("xy"))
	deleteAssetForTest(s, setAssetByKeyForTest(s, "gone", []byte("z")).AssetID)
	dir := createAssetDirectoryForTest(s, 1, 0, "dir", apigen.UserAuthor(1))
	deleteAssetDirectoryForTest(s, createAssetDirectoryForTest(s, 1, dir.ID, "sub", apigen.UserAuthor(1)).ID)
	secret := createSecretForTest(s, "token")
	appendSecretVersionForTest(s, secret, []byte{5})
	carrySecretForTest(s, secret, "token-renamed", pq.Update)
	carrySecretForTest(s, createSecretForTest(s, "doomed"), "doomed", pq.Delete)
	plainValue := createPlainValueForTest(s, "level", "one")
	writePlainValueForTest(s, plainValue, pq.Update, "two")
	renamePlainValueForTest(s, plainValue, "level-renamed")
	writePlainValueForTest(s, createPlainValueForTest(s, "stale", "one"), pq.Delete, "")
	folder := createVaultDirectoryForTest(s, 1, 0, "folder", apigen.UserAuthor(1))
	deleteVaultDirectoryForTest(s, createVaultDirectoryForTest(s, 1, folder.ID, "nested", apigen.UserAuthor(1)).ID)
	updateDeploymentSpec(s, ctx, dep.Deployment.ID, testSpecWithVersion("v2"))
	deleteDeployment(s, ctx, dep.Deployment.ID)
	if asset.AssetID == 0 {
		t.Fatal("asset was not created")
	}
}

func TestRebuildFromLogReproducesMaterialisedTables(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	s := openForTest(dbPath)
	defer s.Close()
	seedValueHistory(t, s)
	ctx := context.Background()
	if err := s.Queries().VerifyLog(ctx); err != nil {
		t.Fatalf("the log the engine wrote does not verify: %v", err)
	}
	for _, stream := range pq.Streams {
		if parts, err := s.Queries().StreamBlocks(ctx, stream, 0, 1_000); err != nil || len(parts) == 0 {
			t.Fatalf("the engine wrote no event to %s: %v", stream, err)
		}
	}
	before := dumpTables(t, dbPath, materialisedTablesForTest)
	for _, table := range materialisedTablesForTest {
		if len(before[table]) == 0 {
			t.Fatalf("scenario left %s empty", table)
		}
	}
	if err := s.q.Tx(ctx, func(tx *pq.Queries) error { return tx.RebuildFromLog(ctx) }); err != nil {
		t.Fatal(err)
	}
	after := dumpTables(t, dbPath, materialisedTablesForTest)
	for _, table := range materialisedTablesForTest {
		if !reflect.DeepEqual(before[table], after[table]) {
			t.Fatalf("%s differs after the rebuild\nlive:\n%s\nrebuilt:\n%s", table, strings.Join(before[table], "\n"), strings.Join(after[table], "\n"))
		}
	}
	next := createSecretForTest(s, "after-rebuild")
	var maxID sql.NullInt64
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	if err := db.QueryRow(`SELECT MAX(entity_id) FROM core_write_event_mutations WHERE entity_type = ? AND write_seq < (SELECT MAX(write_seq) FROM core_write_events)`, int64(apigen.CoreEntityType_CORE_ENTITY_SECRET)).Scan(&maxID); err != nil {
		t.Fatal(err)
	}
	if next <= uint64(maxID.Int64) {
		t.Fatalf("id %d allocated after the rebuild reuses an id at or below %d", next, maxID.Int64)
	}
}

// The engine writes as the node whose identifier it is opened with, whatever
// roles the nodes of the database have, and stops when no node has it.
func TestTheEngineIsTheNodeItsMachineIDNames(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	s := openForTest(dbPath)
	if self := s.Self(); self.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE || self.ID != 1 {
		t.Fatalf("the engine of a new cluster writes as %+v, want node 1", s.Self())
	}
	other := testNode(s, "other")
	if err := s.Close(); err != nil {
		t.Fatal(err)
	}
	s = Open(dbPath, "other")
	if self := s.Self(); self.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE || self.ID != other.ID {
		t.Fatalf("the engine opened as %q writes as %+v, want node %d", "other", s.Self(), other.ID)
	}
	if err := s.Close(); err != nil {
		t.Fatal(err)
	}
	defer func() {
		if message := fmt.Sprint(recover()); !strings.Contains(message, `no node of this database has the identifier "absent"`) {
			t.Fatalf("an open with an identifier no node has stopped with %q", message)
		}
	}()
	Open(dbPath, "absent")
}
