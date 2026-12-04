package pq

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/netip"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// A mutation of a replayed log states its version, and the reducer keeps it.
// A new write states none and the reducer counts it from the row.
func TestTheReducerKeepsAStatedVersionAndCountsAnUnstatedOne(t *testing.T) {
	ctx := context.Background()
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	stated := func(kind apigen.MutationKind, version uint32, name string) Mutation {
		m := DeploymentMutation(kind, deploymentForTest(5, name))
		m.Version = version
		return m
	}
	author := apigen.NodeAuthor(1)
	writeBlockForTest(t, q, by(author, 1000, stated(Create, 7, "app")))
	writeBlockForTest(t, q, by(author, 2000, stated(Update, 9, "renamed")))
	current, err := q.GetLatestDeployment(ctx, 5)
	if err != nil || current.Version() != 9 || current.Metadata.CreatedTime != 1000 {
		t.Fatalf("deployment 5 after two stated versions = %+v, %v", current, err)
	}
	block := writeBlockForTest(t, q, by(author, 3000, DeploymentMutation(Update, deploymentForTest(5, "again"))))
	if got := block.Core.Value.Events[0].Mutations[0].Header.Version; got != 10 {
		t.Fatalf("a write that states no version is logged as version %d, want 10", got)
	}
	var logged []uint32
	rows, err := q.db.QueryContext(ctx, `SELECT version FROM core_write_event_mutations WHERE entity_type = ? AND entity_id = 5 ORDER BY write_seq`, int64(deploymentType))
	if err != nil {
		t.Fatal(err)
	}
	for rows.Next() {
		var v uint32
		if err := rows.Scan(&v); err != nil {
			t.Fatal(err)
		}
		logged = append(logged, v)
	}
	rows.Close()
	if !reflect.DeepEqual(logged, []uint32{7, 9, 10}) {
		t.Fatalf("the log states versions %v, want 7, 9 and 10", logged)
	}
	rebuildForTest(t, q)
	if current, err := q.GetLatestDeployment(ctx, 5); err != nil || current.Version() != 10 || current.Deployment.Name != "again" {
		t.Fatalf("deployment 5 after a rebuild = %+v, %v", current, err)
	}
	deleted := writeBlockForTest(t, q, by(author, 4000, DeleteMutation(deploymentType, 5)))
	if got := deleted.Core.Value.Events[0].Mutations[0].Header.Version; got != 11 {
		t.Fatalf("the delete is logged as version %d, want 11", got)
	}
}

func TestOpenRefusesADatabaseWithoutTheDataModelFormat(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	execForTest(t, dbPath, `CREATE TABLE write_event_mutations (seq INTEGER PRIMARY KEY)`)
	if message := openPanicForTest(dbPath); !strings.Contains(message, "v0.0.641") {
		t.Fatalf("the open of a database without a format_version row: %q", message)
	}
}

func TestOpenRefusesADatabaseThatDidNotStartTheRequiredRelease(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	q := openForTest(dbPath)
	stateForTest(t, q)
	if err := q.Close(); err != nil {
		t.Fatal(err)
	}
	execForTest(t, dbPath, `UPDATE format_version SET version = 5`)
	tables := append([]string{"format_version"}, logTablesForTest...)
	before := dumpTablesForTest(t, dbPath, tables)
	if message := openPanicForTest(dbPath); !strings.Contains(message, "v0.0.641") {
		t.Fatalf("the open of a database at format 5: %q", message)
	}
	if differ := differingTablesForTest(before, dumpTablesForTest(t, dbPath, tables)); len(differ) != 0 {
		t.Fatalf("the refused open changed %v", differ)
	}
}

func TestOpenDropsTheTablesLitestreamLeft(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	openForTest(dbPath).Close()
	execForTest(t, dbPath,
		`CREATE TABLE _litestream_seq (id INTEGER PRIMARY KEY, seq INTEGER)`,
		`CREATE TABLE _litestream_lock (id INTEGER)`,
		`INSERT INTO _litestream_seq (id, seq) VALUES (1, 13542)`)
	Open(dbPath).Close()
	Open(dbPath).Close()
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	var left int
	if err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '\_litestream\_%' ESCAPE '\'`).Scan(&left); err != nil || left != 0 {
		t.Fatalf("%d tables of Litestream are left, %v", left, err)
	}
}

func TestOpenRefusesADatabaseFromANewerRelease(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	openForTest(dbPath).Close()
	db := sqlitedb.MustOpenWriter(dbPath)
	if _, err := db.Exec(`UPDATE format_version SET version = ?`, DataModelFormatVersion+1); err != nil {
		t.Fatal(err)
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	if message := openPanicForTest(dbPath); !strings.Contains(message, "newer release") {
		t.Fatalf("Open accepted a newer format: %q", message)
	}
}

// The genesis of a cluster is block 1: the two spaces, the built-in node
// access policies, the default space domain policy and the node of the
// primary, stated by the root key. Nothing writes a genesis at an open.
func TestANewClusterStartsWithTheGenesisBlock(t *testing.T) {
	ctx := context.Background()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	CreateCluster(dbPath, PrimaryNode{Name: "first", Identifier: "machine-a", Underlay: netip.MustParseAddr("192.0.2.7"), WGPublicKey: "key"})
	q := Open(dbPath)
	blocks, err := q.Blocks(ctx, 0, 10)
	if err != nil || len(blocks) != 1 || blocks[0].BlockSeq != 1 {
		t.Fatalf("a new log = %+v, %v", blocks, err)
	}
	var types []apigen.CoreEntityType
	for _, m := range blocks[0].Core.Value.Events[0].Mutations {
		if m.Kind() != apigen.MutationKind_MUTATION_KIND_CREATE {
			t.Fatalf("the genesis holds a mutation of kind %v", m.Kind())
		}
		types = append(types, m.Type())
	}
	space, access, domain, node := apigen.CoreEntityType_CORE_ENTITY_SPACE, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, apigen.CoreEntityType_CORE_ENTITY_NODE
	want := []apigen.CoreEntityType{space, space}
	for range nodeaccess.Builtins() {
		want = append(want, access)
	}
	if want = append(want, domain, node); !slices.Equal(types, want) {
		t.Fatalf("the genesis block holds %v, want %v", types, want)
	}
	if storedFormatForTest(t, dbPath) != DataModelFormatVersion {
		t.Fatal("a new database is not at the format of this release")
	}
	primary, err := q.GetNodeRowByIdentifier(ctx, "machine-a")
	if err != nil {
		t.Fatal(err)
	}
	if n := primary.Event.Value; n.ID != 1 || n.Operator.Name != "first" || !slices.Equal(n.Operator.Roles, []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_PRIMARY}) ||
		n.Reported.UnderlayAddress.Addr() != netip.MustParseAddr("192.0.2.7") || n.Reported.WgPublicKey != "key" {
		t.Fatalf("the node of the primary = %+v", n)
	}
	if identifier, err := q.PrimaryNodeIdentifier(ctx); err != nil || identifier != "machine-a" {
		t.Fatalf("the identifier of the node with the primary role = %q, %v", identifier, err)
	}
	if next, err := q.PeekEntityID(ctx, node); err != nil || next != 2 {
		t.Fatalf("the next node id = %d, %v, want 2", next, err)
	}
	q.Close()
	q = Open(dbPath)
	defer q.Close()
	if seq, err := q.LastBlockSeq(ctx); err != nil || seq != 1 {
		t.Fatalf("a second open wrote a block: last = %d, %v", seq, err)
	}
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	rebuildForTest(t, q)
}

func TestOpenRefusesAnEmptyDatabase(t *testing.T) {
	defer func() {
		if message := fmt.Sprint(recover()); !strings.Contains(message, "this database is empty") {
			t.Fatalf("Open of an empty database stopped with %q", message)
		}
	}()
	Open(filepath.Join(t.TempDir(), "primary.db"))
}

func TestCreateClusterRefusesADatabaseThatExists(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	openForTest(dbPath).Close()
	defer func() {
		if message := fmt.Sprint(recover()); !strings.Contains(message, "already holds a database") {
			t.Fatalf("a second create stopped with %q", message)
		}
	}()
	CreateCluster(dbPath, PrimaryNode{Name: "second", Identifier: "machine-b"})
}

func seedCloneForTest(t *testing.T, q *Queries) (source, clone uint64) {
	t.Helper()
	source, clone = 1, 2
	author := apigen.UserAuthor(7)
	writeBlockForTest(t, q, by(author, 1000,
		SpaceMutation(Create, apigen.Space{ID: 2, Name: "team"}),
		PlainValueMutation(Create, source, plainValueForTest(1, "level", "one"))))
	writeBlockForTest(t, q, by(author, 2000,
		CloneMutation(PlainValueMutation(Create, clone, plainValueForTest(2, "level", "one")), source),
		DeleteMutation(plainValueType, source)))
	return source, clone
}

func TestCloneIsStoredAndDecodedWithItsSource(t *testing.T) {
	ctx := context.Background()
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	source, clone := seedCloneForTest(t, q)

	rows, err := q.db.QueryContext(ctx, `SELECT e.block_seq, m.entity_id, m.kind, m.source_id FROM core_write_event_mutations m JOIN core_write_events e ON e.write_seq = m.write_seq
WHERE m.entity_type = ? ORDER BY m.write_seq, m.idx`, int64(plainValueType))
	if err != nil {
		t.Fatal(err)
	}
	type stored struct{ block, id, kind, source int64 }
	var got []stored
	for rows.Next() {
		var r stored
		if err := rows.Scan(&r.block, &r.id, &r.kind, &r.source); err != nil {
			t.Fatal(err)
		}
		got = append(got, r)
	}
	rows.Close()
	want := []stored{{2, int64(source), 1, 0}, {3, int64(clone), 5, int64(source)}, {3, int64(source), 3, 0}}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("stored rows = %+v, want %+v", got, want)
	}

	blocks, err := q.Blocks(ctx, 1, 3)
	if err != nil || len(blocks) != 2 {
		t.Fatalf("blocks 2 and 3 = %+v, %v", blocks, err)
	}
	created := &blocks[0].Core.Value.Events[0].Mutations[1]
	if _, ok := created.SourceID(); ok || created.Kind() != apigen.MutationKind_MUTATION_KIND_CREATE {
		t.Fatalf("a create reads back as %+v", created)
	}
	cloned := &blocks[1].Core.Value.Events[0].Mutations[0]
	if id, ok := cloned.SourceID(); cloned.Kind() != apigen.MutationKind_MUTATION_KIND_CLONE || !ok || id != source || cloned.Type() != plainValueType || cloned.EntityID() != clone {
		t.Fatalf("the clone reads back as %+v", cloned)
	}
	if value := cloned.Entity().Value.PlainValue; value == nil || value.ID != clone || value.SpaceID != 2 || value.Value != "one" {
		t.Fatalf("the clone reads back with the wrong payload: %+v", value)
	}
	if deleted := &blocks[1].Core.Value.Events[0].Mutations[1]; deleted.Kind() != apigen.MutationKind_MUTATION_KIND_DELETE || deleted.EntityID() != source || deleted.Entity() != nil {
		t.Fatalf("the delete of the source reads back as %+v", deleted)
	}

	latest, err := q.LatestMutation(ctx, plainValueType, clone)
	if err != nil {
		t.Fatal(err)
	}
	if id, ok := latest.SourceID(); !ok || id != source || latest.Kind() != apigen.MutationKind_MUTATION_KIND_CLONE {
		t.Fatalf("the newest mutation of the clone = %+v", latest)
	}
	if latest, err := q.LatestMutation(ctx, plainValueType, source); err != nil || latest.Kind() != apigen.MutationKind_MUTATION_KIND_DELETE {
		t.Fatalf("the newest mutation of the source = %+v, %v", latest, err)
	}
	if _, err := q.LatestMutation(ctx, plainValueType, 99); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("the newest mutation of an entity the log never saw: %v", err)
	}

	if row, err := q.GetPlainValueRowByID(ctx, clone); err != nil || row.SpaceID != 2 || row.ValueVersion != 1 {
		t.Fatalf("the clone has row %+v, %v", row, err)
	}
	if _, err := q.GetPlainValueRowByID(ctx, source); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("the source still has a row: %v", err)
	}
}

func TestCloneMutationBuildsACloneOfEveryMovableKind(t *testing.T) {
	for name, create := range map[string]Mutation{
		"deployment":  DeploymentMutation(Create, deploymentForTest(9, "app")),
		"secret":      SecretMutation(Update, 9, apigen.Secret{SpaceID: 2}),
		"plain value": PlainValueMutation(Update, 9, plainValueForTest(2, "k", "v")),
		"asset":       AssetMutation(Update, 9, apigen.Asset{SpaceID: 2}),
	} {
		if wire := create.Wire(); wire.Kind() == apigen.MutationKind_MUTATION_KIND_CLONE || wire.Header.SourceID != 0 {
			t.Fatalf("%s: a mutation that is not a clone is written as one", name)
		}
		wire := CloneMutation(create, 4).Wire()
		if id, ok := wire.SourceID(); wire.Kind() != apigen.MutationKind_MUTATION_KIND_CLONE || wire.Verb() != apigen.AuthzVerb_AUTHZ_VERB_CREATE || !ok || id != 4 {
			t.Fatalf("%s: the clone is written as %+v", name, wire.Header)
		}
		if wire.Type() != create.Type || wire.EntityID() != 9 || wire.Entity() == nil || wire.Header.Version != 0 {
			t.Fatalf("%s: the clone lost its header: %+v", name, wire.Header)
		}
		if !reflect.DeepEqual(*wire.Entity(), create.Entity) {
			t.Fatalf("%s: the payload of the clone differs from the create", name)
		}
	}
	if wire := DeleteMutation(plainValueType, 9).Wire(); wire.Kind() != apigen.MutationKind_MUTATION_KIND_DELETE || wire.Entity() != nil {
		t.Fatalf("a delete is written as %+v", wire)
	}
}

func TestAnUnknownStoredKindIsAnError(t *testing.T) {
	ctx := context.Background()
	level := entityOf(apigen.CoreEntityValueOneof{PlainValue: &apigen.PlainValue{SpaceID: 1, Fs: apigen.PlainValueFs{Key: "level"}, Value: "one"}})
	payload := level.Encode()
	for name, row := range map[string]struct {
		kind   apigen.MutationKind
		source int64
		want   string
	}{
		"a kind of zero":             {apigen.MutationKind_MUTATION_KIND_UNSPECIFIED, 0, "unknown kind 0"},
		"a kind the log never had":   {4, 0, "unknown kind 4"},
		"a source on an update":      {apigen.MutationKind_MUTATION_KIND_UPDATE, 3, "names source 3"},
		"a source on a plain create": {apigen.MutationKind_MUTATION_KIND_CREATE, 3, "names source 3"},
	} {
		q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
		if _, err := q.db.ExecContext(ctx, `INSERT INTO blocks (block_seq, epoch, core_write_seq, core_hash, reported_write_seq, reported_hash) VALUES (2, 1, 2, x'', 0, x'');
INSERT INTO core_write_events (write_seq, block_seq, time, author_kind, author, session_kind, session_id, author_time) VALUES (2, 2, 1000, 2, 1, 0, 0, 1000)`); err != nil {
			t.Fatal(err)
		}
		if _, err := q.db.ExecContext(ctx, `INSERT INTO core_write_event_mutations (write_seq, idx, entity_type, entity_id, kind, version, source_id, payload) VALUES (2, 0, ?, 5, ?, 1, ?, ?)`,
			int64(plainValueType), int64(row.kind), row.source, payload); err != nil {
			t.Fatal(err)
		}
		if _, err := q.Blocks(ctx, 1, 2); err == nil || !strings.Contains(err.Error(), row.want) {
			t.Fatalf("%s: the log reads as %v, want an error naming %q", name, err, row.want)
		}
		if _, err := q.StreamBlocks(ctx, StreamCore, 1, 10); err == nil || !strings.Contains(err.Error(), row.want) {
			t.Fatalf("%s: the stream reads as %v, want an error naming %q", name, err, row.want)
		}
		if m, err := q.LatestMutation(ctx, plainValueType, 5); err == nil || !strings.Contains(err.Error(), row.want) {
			t.Fatalf("%s: the newest mutation reads as %+v, %v", name, m, err)
		}
		if err := q.Tx(ctx, func(tx *Queries) error { return tx.RebuildFromLog(ctx) }); err == nil || !strings.Contains(err.Error(), row.want) {
			t.Fatalf("%s: the rebuild = %v, want an error naming %q", name, err, row.want)
		}
		if _, err := q.GetPlainValueRowByID(ctx, 5); !errors.Is(err, sql.ErrNoRows) {
			t.Fatalf("%s: the row was materialised: %v", name, err)
		}
		q.Close()
	}
}

func TestAMutationWithNoKindOrACloneWithNoSourceIsRefused(t *testing.T) {
	ctx := context.Background()
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	value := plainValueForTest(1, "level", "one")
	for name, m := range map[string]Mutation{
		"no kind":                    {Type: plainValueType, ID: 5, Entity: entityOf(apigen.CoreEntityValueOneof{PlainValue: &value})},
		"a clone of the entity":      CloneMutation(PlainValueMutation(Create, 5, value), 5),
		"a clone with a zero source": CloneMutation(PlainValueMutation(Create, 5, value), 0),
	} {
		if _, err := tryBlockForTest(q, by(apigen.UserAuthor(7), 1000, m)); err == nil {
			t.Fatalf("%s: the reducer accepted the mutation", name)
		}
		if _, err := q.GetPlainValueRowByID(ctx, 5); !errors.Is(err, sql.ErrNoRows) {
			t.Fatalf("%s: the row was materialised: %v", name, err)
		}
		if seq, err := q.LastBlockSeq(ctx); err != nil || seq != 1 {
			t.Fatalf("%s: the refused write left a block: last = %d, %v", name, seq, err)
		}
		if events, err := q.StreamBlocks(ctx, StreamCore, 1, 10); err != nil || len(events) != 0 {
			t.Fatalf("%s: the refused write left an event: %+v, %v", name, events, err)
		}
	}
}

func TestPeekEntityIDIsTheNextAllocationAndTakesNothing(t *testing.T) {
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	ctx := context.Background()
	for range 2 {
		if id, err := q.PeekEntityID(ctx, plainValueType); err != nil || id != 1 {
			t.Fatalf("peek of a type with no id yet = %d, %v, want 1", id, err)
		}
	}
	if id, err := q.NextEntityID(ctx, plainValueType); err != nil || id != 1 {
		t.Fatalf("the allocation after two peeks = %d, %v, want 1", id, err)
	}
	if id, err := q.PeekEntityID(ctx, plainValueType); err != nil || id != 2 {
		t.Fatalf("peek after one allocation = %d, %v, want 2", id, err)
	}
	if err := q.bumpEntityID(ctx, plainValueType, 2); err != nil {
		t.Fatal(err)
	}
	if id, err := q.NextEntityID(ctx, plainValueType); err != nil || id != 3 {
		t.Fatalf("the allocation after an applied create of the peeked id = %d, %v, want 3", id, err)
	}
}
