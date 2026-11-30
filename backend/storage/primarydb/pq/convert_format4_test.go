package pq

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"sort"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/apigen/apigentest"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

const (
	typeDeployment = int64(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT)
	typeInstance   = int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE)
	typeSecret     = int64(apigen.CoreEntityType_CORE_ENTITY_SECRET)
	typePlainValue = int64(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE)
	typeAsset      = int64(apigen.CoreEntityType_CORE_ENTITY_ASSET)
	typeSpace      = int64(apigen.CoreEntityType_CORE_ENTITY_SPACE)
	typeVaultDir   = int64(apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY)
	typeAssetDir   = int64(apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY)
)

func payloadOf(v apigen.CoreEntityValueOneof) []byte {
	e := entityOf(v)
	return e.Encode()
}

func spacePayload(id uint64, name string) []byte {
	return payloadOf(apigen.CoreEntityValueOneof{Space: &apigen.Space{ID: id, Name: name}})
}

func deploymentPayload(id, space uint64, name, version string, env map[string]apigen.EnvVar) []byte {
	spec := testSpec()
	spec.Container().Version = version
	spec.Container().Runtime.EnvVars = env
	return payloadOf(apigen.CoreEntityValueOneof{Deployment: &apigen.Deployment{ID: id, SpaceID: space, Name: name, Spec: spec, Scheduling: apigen.DedicatedScheduling(true, 1)}})
}

func addressEnv(deployment, space uint64) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{Address: &apigen.AddressEnv{DeploymentID: deployment, SpaceID: space}}}
}

func secretPayload(id, space, directory uint64, key string, ciphertext byte) []byte {
	return payloadOf(apigen.CoreEntityValueOneof{Secret: &apigen.Secret{ID: id, SpaceID: space, Fs: apigen.SecretFs{Key: key, DirectoryID: directoryRef(directory)},
		Sealed: apigen.Some(apigen.SealedSecret{SmkVersion: 1, Ciphertext: []byte{ciphertext}, Nonce: []byte{9}})}})
}

func plainValuePayload(id, space, directory uint64, key, value string) []byte {
	return payloadOf(apigen.CoreEntityValueOneof{PlainValue: &apigen.PlainValue{ID: id, SpaceID: space, Fs: apigen.PlainValueFs{Key: key, DirectoryID: directoryRef(directory)}, Value: value}})
}

func assetPayload(id, space, directory uint64, key string) []byte {
	return payloadOf(apigen.CoreEntityValueOneof{Asset: &apigen.Asset{ID: id, SpaceID: space, Fs: apigen.AssetFs{Key: key, DirectoryID: directoryRef(directory)},
		Sha256: bytes.Repeat([]byte{7}, 32), SizeBytes: 3, StorageKey: "k1"}})
}

func legacyInstancePayload(t *testing.T, id, deployment uint64, version uint32, state apigen.InstanceTarget, space uint64) []byte {
	t.Helper()
	payload := payloadOf(apigen.CoreEntityValueOneof{Instance: &apigen.Instance{ID: id, NodeID: 1, State: state, Deployment: apigen.DeploymentRef{DeploymentID: deployment, Version: version}}})
	out, _, err := rewriteWireAt(payload, []uint64{uint64(typeInstance)}, func(fields []wireField) ([]wireField, bool) {
		return setWireUint(fields, instanceSpaceField, space), true
	})
	if err != nil {
		t.Fatal(err)
	}
	return out
}

func format3Database(t *testing.T, events []legacyEvent) string {
	t.Helper()
	ctx := context.Background()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	q := Open(dbPath)
	for i, e := range events {
		seq := int64(i + 1)
		if _, err := q.db.ExecContext(ctx, `INSERT INTO write_events (seq, time, actor) VALUES (?, ?, ?)`, seq, 1000*seq, e.actor); err != nil {
			t.Fatal(err)
		}
		for idx, m := range e.mutations {
			if _, err := q.db.ExecContext(ctx, `INSERT INTO write_event_mutations (seq, idx, entity_type, entity_id, op, payload) VALUES (?, ?, ?, ?, ?, ?)`,
				seq, idx, m.entityType, m.entityID, int64(m.op), m.payload); err != nil {
				t.Fatal(err)
			}
		}
	}
	if err := q.SetGlobalSeq(ctx, int64(len(events))); err != nil {
		t.Fatal(err)
	}
	if err := q.Tx(ctx, func(tx *Queries) error { return tx.RebuildFromLog(ctx) }); err != nil {
		t.Fatal(err)
	}
	instances, err := q.ListRetainedInstances(ctx)
	if err != nil {
		t.Fatal(err)
	}
	spaces := map[uint64]uint64{}
	for _, inst := range instances {
		pinned, err := q.GetDeploymentVersion(ctx, inst.Value.Deployment.DeploymentID, inst.Value.Deployment.Version)
		if err != nil {
			t.Fatal(err)
		}
		spaces[inst.InstanceID] = pinned.Deployment.SpaceID
	}
	q.Close()
	db := sqlitedb.MustOpenWriter(dbPath)
	defer db.Close()
	if _, err := db.Exec(`ALTER TABLE scheduled_instances ADD COLUMN space_id INTEGER NOT NULL DEFAULT 0;
ALTER TABLE write_event_mutations DROP COLUMN source_id;
ALTER TABLE write_event_mutations ADD COLUMN spec_version INTEGER;
ALTER TABLE deployments ADD COLUMN spec_version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE deployment_versions ADD COLUMN spec_version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE scheduled_instance_status ADD COLUMN preparer_spec_version INTEGER;
ALTER TABLE scheduled_instance_status ADD COLUMN runner_spec_version INTEGER;
UPDATE scheduled_instance_status SET preparer_spec_version = 1 WHERE preparer_artifact IS NOT NULL;
UPDATE scheduled_instance_status SET runner_spec_version = 1 WHERE runner_status IS NOT NULL;
UPDATE format_version SET version = 3;`); err != nil {
		t.Fatal(err)
	}
	for id, space := range spaces {
		if _, err := db.Exec(`UPDATE scheduled_instances SET space_id = ? WHERE id = ?`, space, id); err != nil {
			t.Fatal(err)
		}
	}
	return dbPath
}

func dumpTablesForTest(t *testing.T, dbPath string, tables []string, skip map[string]bool) map[string][]string {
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
				if skip[table+"."+cols[i]] {
					continue
				}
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

type loggedRow struct {
	seq, idx   int64
	entityType int64
	entityID   uint64
	op         int64
	payload    []byte
}

func logRowsForTest(t *testing.T, dbPath string) []loggedRow {
	t.Helper()
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	rs, err := db.Query(`SELECT seq, idx, entity_type, entity_id, op, payload FROM write_event_mutations ORDER BY seq, idx`)
	if err != nil {
		t.Fatal(err)
	}
	defer rs.Close()
	var out []loggedRow
	for rs.Next() {
		var r loggedRow
		if err := rs.Scan(&r.seq, &r.idx, &r.entityType, &r.entityID, &r.op, &r.payload); err != nil {
			t.Fatal(err)
		}
		out = append(out, r)
	}
	return out
}

func storedFormatForTest(t *testing.T, dbPath string) int64 {
	t.Helper()
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	return storedDataModelFormat(db)
}

func columnCountForTest(t *testing.T, dbPath, table, column string) int {
	t.Helper()
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	var n int
	if err := db.QueryRow(`SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?`, table, column).Scan(&n); err != nil {
		t.Fatal(err)
	}
	return n
}

func openPanicForTest(dbPath string) (message string) {
	defer func() {
		if r := recover(); r != nil {
			message = fmt.Sprint(r)
		}
	}()
	Open(dbPath).Close()
	return ""
}

func movedHistoryForTest(t *testing.T) []legacyEvent {
	const create, update, del = apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, apigen.AuthzVerb_AUTHZ_VERB_DELETE
	const serving, final = apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
	clientEnv := map[string]apigen.EnvVar{"WEB": addressEnv(1, 2), "GHOST": addressEnv(99, 7), "SYSTEM": addressEnv(3, 0)}
	return []legacyEvent{
		{mutations: []legacyMutation{{typeSpace, 2, create, spacePayload(2, "team-a")}, {typeSpace, 3, create, spacePayload(3, "team-b")}}},
		{actor: 5, mutations: []legacyMutation{
			{typeVaultDir, 1, create, payloadOf(apigen.CoreEntityValueOneof{VaultDirectory: &apigen.VaultDirectory{ID: 1, SpaceID: 2, Key: "app"}})},
			{typeAssetDir, 1, create, payloadOf(apigen.CoreEntityValueOneof{AssetDirectory: &apigen.AssetDirectory{ID: 1, SpaceID: 2, Key: "files"}})},
		}},
		{actor: 5, mutations: []legacyMutation{
			{typeDeployment, 1, create, deploymentPayload(1, 2, "web", "v1", nil)},
			{typeDeployment, 2, create, deploymentPayload(2, 2, "client", "v1", clientEnv)},
			{typeDeployment, 3, create, deploymentPayload(3, 0, "system", "v1", nil)},
			{typeDeployment, 4, create, deploymentPayload(4, 2, "retired", "v1", nil)},
		}},
		{actor: 5, mutations: []legacyMutation{
			{typeSecret, 1, create, secretPayload(1, 2, 1, "token", 1)},
			{typePlainValue, 1, create, plainValuePayload(1, 2, 1, "level", "one")},
			{typePlainValue, 2, create, plainValuePayload(2, 2, 0, "static", "kept")},
			{typeAsset, 1, create, assetPayload(1, 2, 1, "bundle")},
			{typeSecret, 2, create, secretPayload(2, 2, 1, "doomed", 2)},
		}},
		{mutations: []legacyMutation{
			{typeInstance, 1, create, legacyInstancePayload(t, 1, 1, 1, serving, 2)},
			{typeInstance, 2, create, legacyInstancePayload(t, 2, 2, 1, serving, 2)},
		}},
		{actor: 5, mutations: []legacyMutation{{typeSecret, 1, update, secretPayload(1, 2, 1, "token", 3)}}},
		{actor: 5, mutations: []legacyMutation{{typeDeployment, 1, update, deploymentPayload(1, 3, "web", "v1", nil)}}},
		{mutations: []legacyMutation{
			{typeInstance, 1, update, legacyInstancePayload(t, 1, 1, 1, final, 2)},
			{typeInstance, 3, create, legacyInstancePayload(t, 3, 1, 2, serving, 3)},
		}},
		{actor: 6, mutations: []legacyMutation{
			{typeSecret, 1, update, secretPayload(1, 3, 0, "token", 3)},
			{typePlainValue, 1, update, plainValuePayload(1, 3, 0, "level", "one")},
			{typeAsset, 1, update, assetPayload(1, 3, 0, "bundle")},
			{typeSecret, 2, update, secretPayload(2, 3, 0, "doomed", 2)},
			{typeDeployment, 4, update, deploymentPayload(4, 3, "retired", "v1", nil)},
		}},
		{actor: 6, mutations: []legacyMutation{{typeSecret, 2, del, nil}, {typeDeployment, 4, del, nil}}},
	}
}

func TestFormat4ConversionGivesEveryObjectItsFinalSpace(t *testing.T) {
	ctx := context.Background()
	dbPath := format3Database(t, movedHistoryForTest(t))
	skip := map[string]bool{"scheduled_instances.space_id": true, "deployment_versions.value": true}
	tables := append([]string{"entity_ids"}, materialisedTables...)
	before := dumpTablesForTest(t, dbPath, tables, skip)
	loggedBefore := logRowsForTest(t, dbPath)
	for _, table := range []string{"deployments", "deployment_versions", "scheduled_instances", "secrets", "configs", "assets", "value_keys", "asset_keys"} {
		if len(before[table]) == 0 {
			t.Fatalf("the fixture left %s empty", table)
		}
	}

	q := Open(dbPath)
	if got := storedDataModelFormat(q.sqlDB()); got != 4 || DataModelFormatVersion != 4 {
		t.Fatalf("format after the open: %d", got)
	}
	if got := storedFormatForTest(t, dbPath+preFormat4Suffix); got != 3 {
		t.Fatalf("the copy beside the database is at format %d, want the format 3 database", got)
	}
	if _, err := os.Stat(dbPath + preFormat4Suffix + ".partial"); err == nil {
		t.Fatal("the partial copy was left behind")
	}
	if n := columnCountForTest(t, dbPath, "scheduled_instances", "space_id"); n != 0 {
		t.Fatal("scheduled_instances kept its space_id column")
	}
	if n := columnCountForTest(t, dbPath, "write_event_mutations", "source_id"); n != 1 {
		t.Fatalf("write_event_mutations has %d source_id columns", n)
	}
	after := dumpTablesForTest(t, dbPath, tables, skip)
	for _, table := range []string{"deployments", "deployment_versions"} {
		for i, row := range before[table] {
			before[table][i] = strings.Replace(row, " spec_version=1", "", 1)
		}
	}
	for _, table := range tables {
		if !reflect.DeepEqual(before[table], after[table]) {
			t.Fatalf("%s differs after the conversion\nbefore:\n%s\nafter:\n%s", table, strings.Join(before[table], "\n"), strings.Join(after[table], "\n"))
		}
	}

	finals := map[[2]int64]uint64{
		{typeDeployment, 1}: 3, {typeDeployment, 2}: 2, {typeDeployment, 3}: 0, {typeDeployment, 4}: 3,
		{typeSecret, 1}: 3, {typeSecret, 2}: 3, {typePlainValue, 1}: 3, {typePlainValue, 2}: 2, {typeAsset, 1}: 3,
	}
	logged := logRowsForTest(t, dbPath)
	if len(logged) != len(loggedBefore) {
		t.Fatalf("the log has %d rows, had %d", len(logged), len(loggedBefore))
	}
	seen := map[[2]int64]int{}
	for i, row := range logged {
		was := loggedBefore[i]
		if row.seq != was.seq || row.idx != was.idx || row.entityType != was.entityType || row.entityID != was.entityID || row.op != was.op {
			t.Fatalf("log row %d changed identity: %+v, was %+v", i, row, was)
		}
		if row.payload == nil {
			if was.payload != nil {
				t.Fatalf("seq %d idx %d lost its payload", row.seq, row.idx)
			}
			continue
		}
		entity, err := apigen.DecodeCoreEntity(row.payload)
		if err != nil {
			t.Fatal(err)
		}
		key := [2]int64{row.entityType, int64(row.entityID)}
		switch row.entityType {
		case typeDeployment, typeSecret, typePlainValue, typeAsset:
			space, _ := spaceOfConverted(apigen.CoreEntityType(row.entityType), entity)
			want, known := finals[key]
			if !known || space != want {
				t.Fatalf("seq %d: %s %d is logged in space %d, want %d", row.seq, format4Kinds[apigen.CoreEntityType(row.entityType)], row.entityID, space, want)
			}
			seen[key]++
			if inFinalSpace := wireSpaceForTest(t, was) == want; row.entityType != typeDeployment && inFinalSpace != bytes.Equal(was.payload, row.payload) {
				t.Fatalf("seq %d idx %d: a payload already in its final space was rewritten, or one in another space was not", row.seq, row.idx)
			}
		case typeInstance:
			inner, _, _ := wireMessage(row.payload, uint64(typeInstance))
			fields, err := parseWire(inner)
			if err != nil {
				t.Fatal(err)
			}
			for _, f := range fields {
				if f.num == instanceSpaceField {
					t.Fatalf("seq %d: instance %d still carries field 5", row.seq, row.entityID)
				}
			}
			if len(entity.Value.Instance.UnknownFields()) != 0 || len(row.payload) >= len(was.payload) {
				t.Fatalf("seq %d: instance %d payload was not stripped", row.seq, row.entityID)
			}
			seen[key]++
		default:
			if !bytes.Equal(row.payload, was.payload) {
				t.Fatalf("seq %d idx %d: a payload of type %d changed", row.seq, row.idx, row.entityType)
			}
		}
	}
	for key, n := range map[[2]int64]int{{typeDeployment, 1}: 2, {typeDeployment, 4}: 2, {typeSecret, 1}: 3, {typeSecret, 2}: 2, {typePlainValue, 1}: 2, {typeAsset, 1}: 2, {typeInstance, 1}: 2} {
		if seen[key] != n {
			t.Fatalf("entity %v has %d logged payloads, want %d", key, seen[key], n)
		}
	}
	unchanged := map[[2]int64]bool{{typePlainValue, 2}: true, {typeDeployment, 3}: true}
	for i, row := range logged {
		if unchanged[[2]int64{row.entityType, int64(row.entityID)}] && !bytes.Equal(row.payload, loggedBefore[i].payload) {
			t.Fatalf("seq %d: the payload of an object that never moved changed", row.seq)
		}
	}

	history, err := q.ListDeploymentHistory(ctx, 2)
	if err != nil || len(history) != 1 {
		t.Fatalf("client history: %+v, %v", history, err)
	}
	env := history[0].Deployment.Spec.Container().Runtime.EnvVars
	if a := env["WEB"].Value.Address; a.DeploymentID != 1 || a.SpaceID != 3 {
		t.Fatalf("the address of the moved deployment: %+v", a)
	}
	if a := env["GHOST"].Value.Address; a.DeploymentID != 99 || a.SpaceID != 7 {
		t.Fatalf("the address of a deployment the log never held: %+v", a)
	}
	if a := env["SYSTEM"].Value.Address; a.DeploymentID != 3 || a.SpaceID != 0 {
		t.Fatalf("the address of a deployment in space 0: %+v", a)
	}
	pinned, err := q.GetDeploymentVersion(ctx, 2, 1)
	if err != nil || pinned.Deployment.Spec.Container().Runtime.EnvVars["WEB"].Value.Address.SpaceID != 3 {
		t.Fatalf("the pinned version row of the client: %+v, %v", pinned, err)
	}
	states, err := q.ListLiveInstanceStates(ctx)
	if err != nil || len(states) != 2 {
		t.Fatalf("live instances: %d, %v", len(states), err)
	}
	for _, st := range states {
		if want := finals[[2]int64{typeDeployment, int64(st.Instance.Deployment.DeploymentID)}]; st.Config.Deployment.SpaceID != want {
			t.Fatalf("instance %d reads space %d from its pinned version, want %d", st.Instance.ID, st.Config.Deployment.SpaceID, want)
		}
	}

	if err := q.Tx(ctx, func(tx *Queries) error { return tx.RebuildFromLog(ctx) }); err != nil {
		t.Fatal(err)
	}
	all := map[string]bool{}
	rebuilt := dumpTablesForTest(t, dbPath, tables, all)
	q.Close()
	copyBefore, err := os.ReadFile(dbPath + preFormat4Suffix)
	if err != nil {
		t.Fatal(err)
	}
	Open(dbPath).Close()
	if got := storedFormatForTest(t, dbPath); got != 4 {
		t.Fatalf("format after the second open: %d", got)
	}
	if reopened := dumpTablesForTest(t, dbPath, tables, all); !reflect.DeepEqual(rebuilt, reopened) {
		t.Fatal("the tables changed on the second open or differ from a rebuild of the converted log")
	}
	if !reflect.DeepEqual(logged, logRowsForTest(t, dbPath)) {
		t.Fatal("the log changed on the second open")
	}
	copyAfter, err := os.ReadFile(dbPath + preFormat4Suffix)
	if err != nil || !bytes.Equal(copyBefore, copyAfter) {
		t.Fatalf("the copy changed on the second open: %v", err)
	}
}

func wireSpaceForTest(t *testing.T, row loggedRow) uint64 {
	t.Helper()
	inner, _, err := wireMessage(row.payload, uint64(row.entityType))
	if err != nil {
		t.Fatal(err)
	}
	fields, err := parseWire(inner)
	if err != nil {
		t.Fatal(err)
	}
	return wireUint(fields, spaceField)
}

func TestFormat4ConversionCountsWhatItRewrites(t *testing.T) {
	dbPath := format3Database(t, movedHistoryForTest(t))
	db := sqlitedb.MustOpenWriter(dbPath)
	defer db.Close()
	c, err := runFormat4Conversion(context.Background(), db, dbPath)
	if err != nil {
		t.Fatal(err)
	}
	moved := map[apigen.CoreEntityType]int{
		apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT: 2, apigen.CoreEntityType_CORE_ENTITY_SECRET: 2,
		apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE: 1, apigen.CoreEntityType_CORE_ENTITY_ASSET: 1,
	}
	if !reflect.DeepEqual(c.movedKinds, moved) || c.rewritten != 8 || c.addresses != 1 || c.stripped != 4 {
		t.Fatalf("moved %v, payloads rewritten %d, address references %d, instance payloads stripped %d", c.movedKinds, c.rewritten, c.addresses, c.stripped)
	}
}

func TestFormat4ConversionStopsOnARootKeyCollision(t *testing.T) {
	const create, update, del = apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, apigen.AuthzVerb_AUTHZ_VERB_DELETE
	dbPath := format3Database(t, []legacyEvent{
		{mutations: []legacyMutation{{typeSpace, 2, create, spacePayload(2, "team-a")}, {typeSpace, 3, create, spacePayload(3, "team-b")}}},
		{actor: 5, mutations: []legacyMutation{{typeSecret, 1, create, secretPayload(1, 2, 0, "token", 1)}}},
		{actor: 5, mutations: []legacyMutation{{typePlainValue, 4, create, plainValuePayload(4, 3, 0, "token", "old")}}},
		{actor: 5, mutations: []legacyMutation{{typePlainValue, 4, del, nil}}},
		{actor: 5, mutations: []legacyMutation{{typeSecret, 1, update, secretPayload(1, 3, 0, "token", 1)}}},
		{mutations: []legacyMutation{{typeInstance, 1, create, legacyInstancePayload(t, 1, 9, 1, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED, 2)}}},
	})
	all := map[string]bool{}
	tables := append([]string{"entity_ids", "format_version", "write_events", "write_event_mutations"}, materialisedTables...)
	before := dumpTablesForTest(t, dbPath, tables, all)
	for range 2 {
		message := openPanicForTest(dbPath)
		for _, want := range []string{"format 4 conversion", "left at format 3", "key collision at seq 3", "plain value 4", "secret 1", `"token"`, "root of space 3"} {
			if !strings.Contains(message, want) {
				t.Fatalf("the open stopped with %q, which does not say %q", message, want)
			}
		}
		if got := storedFormatForTest(t, dbPath); got != 3 {
			t.Fatalf("format after the stopped conversion: %d", got)
		}
		if after := dumpTablesForTest(t, dbPath, tables, all); !reflect.DeepEqual(before, after) {
			t.Fatal("the stopped conversion changed a table")
		}
		if n := columnCountForTest(t, dbPath, "scheduled_instances", "space_id"); n != 1 {
			t.Fatal("the stopped conversion dropped the space column of scheduled_instances")
		}
		if n := columnCountForTest(t, dbPath, "write_event_mutations", "source_id"); n != 0 {
			t.Fatal("the stopped conversion added the source_id column")
		}
		if got := storedFormatForTest(t, dbPath+preFormat4Suffix); got != 3 {
			t.Fatalf("the copy beside the database is at format %d", got)
		}
	}
}

func TestFormat4ConversionStopsWhenTheRebuildDiffersFromTheTables(t *testing.T) {
	const create = apigen.AuthzVerb_AUTHZ_VERB_CREATE
	dbPath := format3Database(t, []legacyEvent{
		{mutations: []legacyMutation{{typeSpace, 2, create, spacePayload(2, "team-a")}}},
		{actor: 5, mutations: []legacyMutation{{typePlainValue, 1, create, plainValuePayload(1, 2, 0, "level", "one")}}},
	})
	db := sqlitedb.MustOpenWriter(dbPath)
	if _, err := db.Exec(`UPDATE configs SET author = 77 WHERE id = 1`); err != nil {
		t.Fatal(err)
	}
	db.Close()
	message := openPanicForTest(dbPath)
	for _, want := range []string{"format 4 conversion", "left at format 3", "check", "configs (id=1) differs"} {
		if !strings.Contains(message, want) {
			t.Fatalf("the open stopped with %q, which does not say %q", message, want)
		}
	}
	if got := storedFormatForTest(t, dbPath); got != 3 {
		t.Fatalf("format after the stopped conversion: %d", got)
	}
}

func TestAFormat2DatabaseOpensThroughBothConversions(t *testing.T) {
	ctx := context.Background()
	const create, update = apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	dbPath := format3Database(t, []legacyEvent{
		{mutations: []legacyMutation{{typeSpace, 2, create, spacePayload(2, "team-a")}, {typeSpace, 3, create, spacePayload(3, "team-b")}}},
		{actor: 5, mutations: []legacyMutation{{typeSecret, 1, create, secretPayload(1, 2, 0, "token", 1)}}},
		{actor: 5, mutations: []legacyMutation{{typeSecret, 1, update, secretPayload(1, 3, 0, "token", 1)}}},
	})
	db := sqlitedb.MustOpenWriter(dbPath)
	if _, err := db.Exec(format2AuthzTables); err != nil {
		t.Fatal(err)
	}
	rule := testAllowRule(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE).Encode()
	for i, m := range []legacyMutation{
		{14, 1, create, legacyRulePayload(1, "all_nodes", rule)},
		{13, 1, create, legacyGrantPayload(1, 7, wireOf(wireBytes(1, rule)))},
	} {
		seq := int64(4 + i)
		if _, err := db.Exec(`INSERT INTO write_events (seq, time, actor) VALUES (?, ?, 5)`, seq, 1000*seq); err != nil {
			t.Fatal(err)
		}
		if _, err := db.Exec(`INSERT INTO write_event_mutations (seq, idx, entity_type, entity_id, op, payload) VALUES (?, 0, ?, ?, ?, ?)`, seq, m.entityType, m.entityID, int64(m.op), m.payload); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := db.Exec(`UPDATE global_seq SET value = 5 WHERE id = 1;
INSERT INTO entity_ids (entity_type, next) VALUES (13, 2), (14, 2) ON CONFLICT (entity_type) DO UPDATE SET next = excluded.next;`); err != nil {
		t.Fatal(err)
	}
	db.Close()

	q := Open(dbPath)
	defer q.Close()
	if got := storedDataModelFormat(q.sqlDB()); got != 4 {
		t.Fatalf("format after the open: %d", got)
	}
	if got := storedFormatForTest(t, dbPath+preFormat3Suffix); got != 2 {
		t.Fatalf("the first copy is at format %d", got)
	}
	if got := storedFormatForTest(t, dbPath+preFormat4Suffix); got != 3 {
		t.Fatalf("the second copy is at format %d", got)
	}
	named, grants := grantsByName(t, q)
	if len(grants) != 2 || named["all_nodes"].ID == 0 {
		t.Fatalf("grants after both conversions: %+v", grants)
	}
	var id uint64
	if err := q.Tx(ctx, func(tx *Queries) error {
		var err error
		id, err = tx.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		return err
	}); err != nil || id <= named["all_nodes"].ID || id <= 1 {
		t.Fatalf("next grant id %d, %v", id, err)
	}
	for _, row := range logRowsForTest(t, dbPath) {
		if row.entityType == typeSecret && wireSpaceForTest(t, row) != 3 {
			t.Fatalf("seq %d: the secret is logged in space %d", row.seq, wireSpaceForTest(t, row))
		}
	}
	secret, err := q.GetSecretRowByID(ctx, 1)
	if err != nil || secret.SpaceID != 3 {
		t.Fatalf("the secret row: %+v, %v", secret, err)
	}
}

func TestFormat4RewriteLeavesAnAbsentOrZeroSpaceCorrect(t *testing.T) {
	c := &format4Conversion{spaces: map[format4Object]uint64{}, moved: map[format4Object]bool{}, movedKinds: map[apigen.CoreEntityType]int{}}
	secret := format4Object{apigen.CoreEntityType_CORE_ENTITY_SECRET, 1}
	for _, tc := range []struct{ from, to uint64 }{{0, 4}, {4, 0}, {4, 4}, {0, 0}, {2, 300}} {
		c.spaces[secret] = tc.to
		payload := secretPayload(1, tc.from, 6, "token", 1)
		out, changed, err := c.rewritePayload(secret.entityType, 1, payload)
		if err != nil {
			t.Fatal(err)
		}
		if changed != (tc.from != tc.to) || (!changed && &out[0] != &payload[0]) {
			t.Fatalf("space %d to %d: changed=%t", tc.from, tc.to, changed)
		}
		if want := secretPayload(1, tc.to, 6, "token", 1); !bytes.Equal(out, want) {
			t.Fatalf("space %d to %d: the payload is not the encoding of the secret in space %d", tc.from, tc.to, tc.to)
		}
	}
}

// A database of a release up to v0.0.635 has a spec version column on five
// tables and a spec version inside every logged status. The conversion drops
// the columns and leaves the logged payloads as they are.
func TestFormat4ConversionDropsTheSpecVersionColumns(t *testing.T) {
	const create, update = apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	const serving = apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
	const typeStatus = int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS)
	ctx := context.Background()
	status := &apigen.InstanceStatus{
		InstanceID: 1,
		UpdatedAt:  apigen.Some(time.UnixMilli(5000)),
		Preparer:   apigen.Some(apigen.PreparerStatus{Artifact: "example/app:v2", Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY)}),
		Runner:     apigen.Some(apigen.RunnerStatus{RunningPid: apigen.Some[uint32](812), RunningArtifact: "example/app:v2", Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING, NumberOfRestarts: 2}),
	}
	logged := apigentest.WithVarint(payloadOf(apigen.CoreEntityValueOneof{InstanceStatus: status}), 1, 2, apigen.Number(typeStatus), 3)
	logged = apigentest.WithVarint(logged, 1, 2, apigen.Number(typeStatus), 4)
	dbPath := format3Database(t, []legacyEvent{
		{mutations: []legacyMutation{{typeSpace, 2, create, spacePayload(2, "team-a")}}},
		{actor: 5, mutations: []legacyMutation{{typeDeployment, 1, create, deploymentPayload(1, 2, "web", "v1", nil)}}},
		{actor: 5, mutations: []legacyMutation{{typeDeployment, 1, update, deploymentPayload(1, 2, "web", "v2", nil)}}},
		{mutations: []legacyMutation{{typeInstance, 1, create, legacyInstancePayload(t, 1, 1, 2, serving, 2)}}},
		{mutations: []legacyMutation{{typeStatus, 1, update, logged}}},
	})
	db := sqlitedb.MustOpenWriter(dbPath)
	if _, err := db.Exec(`UPDATE deployments SET spec_version = 2;
UPDATE deployment_versions SET spec_version = version;
UPDATE scheduled_instance_status SET preparer_spec_version = 2, runner_spec_version = 2;
UPDATE write_event_mutations SET version = 1, spec_version = 1 WHERE seq = 2;
UPDATE write_event_mutations SET version = 2, spec_version = 2 WHERE seq = 3;`); err != nil {
		t.Fatal(err)
	}
	db.Close()
	old := [][2]string{
		{"deployments", "spec_version"}, {"deployment_versions", "spec_version"}, {"write_event_mutations", "spec_version"},
		{"scheduled_instance_status", "preparer_spec_version"}, {"scheduled_instance_status", "runner_spec_version"},
	}
	for _, c := range old {
		if columnCountForTest(t, dbPath, c[0], c[1]) != 1 {
			t.Fatalf("the fixture has no %s.%s", c[0], c[1])
		}
	}

	q := Open(dbPath)
	defer q.Close()
	if got := storedDataModelFormat(q.sqlDB()); got != 4 {
		t.Fatalf("format after the open: %d", got)
	}
	for _, c := range old {
		if columnCountForTest(t, dbPath, c[0], c[1]) != 0 {
			t.Fatalf("%s kept its %s column", c[0], c[1])
		}
	}
	current, err := q.GetLatestDeployment(ctx, 1)
	if err != nil {
		t.Fatal(err)
	}
	if current.Meta.Version != 2 || current.WorkloadVersion() != "v2" {
		t.Fatalf("deployment after the conversion = version %d at %q, want version 2 at v2", current.Meta.Version, current.WorkloadVersion())
	}
	var loggedVersions int
	if err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM write_event_mutations WHERE version IS NOT NULL`).Scan(&loggedVersions); err != nil {
		t.Fatal(err)
	}
	if loggedVersions != 2 {
		t.Fatalf("the log kept %d logged versions, want 2", loggedVersions)
	}
	history, err := q.ListInstanceStatusHistorySince(ctx, 1, time.Time{})
	if err != nil {
		t.Fatal(err)
	}
	if len(history) != 1 {
		t.Fatalf("status history after the conversion: %d entries", len(history))
	}
	got := history[0]
	if !got.Preparer.Present || got.Preparer.Value.Artifact != "example/app:v2" || got.Preparer.Value.Rollup() != apigen.PreparationStatus_PREPARATION_STATUS_READY ||
		!got.Runner.Present || got.Runner.Value.Status != apigen.RunningStatus_RUNNING_STATUS_RUNNING || got.Runner.Value.RunningPid.Value != 812 || got.Runner.Value.NumberOfRestarts != 2 {
		t.Fatalf("status read from the old log = %+v", got)
	}
	for _, row := range logRowsForTest(t, dbPath) {
		if row.entityType == typeStatus && !bytes.Equal(row.payload, logged) {
			t.Fatal("the conversion rewrote a logged status")
		}
	}
}
