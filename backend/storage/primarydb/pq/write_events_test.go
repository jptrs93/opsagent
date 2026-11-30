package pq

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func commitForTest(t *testing.T, q *Queries, seq, now, actor int64, ms ...apigen.CoreMutation) {
	t.Helper()
	ctx := context.Background()
	u := &apigen.CoreWriteUpdate{Seq: seq, Time: now, Actor: actor, Mutations: ms}
	if err := q.Tx(ctx, func(tx *Queries) error {
		if err := tx.reduceUpdate(ctx, u, 0, nil); err != nil {
			return err
		}
		if err := tx.InsertWriteEvent(ctx, u); err != nil {
			return err
		}
		return tx.SetGlobalSeq(ctx, seq)
	}); err != nil {
		t.Fatal(err)
	}
}

func TestRebuildKeepsTheCountersTheLogCarries(t *testing.T) {
	ctx := context.Background()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	q := Open(dbPath)
	defer q.Close()
	d := &apigen.Deployment{SpaceID: 1, Name: "app", Spec: testSpec(), Scheduling: apigen.DedicatedScheduling(true, 1)}
	entity := entityOf(apigen.CoreEntityValueOneof{Deployment: d})
	payload := entity.Encode()
	const typ = int64(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
	for _, row := range []struct {
		seq, op, version, spec int64
	}{{1, 1, 7, 3}, {2, 2, 8, 4}} {
		if _, err := q.db.ExecContext(ctx, `INSERT INTO write_events (seq, time, actor) VALUES (?, ?, 0)`, row.seq, row.seq*1000); err != nil {
			t.Fatal(err)
		}
		if _, err := q.db.ExecContext(ctx, `INSERT INTO write_event_mutations (seq, idx, entity_type, entity_id, op, payload, version, spec_version) VALUES (?, 0, ?, 5, ?, ?, ?, ?)`,
			row.seq, typ, row.op, payload, row.version, row.spec); err != nil {
			t.Fatal(err)
		}
	}
	if err := q.SetGlobalSeq(ctx, 2); err != nil {
		t.Fatal(err)
	}
	if err := q.Tx(ctx, func(tx *Queries) error { return tx.RebuildFromLog(ctx) }); err != nil {
		t.Fatal(err)
	}
	var version, spec int64
	if err := q.db.QueryRowContext(ctx, `SELECT version, spec_version FROM deployments WHERE id = 5`).Scan(&version, &spec); err != nil {
		t.Fatal(err)
	}
	if version != 8 || spec != 4 {
		t.Fatalf("rebuilt deployment 5 as version %d spec %d, the log carries 8 and 4", version, spec)
	}
	var versions int64
	if err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM deployment_versions`).Scan(&versions); err != nil {
		t.Fatal(err)
	}
	if versions != 1 {
		t.Fatalf("deployment_versions after the rebuild: %d rows", versions)
	}
	next := &apigen.DeploymentRecord{Deployment: *d, Meta: apigen.EntityMeta{Version: 9}}
	next.Deployment.ID = 5
	commitForTest(t, q, 3, 3000, 0, DeploymentMutation(next).Wire())
	var logged, loggedSpec *int64
	if err := q.db.QueryRowContext(ctx, `SELECT version, spec_version FROM write_event_mutations WHERE seq = 3`).Scan(&logged, &loggedSpec); err != nil {
		t.Fatal(err)
	}
	if logged != nil || loggedSpec != nil {
		t.Fatalf("a new write logged counters: %v %v", logged, loggedSpec)
	}
}

func TestOpenRefusesADatabaseWithoutTheDataModelFormat(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	db := sqlitedb.MustOpenWriter(dbPath)
	if _, err := db.Exec(`CREATE TABLE write_event_mutations (seq INTEGER PRIMARY KEY)`); err != nil {
		t.Fatal(err)
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	defer func() {
		r := recover()
		if r == nil {
			t.Fatal("Open accepted a database without a format_version row")
		}
		if msg, _ := r.(string); !strings.Contains(msg, "v0.0.616") {
			t.Fatalf("refusal does not name the release to step through: %v", r)
		}
	}()
	Open(dbPath).Close()
}

func TestOpenRefusesADatabaseFromANewerRelease(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	Open(dbPath).Close()
	db := sqlitedb.MustOpenWriter(dbPath)
	if _, err := db.Exec(`UPDATE format_version SET version = ?`, DataModelFormatVersion+1); err != nil {
		t.Fatal(err)
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	defer func() {
		r := recover()
		if msg, _ := r.(string); r == nil || !strings.Contains(msg, "newer release") {
			t.Fatalf("Open accepted a newer format: %v", r)
		}
	}()
	Open(dbPath).Close()
}

func plainValueForTest(space uint64, key, value string) apigen.PlainValue {
	return apigen.PlainValue{SpaceID: space, Fs: apigen.PlainValueFs{Key: key}, Value: value}
}

func seedCloneForTest(t *testing.T, q *Queries) (source, clone uint64) {
	t.Helper()
	source, clone = 1, 2
	team := apigen.Space{ID: 2, Name: "team"}
	commitForTest(t, q, 1, 1000, 7,
		SpaceMutation(EventMeta{EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}, team).Wire(),
		PlainValueMutation(EventMeta{EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}, source, plainValueForTest(1, "level", "one")).Wire())
	commitForTest(t, q, 2, 2000, 7,
		CloneMutation(PlainValueMutation(EventMeta{}, clone, plainValueForTest(team.ID, "level", "one")), source).Wire(),
		DeleteMutation(EventMeta{}, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, source).Wire())
	return source, clone
}

func TestCloneIsStoredAndDecodedWithItsSource(t *testing.T) {
	ctx := context.Background()
	q := Open(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	source, clone := seedCloneForTest(t, q)
	const typ = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE

	rows, err := q.db.QueryContext(ctx, `SELECT seq, entity_id, op, source_id FROM write_event_mutations WHERE entity_type = ? ORDER BY seq, idx`, int64(typ))
	if err != nil {
		t.Fatal(err)
	}
	type stored struct {
		seq, id, op int64
		source      sql.NullInt64
	}
	var got []stored
	for rows.Next() {
		var r stored
		if err := rows.Scan(&r.seq, &r.id, &r.op, &r.source); err != nil {
			t.Fatal(err)
		}
		got = append(got, r)
	}
	rows.Close()
	want := []stored{
		{1, int64(source), 1, sql.NullInt64{}},
		{2, int64(clone), 1, sql.NullInt64{Int64: int64(source), Valid: true}},
		{2, int64(source), 3, sql.NullInt64{}},
	}
	if len(got) != len(want) {
		t.Fatalf("stored rows = %+v, want %+v", got, want)
	}
	for i := range want {
		if got[i] != want[i] {
			t.Fatalf("stored row %d = %+v, want %+v", i, got[i], want[i])
		}
	}

	events, err := q.WriteEventsInRange(ctx, 0, 2)
	if err != nil {
		t.Fatal(err)
	}
	if len(events) != 2 || len(events[0].Mutations) != 2 || len(events[1].Mutations) != 2 {
		t.Fatalf("replayed events = %+v", events)
	}
	if created := &events[0].Mutations[1]; created.Value.Create == nil || created.Value.Clone != nil {
		t.Fatalf("a create replays as %+v", created)
	} else if _, ok := created.SourceID(); ok {
		t.Fatal("a create replays with a source")
	}
	cloned := &events[1].Mutations[0]
	if id, ok := cloned.SourceID(); cloned.Value.Clone == nil || !ok || id != source {
		t.Fatalf("the clone replays as %+v", cloned)
	}
	if cloned.Kind() != apigen.AuthzVerb_AUTHZ_VERB_CREATE || cloned.Type() != typ || cloned.EntityID() != clone || cloned.Meta() != nil {
		t.Fatalf("the clone replays with the wrong envelope: %+v", cloned)
	}
	if value := cloned.Entity().Value.PlainValue; value == nil || value.ID != clone || value.SpaceID != 2 || value.Value != "one" {
		t.Fatalf("the clone replays with the wrong payload: %+v", value)
	}
	if deleted := &events[1].Mutations[1]; deleted.Value.Delete == nil || deleted.EntityID() != source {
		t.Fatalf("the delete of the source replays as %+v", deleted)
	}

	latest, err := q.LatestMutation(ctx, typ, clone)
	if err != nil {
		t.Fatal(err)
	}
	if id, ok := latest.SourceID(); !ok || id != source || latest.Value.Clone == nil {
		t.Fatalf("the newest mutation of the clone = %+v", latest)
	}
	if latest, err := q.LatestMutation(ctx, typ, source); err != nil || latest.Value.Delete == nil {
		t.Fatalf("the newest mutation of the source = %+v, %v", latest, err)
	}

	if row, err := q.GetPlainValueRowByID(ctx, clone); err != nil || row.SpaceID != 2 || row.ValueVersion != 1 {
		t.Fatalf("the clone has row %+v, %v", row, err)
	}
	if _, err := q.GetPlainValueRowByID(ctx, source); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("the source still has a row: %v", err)
	}
}

func TestCloneMutationBuildsACloneOfEveryMovableKind(t *testing.T) {
	record := &apigen.DeploymentRecord{Deployment: apigen.Deployment{ID: 9, SpaceID: 2, Name: "app", Spec: testSpec(), Scheduling: apigen.DedicatedScheduling(false, 1)}, Meta: apigen.EntityMeta{Version: 1, SpecVersion: 1}}
	update := apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	for name, create := range map[string]Mutation{
		"deployment":  DeploymentMutation(record),
		"secret":      SecretMutation(EventMeta{EventType: update}, 9, apigen.Secret{SpaceID: 2}),
		"plain value": PlainValueMutation(EventMeta{EventType: update}, 9, plainValueForTest(2, "k", "v")),
		"asset":       AssetMutation(EventMeta{EventType: update}, 9, apigen.Asset{SpaceID: 2}),
	} {
		if _, ok := create.SourceID(); ok {
			t.Fatalf("%s: a mutation that is not a clone names a source", name)
		}
		if wire := create.Wire(); wire.Value.Clone != nil {
			t.Fatalf("%s: a mutation that is not a clone is sent as one", name)
		}
		cloned := CloneMutation(create, 4)
		if id, ok := cloned.SourceID(); !ok || id != 4 || cloned.EventType != apigen.AuthzVerb_AUTHZ_VERB_CREATE {
			t.Fatalf("%s: CloneMutation = %+v", name, cloned)
		}
		wire := cloned.Wire()
		if id, ok := wire.SourceID(); wire.Value.Clone == nil || !ok || id != 4 {
			t.Fatalf("%s: the clone is sent as %+v", name, wire)
		}
		if wire.Kind() != apigen.AuthzVerb_AUTHZ_VERB_CREATE || wire.Type() != create.Type || wire.EntityID() != 9 || wire.Entity() == nil {
			t.Fatalf("%s: the clone lost its envelope: %+v", name, wire)
		}
		if !reflect.DeepEqual(*wire.Entity(), create.Entity) {
			t.Fatalf("%s: the payload of the clone differs from the create", name)
		}
	}
}

func TestAnUnknownStoredOpIsAnError(t *testing.T) {
	ctx := context.Background()
	level := entityOf(apigen.CoreEntityValueOneof{PlainValue: &apigen.PlainValue{SpaceID: 1, Fs: apigen.PlainValueFs{Key: "level"}, Value: "one"}})
	payload := level.Encode()
	const typ = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	for name, row := range map[string]struct {
		op     apigen.AuthzVerb
		source any
		want   string
	}{
		"an op of zero":           {apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, nil, "unknown op 0"},
		"an op the log never had": {apigen.AuthzVerb_AUTHZ_VERB_VIEW, nil, "unknown op 4"},
		"a source on an update":   {apigen.AuthzVerb_AUTHZ_VERB_UPDATE, 3, "names source 3"},
		"a source on a delete":    {apigen.AuthzVerb_AUTHZ_VERB_DELETE, 3, "names source 3"},
	} {
		q := Open(filepath.Join(t.TempDir(), "primary.db"))
		if _, err := q.db.ExecContext(ctx, `INSERT INTO write_events (seq, time, actor) VALUES (1, 1000, 0)`); err != nil {
			t.Fatal(err)
		}
		if _, err := q.db.ExecContext(ctx, `INSERT INTO write_event_mutations (seq, idx, entity_type, entity_id, op, payload, source_id) VALUES (1, 0, ?, 5, ?, ?, ?)`,
			int64(typ), int64(row.op), payload, row.source); err != nil {
			t.Fatal(err)
		}
		if err := q.SetGlobalSeq(ctx, 1); err != nil {
			t.Fatal(err)
		}
		if _, err := q.WriteEventsInRange(ctx, 0, 1); err == nil || !strings.Contains(err.Error(), row.want) {
			t.Fatalf("%s: the log reads as %v, want an error naming %q", name, err, row.want)
		}
		if m, err := q.LatestMutation(ctx, typ, 5); err == nil || !strings.Contains(err.Error(), row.want) {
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
	q := Open(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	const typ = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	entity := entityOf(apigen.CoreEntityValueOneof{PlainValue: &apigen.PlainValue{ID: 5, SpaceID: 1, Fs: apigen.PlainValueFs{Key: "level"}, Value: "one"}})
	for name, m := range map[string]apigen.CoreMutation{
		"no kind":                    {},
		"a clone of nothing":         apigen.CloneMutationOf(typ, 5, 0, entity),
		"a clone of the entity":      CloneMutation(PlainValueMutation(EventMeta{}, 5, *entity.Value.PlainValue), 5).Wire(),
		"a clone with a zero source": CloneMutation(PlainValueMutation(EventMeta{}, 5, *entity.Value.PlainValue), 0).Wire(),
	} {
		u := &apigen.CoreWriteUpdate{Seq: 1, Time: 1000, Mutations: []apigen.CoreMutation{m}}
		err := q.Tx(ctx, func(tx *Queries) error { return tx.reduceUpdate(ctx, u, 0, nil) })
		if err == nil {
			t.Fatalf("%s: the reducer accepted the mutation", name)
		}
		if _, err := q.GetPlainValueRowByID(ctx, 5); !errors.Is(err, sql.ErrNoRows) {
			t.Fatalf("%s: the row was materialised: %v", name, err)
		}
	}
	if (&apigen.CoreMutation{}).Kind() != apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED {
		t.Fatal("a mutation with no alternative has a kind")
	}
	u := &apigen.CoreWriteUpdate{Seq: 1, Time: 1000, Mutations: []apigen.CoreMutation{{}}}
	if err := q.Tx(ctx, func(tx *Queries) error { return tx.InsertWriteEvent(ctx, u) }); err == nil || !strings.Contains(err.Error(), "no kind") {
		t.Fatalf("the log accepted a mutation with no kind: %v", err)
	}
	if seq, err := q.LatestWriteEventSeq(ctx); err != nil || seq != 0 {
		t.Fatalf("the refused write left a log row: seq %d, %v", seq, err)
	}
}

func TestOpenAddsTheSourceColumnToADatabaseWithoutIt(t *testing.T) {
	ctx := context.Background()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	seeded := Open(dbPath)
	commitForTest(t, seeded, 1, 1000, 0, SpaceMutation(EventMeta{EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}, apigen.Space{ID: 2, Name: "team"}).Wire())
	seeded.Close()
	db := sqlitedb.MustOpenWriter(dbPath)
	if _, err := db.Exec(`ALTER TABLE write_event_mutations DROP COLUMN source_id`); err != nil {
		t.Fatal(err)
	}
	if _, err := db.Exec(`UPDATE format_version SET version = 3`); err != nil {
		t.Fatal(err)
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	for range 2 {
		q := Open(dbPath)
		var columns int
		if err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM pragma_table_info('write_event_mutations') WHERE name = 'source_id'`).Scan(&columns); err != nil {
			t.Fatal(err)
		}
		if columns != 1 {
			t.Fatalf("write_event_mutations has %d source_id columns after the open", columns)
		}
		events, err := q.WriteEventsInRange(ctx, 0, 1)
		if err != nil || len(events) != 1 || events[0].Mutations[0].Value.Create == nil {
			t.Fatalf("a row written before the column reads as %+v, %v", events, err)
		}
		if err := q.Tx(ctx, func(tx *Queries) error { return tx.RebuildFromLog(ctx) }); err != nil {
			t.Fatal(err)
		}
		q.Close()
	}
	q := Open(dbPath)
	defer q.Close()
	commitForTest(t, q, 2, 2000, 0, PlainValueMutation(EventMeta{EventType: apigen.AuthzVerb_AUTHZ_VERB_CREATE}, 1, plainValueForTest(1, "level", "one")).Wire())
	commitForTest(t, q, 3, 3000, 0,
		CloneMutation(PlainValueMutation(EventMeta{}, 2, plainValueForTest(2, "level", "one")), 1).Wire(),
		DeleteMutation(EventMeta{}, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, 1).Wire())
	if latest, err := q.LatestMutation(ctx, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, 2); err != nil || latest.Value.Clone == nil {
		t.Fatalf("a clone written after the open reads as %+v, %v", latest, err)
	}
}
