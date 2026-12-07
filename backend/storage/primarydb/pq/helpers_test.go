package pq

import (
	"bytes"
	"context"
	_ "embed"
	"fmt"
	"net/netip"
	"os"
	"sort"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func execForTest(t *testing.T, dbPath string, statements ...string) {
	t.Helper()
	db := sqlitedb.MustOpenWriter(dbPath)
	for _, stmt := range statements {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("%.80s: %v", stmt, err)
		}
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
}

var entityTablesForTest = append([]string{"entity_ids", "pruned_counts"}, materialisedTables...)

var logTablesForTest = []string{"blocks", "core_write_events", "core_write_event_mutations", "reported_write_events", "reported_write_event_mutations"}

func dumpTablesForTest(t *testing.T, dbPath string, tables []string) map[string][]string {
	t.Helper()
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	out := map[string][]string{}
	for _, table := range tables {
		rows, err := db.Query(`SELECT * FROM ` + table)
		if err != nil {
			t.Fatal(err)
		}
		cols, _ := rows.Columns()
		for rows.Next() {
			values := make([]any, len(cols))
			dest := make([]any, len(cols))
			for i := range values {
				dest[i] = &values[i]
			}
			if err := rows.Scan(dest...); err != nil {
				t.Fatal(err)
			}
			var parts []string
			for i, v := range values {
				if b, ok := v.([]byte); ok {
					v = fmt.Sprintf("%x", b)
				}
				parts = append(parts, fmt.Sprintf("%s=%v", cols[i], v))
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

func differingTablesForTest(a, b map[string][]string) []string {
	var out []string
	for table := range a {
		if strings.Join(a[table], "\n") != strings.Join(b[table], "\n") {
			out = append(out, table)
		}
	}
	sort.Strings(out)
	return out
}

func storedFormatForTest(t *testing.T, dbPath string) int64 {
	t.Helper()
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	var version int64
	if err := db.QueryRow(`SELECT version FROM format_version WHERE id = 1`).Scan(&version); err != nil {
		t.Fatal(err)
	}
	return version
}

func openPanicForTest(dbPath string) (message string) {
	defer func() {
		if r := recover(); r != nil {
			message = fmt.Sprint(r)
		}
	}()
	openForTest(dbPath).Close()
	return ""
}

// eventForTest is the mutations one author writes in a block, at a time on
// its own clock. A block is of the time of its first event.
type eventForTest struct {
	author apigen.Author
	at     int64
	ms     []Mutation
}

func by(author apigen.Author, at int64, ms ...Mutation) eventForTest {
	return eventForTest{author: author, at: at, ms: ms}
}

func tryBlockForTest(q *Queries, events ...eventForTest) (*apigen.Block, error) {
	ctx := context.Background()
	var block *apigen.Block
	err := q.Tx(ctx, func(tx *Queries) error {
		last, err := tx.LastBlock(ctx)
		if err != nil {
			return err
		}
		w := tx.OpenBlock(last, events[0].at)
		for _, e := range events {
			w.Begin(e.author.Header(e.at))
			if _, err := w.apply(ctx, e.ms); err != nil {
				return err
			}
			if err := w.end(ctx); err != nil {
				return err
			}
		}
		block, err = w.Seal(ctx)
		return err
	})
	return block, err
}

// writeBlockForTest writes one block that holds the events given, each
// closed as the engine closes the events of an operation.
func writeBlockForTest(t *testing.T, q *Queries, events ...eventForTest) *apigen.Block {
	t.Helper()
	block, err := tryBlockForTest(q, events...)
	if err != nil {
		t.Fatal(err)
	}
	return block
}

func rebuildForTest(t *testing.T, q *Queries) {
	t.Helper()
	ctx := context.Background()
	if err := q.Tx(ctx, func(tx *Queries) error { return tx.RebuildFromLog(ctx) }); err != nil {
		t.Fatal(err)
	}
}

func kindsOf(ms []apigen.Mutation) []string {
	types := map[apigen.CoreEntityType]string{
		apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT: "DEPLOYMENT", apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE: "PLAIN_VALUE",
		apigen.CoreEntityType_CORE_ENTITY_INSTANCE: "INSTANCE", apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS: "INSTANCE_STATUS",
		apigen.CoreEntityType_CORE_ENTITY_SPACE: "SPACE", apigen.CoreEntityType_CORE_ENTITY_NODE: "NODE", apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS: "NODE_STATUS",
	}
	kinds := map[apigen.MutationKind]string{
		apigen.MutationKind_MUTATION_KIND_CREATE: "CREATE", apigen.MutationKind_MUTATION_KIND_UPDATE: "UPDATE",
		apigen.MutationKind_MUTATION_KIND_DELETE: "DELETE", apigen.MutationKind_MUTATION_KIND_CLONE: "CLONE",
	}
	out := make([]string, 0, len(ms))
	for i := range ms {
		out = append(out, fmt.Sprintf("%s:%s:v%d", types[ms[i].Type()], kinds[ms[i].Kind()], ms[i].Header.Version))
	}
	return out
}

func testSpec() apigen.DeploymentSpec {
	return apigen.DeploymentSpec{
		Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
			Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
			UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
		}}},
		Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST},
	}
}

func deploymentForTest(id uint64, name string) *apigen.Deployment {
	return &apigen.Deployment{ID: id, Name: name, SpaceID: 1, Spec: testSpec(), Scheduling: apigen.DedicatedScheduling(true, 1)}
}

func plainValueForTest(space uint64, key, value string) apigen.PlainValue {
	return apigen.PlainValue{SpaceID: space, Fs: apigen.PlainValueFs{Key: key}, Value: value}
}

func nodeForTest(id uint64, name string, roles ...apigen.NodeRole) *apigen.Node {
	return &apigen.Node{ID: id, Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
		Operator: apigen.NodeOperator{Name: name, Roles: roles},
		Reported: apigen.NodeReported{Identifier: name, UnderlayAddress: apigen.IpAddress{Value: apigen.IpAddressValueOneof{Ipv4: &apigen.IPv4Address{Octets: []byte{10, 0, 0, byte(id)}}}}}}
}

var testRelease = apigen.RunningRelease{Version: "v0.0.1", Sha256: bytes.Repeat([]byte{1}, 32)}

// openForTest opens the database at dbPath, and creates a cluster there
// first when no file is.
func openForTest(dbPath string) *Queries {
	if _, err := os.Stat(dbPath); err != nil {
		CreateCluster(dbPath, PrimaryNode{Name: "primary", Identifier: "primary", Underlay: netip.MustParseAddr("192.0.2.1"), Release: testRelease})
	}
	return Open(dbPath)
}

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
	nodeObservedStatus := func(at int64, connected bool) *apigen.NodeObservedStatus {
		return &apigen.NodeObservedStatus{NodeID: 9, UpdatedAt: apigen.Some(time.UnixMilli(at)), IsConnected: connected}
	}
	writeBlockForTest(t, q, by(primary, 6500, NodeMutation(Create, nodeForTest(9, "worker"))), by(worker, 6501, NodeObservedStatusMutation(1, nodeObservedStatus(1_800_000_000_000, true))))
	writeBlockForTest(t, q, by(user, 7000, DeploymentMutation(Update, deploymentForTest(42, "renamed"))))
	writeBlockForTest(t, q, by(primary, 7100, InstanceMutation(Update, instance(5, 42, 1, final)), InstanceMutation(Create, instance(6, 42, 2, serving))))
	writeBlockForTest(t, q, by(worker, 7200, InstanceStatusMutation(1, status(6, 1_800_000_000_500, 0))))
	writeBlockForTest(t, q, by(worker, 7300, InstanceStatusMutation(2, status(6, 1_800_000_000_900, 1)), NodeObservedStatusMutation(2, nodeObservedStatus(1_800_000_000_900, false))))
	writeBlockForTest(t, q, by(worker, 7400, InstanceStatusMutation(1, status(8, 1_800_000_000_950, 0))))
	writeBlockForTest(t, q, by(user, 8000, DeploymentMutation(Create, deploymentForTest(43, "gone"))), by(primary, 8000, InstanceMutation(Create, instance(7, 43, 1, serving))))
	writeBlockForTest(t, q, by(worker, 8100, InstanceStatusMutation(1, status(7, 1_800_000_001_000, 0))))
	writeBlockForTest(t, q, by(user, 8200, DeleteMutation(deploymentType, 43)))
	writeBlockForTest(t, q, by(primary, 8300, InstanceMutation(Update, instance(7, 43, 1, final))))
}
