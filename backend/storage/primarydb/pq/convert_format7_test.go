package pq

import (
	"context"
	"crypto/sha256"
	"database/sql"
	_ "embed"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// format6Fixture is a database v0.0.643 wrote: the primary (node 1) with its
// system deployments 1 and 2, worker-a (node 2) accepted with 3 and 4, both
// upgraded, worker-b (node 3) whose request expired, worker-c (node 4)
// accepted with 5 and 6 and then evicted, which deleted them, the built-in
// node access policies 1 (the system space) and 2, a user deployment 7 on
// worker-a with a status, a grant that names 4 and 7, a network policy to
// 4 and one to space 2, log chunks of the agent of worker-a, of 4 and of 7,
// and a status of worker-a that states the version of its agent.
//
//go:embed testdata/format6.sql
var format6Fixture string

func format6ForTest(t *testing.T) string {
	t.Helper()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	execForTest(t, dbPath, format6Fixture)
	return dbPath
}

func formatOfForTest(t *testing.T, dbPath string) int64 {
	t.Helper()
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	var version int64
	if err := db.QueryRow(`SELECT version FROM format_version WHERE id = 1`).Scan(&version); err != nil {
		t.Fatal(err)
	}
	return version
}

func mutationsOfForTest(t *testing.T, q *Queries, typ apigen.CoreEntityType) map[uint64][]*apigen.CoreEntity {
	t.Helper()
	out := map[uint64][]*apigen.CoreEntity{}
	if err := eachPayload(context.Background(), q, typ, func(r *storedRow, e *apigen.CoreEntity) error {
		out[r.id] = append(out[r.id], e)
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return out
}

// openRefusedForTest opens the database and returns what the open panicked
// with.
func openRefusedForTest(t *testing.T, dbPath string) string {
	t.Helper()
	var refusal string
	func() {
		defer func() { refusal = fmt.Sprint(recover()) }()
		Open(dbPath).Close()
	}()
	return refusal
}

// tamperForTest changes the log of a format 6 database outside an open and
// seals it again, as a log that v0.0.643 wrote that way would be sealed.
func tamperForTest(t *testing.T, dbPath string, typ apigen.CoreEntityType, id uint64, change func(e *apigen.CoreEntity)) {
	t.Helper()
	ctx := context.Background()
	db := sqlitedb.MustOpenWriter(dbPath)
	defer db.Close()
	q := &Queries{db: &conn{raw: db, root: db}}
	var rewrites []payloadRewrite
	if err := eachPayload(ctx, q, typ, func(r *storedRow, e *apigen.CoreEntity) error {
		if r.id == id && e != nil {
			change(e)
			rewrites = append(rewrites, payloadRewrite{StreamOf(typ), r.writeSeq, r.idx, e.Encode()})
		}
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	for _, w := range rewrites {
		if _, err := db.Exec(`UPDATE `+w.stream.mutations()+` SET payload = ? WHERE write_seq = ? AND idx = ?`, w.payload, w.writeSeq, w.idx); err != nil {
			t.Fatal(err)
		}
	}
	resealFormat6ForTest(t, db)
}

// resealFormat6ForTest writes the seal of every block of a format 6
// database again, with the hash of format 6.
func resealFormat6ForTest(t *testing.T, db *sql.DB) {
	t.Helper()
	var last int64
	if err := db.QueryRow(`SELECT MAX(block_seq) FROM blocks`).Scan(&last); err != nil {
		t.Fatal(err)
	}
	for _, s := range Streams {
		rows, err := db.Query(`SELECT e.write_seq, e.block_seq, e.time, e.author_kind, e.author, e.session_kind, e.session_id, e.author_time, e.operation_group,
m.entity_type, m.entity_id, m.kind, m.version, m.source_id, m.payload
FROM ` + s.events() + ` e LEFT JOIN ` + s.mutations() + ` m ON m.write_seq = e.write_seq ORDER BY e.write_seq, m.idx`)
		if err != nil {
			t.Fatal(err)
		}
		blocks := map[int64]*storedBlock{}
		for rows.Next() {
			var writeSeq, sessionID uint64
			var seq, at, authorKind, sessionKind, group int64
			var entityType, entityID, kind, version, source sql.NullInt64
			var header apigen.EventHeader
			var m storedMutation
			if err := rows.Scan(&writeSeq, &seq, &at, &authorKind, &header.Author, &sessionKind, &sessionID, &header.AuthorTime, &group,
				&entityType, &entityID, &kind, &version, &source, &m.payload); err != nil {
				t.Fatal(err)
			}
			b := blocks[seq]
			if b == nil {
				b = &storedBlock{seq: seq, time: at, events: map[Stream][]*storedEvent{}}
				blocks[seq] = b
			}
			if n := len(b.events[s]); n == 0 || b.events[s][n-1].writeSeq != writeSeq {
				header.AuthorKind, header.Session, header.OperationGroupID = apigen.AuthorKind(authorKind), sessionOf(sessionKind, sessionID), apigen.OperationGroup(group)
				b.events[s] = append(b.events[s], &storedEvent{blockSeq: seq, writeSeq: writeSeq, header: header})
			}
			if !entityType.Valid {
				continue
			}
			m.header = apigen.MutationHeader{
				EntityType: apigen.CoreEntityType(entityType.Int64), Kind: apigen.MutationKind(kind.Int64),
				EntityID: uint64(entityID.Int64), Version: uint32(version.Int64), SourceID: uint64(source.Int64),
			}
			e := b.events[s][len(b.events[s])-1]
			e.mutations = append(e.mutations, m)
		}
		if err := errors.Join(rows.Err(), rows.Close()); err != nil {
			t.Fatal(err)
		}
		hash := make([]byte, sha256.Size)
		for seq := int64(1); seq <= last; seq++ {
			if b := blocks[seq]; b != nil {
				hash = format6StreamHash(hash, s, b)
			}
			if _, err := db.Exec(`UPDATE blocks SET `+s.String()+`_hash = ? WHERE block_seq = ?`, hash, seq); err != nil {
				t.Fatal(err)
			}
		}
	}
}

func TestTheConversionToFormat7RemovesTheSystemDeploymentsFromTheLog(t *testing.T) {
	dbPath := format6ForTest(t)
	q := Open(dbPath)
	ctx := context.Background()
	if got := formatOfForTest(t, dbPath); got != 7 {
		t.Fatalf("format %d after the open, want 7", got)
	}
	if _, err := os.Stat(dbPath + preFormat7Suffix); err != nil {
		t.Fatalf("no copy of the database before the conversion: %v", err)
	}
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	if last, err := q.LastBlockSeq(ctx); err != nil || last != 23 {
		t.Fatalf("the last block is %d, %v, want the 23 the log held", last, err)
	}

	deployments := mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
	if len(deployments) != 1 || deployments[7] == nil {
		t.Fatalf("the log holds the deployments %v, want 7 alone", keysForTest(deployments))
	}
	instances := mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_INSTANCE)
	for id, writes := range instances {
		if writes[0].Value.Instance.Deployment.DeploymentID != 7 {
			t.Fatalf("the log holds instance %d of deployment %d", id, writes[0].Value.Instance.Deployment.DeploymentID)
		}
	}
	statuses := mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS)
	for id := range statuses {
		if instances[id] == nil {
			t.Fatalf("the log holds a status of the removed instance %d", id)
		}
	}
	if len(statuses) != 1 {
		t.Fatalf("the log holds the statuses of the instances %v, want the instance of deployment 7", keysForTest(statuses))
	}
	if policies := mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY); len(policies) != 1 || policies[2] == nil {
		t.Fatalf("the log holds the node access policies %v, want 2 alone", keysForTest(policies))
	}
	networkPolicies := mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY)
	if len(networkPolicies) != 1 {
		t.Fatalf("the log holds the network policies %v, want the one to space 2", keysForTest(networkPolicies))
	}
	for _, writes := range networkPolicies {
		if writes[0].Value.NetworkPolicy.Destination.Target.Value.Space == nil {
			t.Fatalf("the network policy kept is %+v", writes[0].Value.NetworkPolicy)
		}
	}
	chunks := mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK)
	var chunkDeployments []uint64
	for _, writes := range chunks {
		chunkDeployments = append(chunkDeployments, writes[0].Value.LogChunk.DeploymentID)
	}
	if len(chunks) != 2 || !containsForTest(chunkDeployments, 0) || !containsForTest(chunkDeployments, 7) {
		t.Fatalf("the log holds the log chunks of the deployments %v, want 0 and 7", chunkDeployments)
	}
	for id, writes := range mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT) {
		for _, g := range writes {
			if rule := g.Value.AuthzGrant.Grant.Value.Rule; rule != nil && rule.Selector.EntityRefs.ExactEntityRefs.Present {
				refs := rule.Selector.EntityRefs.ExactEntityRefs.Value.Values
				if len(refs) != 1 || *refs[0].Target.Value.Value.Deployment != 7 {
					t.Fatalf("grant %d names %+v, want deployment 7 alone", id, refs)
				}
			}
		}
	}

	nodes := mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_NODE)
	for id, writes := range nodes {
		for _, e := range writes {
			n := e.Value.Node
			if len(n.UnknownFields()) != 0 || len(n.Reported.UnknownFields()) != 0 {
				t.Fatalf("a write of node %d keeps the bytes of removed fields", id)
			}
			want := map[uint64]string{1: "v0.0.643", 2: "v0.0.643", 4: "v0.0.642"}[id]
			switch {
			case !memberStatus(n.Status):
				if n.Software.Present {
					t.Fatalf("node %d states software while %v", id, n.Status)
				}
			case !n.Software.Present || n.Software.Value.Agent.Version != want || n.Software.Value.Net.Version != want || n.Software.Value.Agent.Sha256.Present:
				t.Fatalf("node %d states the software %+v while %v, want %s for both with no hash", id, n.Software, n.Status, want)
			}
		}
	}
	if last := nodes[3][len(nodes[3])-1].Value.Node; last.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED {
		t.Fatalf("the expired request of node 3 is %v, want cancelled", last.Status)
	}
	for id, writes := range mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS) {
		for _, e := range writes {
			if len(e.Value.NodeObservedStatus.UnknownFields()) != 0 {
				t.Fatalf("a status of node %d keeps the version of its agent or the versions of its runtimes", id)
			}
		}
	}
	if st, err := q.LatestNodeObservedStatus(ctx, 2); err != nil || !st.IsConnected || st.RemoteAddress != "192.0.2.10" {
		t.Fatalf("the status the primary observed of node 2 = %+v, %v, want it connected from 192.0.2.10", st, err)
	}
	if n, err := q.CountNodeObservedStatusHistory(ctx, 2); err != nil || n == 0 {
		t.Fatalf("the history of the statuses of node 2 holds %d, %v, want every status it had", n, err)
	}
	if versions, err := q.NodeReportedStatusVersions(ctx); err != nil || len(versions) != 0 {
		t.Fatalf("a converted cluster holds the reported statuses %v, %v, want none", versions, err)
	}
	var old int
	if err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%node_status%'`).Scan(&old); err != nil || old != 0 {
		t.Fatalf("%d tables of the node statuses of format 6 are left, %v", old, err)
	}
	for _, writes := range mutationsOfForTest(t, q, apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG) {
		for _, e := range writes {
			if len(e.Value.SystemConfig.Settings.Cluster.UnknownFields()) != 0 {
				t.Fatal("the settings keep the address of the enrolment listener")
			}
		}
	}

	if row, err := q.GetNodeRowByID(ctx, 2); err != nil || !row.Event.Value.Software.Present {
		t.Fatalf("the table of nodes holds %+v, %v, want worker-a with its software", row, err)
	}
	if next, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT); err != nil || next != 8 {
		t.Fatalf("the next deployment is %d, %v, want 8", next, err)
	}
	tables := dumpTablesForTest(t, dbPath, entityTablesForTest)
	log := dumpTablesForTest(t, dbPath, logTablesForTest)
	q.Close()

	again := Open(dbPath)
	defer again.Close()
	if differ := differingTablesForTest(log, dumpTablesForTest(t, dbPath, logTablesForTest)); len(differ) != 0 {
		t.Fatalf("a second open changed the log in %v", differ)
	}
	rebuildForTest(t, again)
	if differ := differingTablesForTest(tables, dumpTablesForTest(t, dbPath, entityTablesForTest)); len(differ) != 0 {
		t.Fatalf("a rebuild from the log gives other rows in %v", differ)
	}
}

func keysForTest[V any](m map[uint64]V) []uint64 {
	out := make([]uint64, 0, len(m))
	for id := range m {
		out = append(out, id)
	}
	return out
}

func containsForTest(ids []uint64, id uint64) bool {
	for _, v := range ids {
		if v == id {
			return true
		}
	}
	return false
}

func TestTheConversionToFormat7RefusesALogItCannotConvert(t *testing.T) {
	for _, c := range []struct {
		name   string
		tamper func(t *testing.T, dbPath string)
		want   string
	}{
		{"deployment 1 is a deployment of a user", func(t *testing.T, dbPath string) {
			tamperForTest(t, dbPath, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, 1, func(e *apigen.CoreEntity) {
				e.Value.Deployment.SpaceID, e.Value.Deployment.Name = 1, "mine"
			})
		}, "deployment 1 is no system deployment"},
		{"a grant names system deployments alone", func(t *testing.T, dbPath string) {
			tamperForTest(t, dbPath, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, 1, func(e *apigen.CoreEntity) {
				sel := &e.Value.AuthzGrant.Grant.Value.Rule.Selector.EntityRefs.ExactEntityRefs.Value
				sel.Values = sel.Values[:1]
			})
		}, "name system deployments alone"},
		{"a block holds events of different times", func(t *testing.T, dbPath string) {
			execForTest(t, dbPath, `UPDATE core_write_events SET time = time + 1 WHERE write_seq = (SELECT MAX(write_seq) FROM core_write_events WHERE block_seq = 3)`)
		}, "block 3 holds events of different times"},
		{"a table differs from the log", func(t *testing.T, dbPath string) {
			execForTest(t, dbPath, `UPDATE nodes SET name = 'renamed' WHERE id = 2`)
		}, "table nodes: 2 rows differ"},
	} {
		t.Run(c.name, func(t *testing.T) {
			dbPath := format6ForTest(t)
			c.tamper(t, dbPath)
			log := dumpTablesForTest(t, dbPath, logTablesForTest)
			if refusal := openRefusedForTest(t, dbPath); !strings.Contains(refusal, c.want) || !strings.Contains(refusal, "left at format 6") {
				t.Fatalf("the open = %q, want a refusal that names %q", refusal, c.want)
			}
			if got := formatOfForTest(t, dbPath); got != 6 {
				t.Fatalf("format %d after a refusal, want 6", got)
			}
			if differ := differingTablesForTest(log, dumpTablesForTest(t, dbPath, logTablesForTest)); len(differ) != 0 {
				t.Fatalf("a refused conversion changed the log in %v", differ)
			}
		})
	}
}

// The log of a cluster holds settings from before a setting existed, which
// the validation of this release refuses. The conversion states such a
// payload again without validating it.
func TestTheConversionToFormat7RestatesAPayloadTheValidationRefuses(t *testing.T) {
	e := &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{SystemConfig: &apigen.SystemConfig{}}}
	if _, err := e.EncodeChecked(); err == nil {
		t.Fatal("settings that state no setting are valid, so this test states nothing")
	}
	p := &format7Plan{}
	p.rewrite(apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, &storedRow{writeSeq: 2, id: 1, payload: []byte{0}}, e)
	if len(p.rewrites) != 1 || p.rewrites[0].writeSeq != 2 || p.rewrites[0].stream != StreamCore {
		t.Fatalf("the plan holds the rewrites %+v, want the one of event 2", p.rewrites)
	}
}
