package pq

import (
	"context"
	_ "embed"
	"fmt"
	"net/netip"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// format4SQL is the dump of a database v0.0.638 wrote: the scenario of that
// release's rebuild test, then a second node with a deployment, an instance
// and two reports of a crash, a write to both streams in one sequence, a
// user's write, an agent's clone of a plain value with the delete of its
// source, and a space. After it come four events on the sessions that this
// format does not carry: a root session, a link, the redemption of the link
// with the session it opened, and the revocation of the root session. The
// settings hold the hash of a master password. The dump holds 103 write
// events, sequences 0 to 102, and 109 mutations. The converted log holds a
// block for each event that keeps a mutation, and the mutations that are
// carried.
//
//go:embed testdata/format4.sql
var format4SQL string

const (
	fixtureBlocks     = 100
	fixtureMutations  = 105
	fixtureSpaceBlock = 99
)

func format4ForTest(t *testing.T) string {
	t.Helper()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	execForTest(t, dbPath, format4SQL)
	return dbPath
}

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
	return storedDataModelFormat(db)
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

// eventForTest is the mutations one author writes in a block.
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
		last, seal, err := tx.LastSeal(ctx)
		if err != nil {
			return err
		}
		w := tx.OpenBlock(last, seal)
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
		apigen.CoreEntityType_CORE_ENTITY_SPACE: "SPACE", apigen.CoreEntityType_CORE_ENTITY_NODE: "NODE", apigen.CoreEntityType_CORE_ENTITY_NODE_STATUS: "NODE_STATUS",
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

// openForTest opens the database at dbPath, and creates a cluster there
// first when no file is.
func openForTest(dbPath string) *Queries {
	if _, err := os.Stat(dbPath); err != nil {
		CreateCluster(dbPath, PrimaryNode{Name: "primary", Identifier: "primary", Underlay: netip.MustParseAddr("192.0.2.1")})
	}
	return Open(dbPath)
}
