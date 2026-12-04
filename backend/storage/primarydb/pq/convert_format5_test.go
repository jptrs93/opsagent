package pq

import (
	"bytes"
	"context"
	"os"
	"reflect"
	"slices"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

var format4LogTablesForTest = []string{"write_events", "write_event_mutations", "global_seq", "format_version"}

func oldTablesLeftForTest(t *testing.T, q *Queries) int {
	t.Helper()
	var n int
	if err := q.sqlDB().QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE name IN ('write_events', 'write_event_mutations', 'global_seq') OR name LIKE 'format4\_%' ESCAPE '\'`).Scan(&n); err != nil {
		t.Fatal(err)
	}
	return n
}

func TestFormat5ConversionWritesTheLogAsBlocks(t *testing.T) {
	ctx := context.Background()
	dbPath := format4ForTest(t)
	q := openForTest(dbPath)
	defer q.Close()
	if got := storedFormatForTest(t, dbPath); got != DataModelFormatVersion {
		t.Fatalf("format after the open: %d", got)
	}
	if got := storedFormatForTest(t, dbPath+preFormat5Suffix); got != 4 {
		t.Fatalf("the copy beside the database is at format %d", got)
	}
	if left := oldTablesLeftForTest(t, q); left != 0 {
		t.Fatalf("%d tables of format 4 are left", left)
	}
	blocks, err := q.Blocks(ctx, 0, fixtureBlocks+10)
	if err != nil {
		t.Fatal(err)
	}
	if len(blocks) != fixtureBlocks {
		t.Fatalf("the log holds %d blocks, want one for each of the %d write events that keep a mutation", len(blocks), fixtureBlocks)
	}
	mutations := 0
	for i, b := range blocks {
		if b.BlockSeq != int64(i+1) {
			t.Fatalf("block %d is numbered %d", i+1, b.BlockSeq)
		}
		for range b.Mutations() {
			mutations++
		}
	}
	if mutations != fixtureMutations {
		t.Fatalf("the log holds %d mutations, want %d", mutations, fixtureMutations)
	}
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	blockOf := func(seq int64) *apigen.Block { return blocks[seq] }
	author := func(e *apigen.WriteEvent) apigen.Author { return e.Header.AuthorOf() }

	if a := author(&blockOf(0).Core.Value.Events[0]); a.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.ID != 0 {
		t.Fatalf("the first write, made before the primary had a node, is stated by %+v", a)
	}
	if a := author(&blockOf(98).Core.Value.Events[0]); a.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.ID != 1 || a.Session.Present {
		t.Fatalf("a write of the primary is stated by %+v, want node 1", a)
	}
	if a := author(&blockOf(95).Core.Value.Events[0]); a.Kind != apigen.AuthorKind_AUTHOR_KIND_USER || a.ID != 7 || a.Session.Present {
		t.Fatalf("a write of user 7 is stated by %+v", a)
	}
	moved := &blockOf(96).Core.Value.Events[0]
	if a := author(moved); a.Kind != apigen.AuthorKind_AUTHOR_KIND_USER || a.ID != 7 || a.Session.Value.Value.AgentSession == nil || *a.Session.Value.Value.AgentSession != 0 {
		t.Fatalf("a write of an agent of user 7 is stated by %+v, want the user in an agent session the log did not record", a)
	}
	if got := kindsOf(moved.Mutations); !reflect.DeepEqual(got, []string{"PLAIN_VALUE:CLONE:v1", "PLAIN_VALUE:DELETE:v2"}) {
		t.Fatalf("the move of a plain value reads as %v", got)
	}
	if id, ok := moved.Mutations[0].SourceID(); !ok || id != 3 {
		t.Fatalf("the clone names source %d, %v", id, ok)
	}
	both := blockOf(92)
	if !both.Core.Present || !both.Reported.Present || len(both.Core.Value.Events) != 1 || len(both.Reported.Value.Events) != 1 {
		t.Fatalf("a write event to both streams is the block %+v", both)
	}
	if a := author(&both.Core.Value.Events[0]); a.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.ID != 1 {
		t.Fatalf("the instance is written by %+v, want the primary", a)
	}
	if a := author(&both.Reported.Value.Events[0]); a.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.ID != 2 {
		t.Fatalf("the status of an instance on node 2 is stated by %+v", a)
	}
	if h, c := both.Reported.Value.Events[0].Header, both.Core.Value.Events[0].Header; h.Time != c.Time || h.AuthorTime != h.Time {
		t.Fatalf("the two events of one write event are at %d and %d", c.Time, h.Time)
	}
	if a := author(&blockOf(93).Reported.Value.Events[0]); a.ID != 2 {
		t.Fatalf("a later report of the instance on node 2 is stated by %+v", a)
	}
	if a := author(&blockOf(94).Reported.Value.Events[0]); a.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.ID != 1 {
		t.Fatalf("the status of node 2 is stated by %+v, want the primary that observed it", a)
	}
	for _, b := range blocks {
		for e := range b.Events() {
			for i := range e.Mutations {
				chunk, ok := chunkRowOfEntity(&apigen.CoreEntityValueOneof{})
				if entity := e.Mutations[i].Entity(); entity != nil {
					chunk, ok = chunkRowOfEntity(&entity.Value)
				}
				if ok && e.Header.Author != chunk.NodeID {
					t.Fatalf("block %d: a chunk record of node %d is stated by node %d", b.BlockSeq, chunk.NodeID, e.Header.Author)
				}
			}
		}
	}

	versions, err := q.ListViewVersionsOf(ctx, 1)
	if err != nil || len(versions) != 2 || versions[0].Version() != 1 || versions[0].Deleted || versions[1].Version() != 3 || !versions[1].Deleted {
		t.Fatalf("versions of the deleted deployment: %+v %v", versions, err)
	}
	deletedIn := blockOf(89)
	if md := versions[1].Metadata; md.Acceptance.BlockSeq != deletedIn.BlockSeq || md.Acceptance.Time != deletedIn.Core.Value.Events[0].Header.Time || md.CreatedTime != versions[0].Metadata.CreatedTime {
		t.Fatalf("the version that deleted the deployment does not carry the write of the delete: %+v", md)
	}
	if got := kindsOf(deletedIn.Core.Value.Events[0].Mutations); !reflect.DeepEqual(got, []string{"DEPLOYMENT:DELETE:v3"}) {
		t.Fatalf("the delete reads as %v", got)
	}
	if st, err := q.GetLatestInstanceStatus(ctx, 4); err != nil || st.Runner.Value.CrashReason != apigen.CrashReason_CRASH_REASON_START_FAILED || st.Runner.Value.NumberOfRestarts != 2 {
		t.Fatalf("the status of the crashed instance = %+v, %v, want the reason of the last report in the log", st, err)
	}
	// The root session, the link and every write to them are left out. The
	// session the link opened is carried, without the link it came from, and
	// its event is a block of that one mutation.
	sessions, err := q.ListAllUserSessions(ctx)
	if err != nil {
		t.Fatal(err)
	}
	var sessionIDs []string
	for _, row := range sessions {
		sessionIDs = append(sessionIDs, row.SessionID)
	}
	slices.Sort(sessionIDs)
	if !slices.Equal(sessionIDs, []string{"user-live", "user-redeemed", "user-revoked"}) {
		t.Fatalf("the sessions carried are %v", sessionIDs)
	}
	for _, b := range blocks {
		for m := range b.Mutations() {
			if m.Type() == apigen.CoreEntityType_CORE_ENTITY_USER_SESSION && (m.Header.EntityID == 3 || m.Header.EntityID == 4) {
				t.Fatalf("block %d holds a write to session %d, which is a root session or a link", b.BlockSeq, m.Header.EntityID)
			}
		}
	}
	redeemed := blocks[fixtureBlocks-1].Core.Value.Events
	if len(redeemed) != 1 || len(redeemed[0].Mutations) != 1 || redeemed[0].Mutations[0].Header.EntityID != 5 {
		t.Fatalf("the last block = %+v, want the one session a link opened", redeemed)
	}
	if a := author(&redeemed[0]); a.Kind != apigen.AuthorKind_AUTHOR_KIND_USER || a.ID != 1 {
		t.Fatalf("the session a link opened is stated by %+v, want user 1", a)
	}
	if opened := redeemed[0].Mutations[0].Body.Payload.Value.Value.UserSession; opened == nil || len(opened.UnknownFields()) != 0 || opened.UserID != 1 {
		t.Fatalf("the session a link opened = %+v, want it without the fields of a link", opened)
	}
	// Every user is active, and the settings hold no hash of a master
	// password.
	if u, err := q.GetUserRow(ctx, 1); err != nil || u.Status != apigen.UserStatus_USER_STATUS_ACTIVE {
		t.Fatalf("user 1 = %+v, %v, want it active", u, err)
	}
	settings, err := q.GetSystemConfig(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if _, hash := protoField(settings.ConfigBlob, 3); hash != nil {
		t.Fatalf("the settings hold field 3, the hash of the master password: %x", hash)
	}
	for _, b := range blocks {
		for m := range b.Mutations() {
			if cfg := m.Body.Payload.Value.Value.SystemConfig; cfg != nil && len(cfg.UnknownFields()) != 0 {
				t.Fatalf("block %d logs settings with a field this format does not have", b.BlockSeq)
			}
		}
	}

	last, err := q.GetSpace(ctx, 5)
	if err != nil || last.Name != "last" {
		t.Fatalf("the space of the last write = %+v, %v", last, err)
	}
	if md, err := q.MetadataOf(ctx, apigen.CoreEntityType_CORE_ENTITY_SPACE, 5); err != nil || md.Acceptance.BlockSeq != fixtureSpaceBlock || md.Authorship.Version != 1 {
		t.Fatalf("the metadata of the last write = %+v, %v", md, err)
	}

	tables := dumpTablesForTest(t, dbPath, entityTablesForTest)
	rebuildForTest(t, q)
	if differ := differingTablesForTest(tables, dumpTablesForTest(t, dbPath, entityTablesForTest)); len(differ) != 0 {
		t.Fatalf("a rebuild from the converted log gives other rows in %v", differ)
	}
	block := writeBlockForTest(t, q, by(apigen.UserAuthor(7), 10_000, SpaceMutation(Create, apigen.Space{ID: 9, Name: "after"})))
	if block.BlockSeq != fixtureBlocks+1 {
		t.Fatalf("the first write after the conversion is block %d", block.BlockSeq)
	}
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatalf("a write after the conversion breaks the chain: %v", err)
	}
	q.Close()
	q = openForTest(dbPath)
	if seq, err := q.LastBlockSeq(ctx); err != nil || seq != fixtureBlocks+1 {
		t.Fatalf("a second open changed the log: last = %d, %v", seq, err)
	}
}

// The sequences of a format 4 log have gaps, and an event may hold no
// mutation. The blocks are numbered from 1 with no gap.
func TestFormat5ConversionNumbersTheBlocksWithNoGap(t *testing.T) {
	ctx := context.Background()
	dbPath := format4ForTest(t)
	execForTest(t, dbPath,
		`UPDATE write_event_mutations SET seq = 120 WHERE seq = 98`,
		`UPDATE write_events SET seq = 120 WHERE seq = 98`,
		`UPDATE spaces SET seq = 120 WHERE seq = 98`,
		`INSERT INTO write_events (seq, time, actor) VALUES (110, 5, 0)`,
		`UPDATE global_seq SET value = 125`)
	q := openForTest(dbPath)
	defer q.Close()
	if seq, err := q.LastBlockSeq(ctx); err != nil || seq != fixtureBlocks {
		t.Fatalf("the last block = %d, %v, want %d", seq, err, fixtureBlocks)
	}
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	if md, err := q.MetadataOf(ctx, apigen.CoreEntityType_CORE_ENTITY_SPACE, 5); err != nil || md.Acceptance.BlockSeq != fixtureBlocks {
		t.Fatalf("the space written at sequence 120 holds the metadata %+v, %v, want block %d", md, err, fixtureBlocks)
	}
}

// A rule of a format 4 database may name an entity that is not a deployment,
// in a field the message no longer has.
func TestFormat5ConversionRefusesARuleThatNamesARemovedTarget(t *testing.T) {
	dbPath := format4ForTest(t)
	const deployment = uint64(123)
	target := deployment
	rule := &apigen.AuthzRule{
		Effect: apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Allow: &apigen.AuthzAllow{DelegationAllowed: true}}},
		Selector: apigen.AuthzSelector{
			Permissions: apigen.AuthzPermissionSelector{ExactVerbs: apigen.Some(apigen.AuthzVerbList{Values: []apigen.AuthzVerb{apigen.AuthzVerb_AUTHZ_VERB_VIEW}})},
			Spaces:      apigen.AuthzSpaceSelector{ExactSpaces: apigen.Some(apigen.SpaceIdList{Values: []uint64{0}})},
			EntityTypes: apigen.AuthzEntityTypeSelector{ExactEntityTypes: apigen.Some(apigen.AuthzEntityKindList{Values: []apigen.AuthzEntityKind{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE}})},
			EntityRefs: apigen.AuthzEntityRefSelector{ExactEntityRefs: apigen.Some(apigen.AuthzEntityRefList{Values: []apigen.AuthzEntityRef{
				{Target: apigen.AuthzEntityRefTarget{Value: apigen.Some(apigen.AuthzEntityRefTargetValueOneof{Deployment: &target})}},
			}})},
		},
	}
	grant := apigen.AuthzGrant{
		ID:    3,
		Name:  apigen.Some("lockdown"),
		Users: apigen.AuthzUserSelector{ExactUsers: apigen.Some(apigen.UserIdList{Values: []uint64{7}})},
		Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: rule}},
	}
	const removedTarget = 10
	asEncoded := []byte{1<<3 | 2, 2, 2 << 3, byte(deployment)}
	asStored := []byte{1<<3 | 2, 2, removedTarget << 3, byte(deployment)}
	blob := grant.Encode()
	if bytes.Count(blob, asEncoded) != 1 {
		t.Fatalf("the ref is not in the bytes once: %x", blob)
	}
	db := sqlitedb.MustOpenWriter(dbPath)
	if _, err := db.Exec(`UPDATE authz_grants SET data_blob = ? WHERE id = 3`, bytes.Replace(blob, asEncoded, asStored, 1)); err != nil {
		t.Fatal(err)
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	before := dumpTablesForTest(t, dbPath, format4LogTablesForTest)

	for range 2 {
		message := openPanicForTest(dbPath)
		if !strings.Contains(message, "conversion from format 4") || !strings.Contains(message, "left at format 4") || !strings.Contains(message, `grant 3 ("lockdown")`) {
			t.Fatalf("the open did not refuse the rule by name: %q", message)
		}
		if strings.Contains(message, preFormat5Suffix) {
			t.Fatalf("the refusal names a copy that was not written: %q", message)
		}
		if got := storedFormatForTest(t, dbPath); got != convertedFromFormat {
			t.Fatalf("format after the refused open: %d", got)
		}
		if _, err := os.Stat(dbPath + preFormat5Suffix); !os.IsNotExist(err) {
			t.Fatalf("the refused conversion wrote a backup: %v", err)
		}
		if differ := differingTablesForTest(before, dumpTablesForTest(t, dbPath, format4LogTablesForTest)); len(differ) != 0 {
			t.Fatalf("the refused conversion changed %v", differ)
		}
	}
}

// The conversion compares each table it builds with the table it replaces,
// and leaves the database as it was when they differ.
func TestFormat5ConversionLeavesTheDatabaseWhenATableDiffers(t *testing.T) {
	for name, c := range map[string]struct{ change, want string }{
		"a column of a row":     {`UPDATE nodes SET name = 'changed' WHERE id = 2`, "table nodes: 2 rows differ"},
		"a row the log has not": {`INSERT INTO spaces (id, name, seq, event_time, author, created_time) VALUES (77, 'stray', 98, 5, 0, 5)`, "table spaces: 1 rows differ"},
		"the author of a row":   {`UPDATE spaces SET author = 9 WHERE id = 5`, "table spaces: a row written at sequence 98"},
		"the sequence of a row": {`UPDATE spaces SET seq = 97 WHERE id = 5`, "table spaces: a row written at sequence 97"},
		"a mutation of the log": {`UPDATE write_event_mutations SET entity_id = 6 WHERE seq = 98`, "table spaces"},
	} {
		dbPath := format4ForTest(t)
		execForTest(t, dbPath, c.change)
		tables := append([]string{"spaces", "nodes"}, format4LogTablesForTest...)
		before := dumpTablesForTest(t, dbPath, tables)
		for range 2 {
			message := openPanicForTest(dbPath)
			for _, want := range []string{"conversion from format 4", "left at format 4, with a copy at " + dbPath + preFormat5Suffix, c.want} {
				if !strings.Contains(message, want) {
					t.Fatalf("%s: the open stopped with %q, which does not say %q", name, message, want)
				}
			}
			if differ := differingTablesForTest(before, dumpTablesForTest(t, dbPath, tables)); len(differ) != 0 {
				t.Fatalf("%s: the stopped conversion changed %v", name, differ)
			}
			if got := storedFormatForTest(t, dbPath+preFormat5Suffix); got != 4 {
				t.Fatalf("%s: the copy beside the database is at format %d", name, got)
			}
		}
	}
}

// A release before this one wrote settings its validation refuses, such as a
// setting with no value from before the setting existed. The conversion
// carries them as they are.
func TestFormat5CarriesSettingsThatNoLongerValidate(t *testing.T) {
	was := apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{SystemConfig: &apigen.SystemConfig{ID: 1}}}
	if was.Validate() == nil {
		t.Fatal("the settings of this test validate, so the test checks nothing")
	}
	m := storedMutation{header: apigen.MutationHeader{EntityType: apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, EntityID: 1}, payload: was.EncodeUnchecked()}
	carried, err := carryFormat4(&m)
	if err != nil || !carried {
		t.Fatalf("carried = %v, err = %v", carried, err)
	}
	got, err := apigen.DecodeCoreEntity(m.payload)
	if err != nil || got.Value.SystemConfig == nil || got.Value.SystemConfig.ID != 1 {
		t.Fatalf("the carried body = %+v, err = %v", got, err)
	}
}
