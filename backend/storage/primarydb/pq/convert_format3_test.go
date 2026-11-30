package pq

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

const format2AuthzTables = `
DROP TABLE authz_grants;
CREATE TABLE authz_grants (
    id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, template_id INTEGER NOT NULL, data_blob BLOB NOT NULL,
    created_time INTEGER NOT NULL, seq INTEGER NOT NULL, event_time INTEGER NOT NULL, author INTEGER NOT NULL
);
CREATE INDEX idx_authz_grants_user ON authz_grants (user_id, id);
CREATE TABLE authz_global_rules (
    id INTEGER PRIMARY KEY, name TEXT NOT NULL, data_blob BLOB NOT NULL,
    created_time INTEGER NOT NULL, seq INTEGER NOT NULL, event_time INTEGER NOT NULL, author INTEGER NOT NULL
);
UPDATE format_version SET version = 2;`

func wireBytes(num uint64, data []byte) wireField { return wireField{num: num, typ: 2, data: data} }

func wireInt(num, v uint64) wireField { return wireField{num: num, typ: 0, val: v} }

func wireOf(fields ...wireField) []byte {
	var out []byte
	for _, f := range fields {
		out = appendWire(out, f)
	}
	return out
}

func legacyRefList(target, id uint64) []byte {
	ref := wireOf(wireBytes(1, wireOf(wireInt(target, id))))
	return wireOf(wireBytes(1, wireOf(wireBytes(1, ref))))
}

func ruleWithRefs(t *testing.T, base *apigen.AuthzRule, refList []byte) []byte {
	t.Helper()
	fields, err := parseWire(base.Encode())
	if err != nil {
		t.Fatal(err)
	}
	var out []byte
	for _, f := range fields {
		if f.num == 2 {
			selector, err := parseWire(f.data)
			if err != nil {
				t.Fatal(err)
			}
			var sel []byte
			for _, sf := range selector {
				if sf.num != 4 {
					sel = appendWire(sel, sf)
				}
			}
			f.data = appendWire(sel, wireBytes(4, refList))
		}
		out = appendWire(out, f)
	}
	return out
}

func testAllowRule(kind apigen.AuthzEntityKind) *apigen.AuthzRule {
	return &apigen.AuthzRule{
		Effect: apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Allow: &apigen.AuthzAllow{DelegationAllowed: true}}},
		Selector: apigen.AuthzSelector{
			Permissions: apigen.AuthzPermissionSelector{ExactVerbs: apigen.Some(apigen.AuthzVerbList{Values: []apigen.AuthzVerb{apigen.AuthzVerb_AUTHZ_VERB_VIEW}})},
			Spaces:      apigen.AuthzSpaceSelector{ExactSpaces: apigen.Some(apigen.SpaceIdList{Values: []uint64{0}})},
			EntityTypes: apigen.AuthzEntityTypeSelector{ExactEntityTypes: apigen.Some(apigen.AuthzEntityKindList{Values: []apigen.AuthzEntityKind{kind}})},
			EntityRefs:  apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{})},
		},
	}
}

func legacyGrantPayload(id, userID uint64, source []byte) []byte {
	return wireOf(wireBytes(13, wireOf(wireInt(1, id), wireInt(2, userID), wireBytes(3, source))))
}

func legacyRulePayload(id uint64, name string, rule []byte) []byte {
	return wireOf(wireBytes(14, wireOf(wireInt(1, id), wireBytes(2, []byte(name)), wireBytes(3, rule))))
}

type legacyMutation struct {
	entityType int64
	entityID   uint64
	op         apigen.AuthzVerb
	payload    []byte
}

type legacyEvent struct {
	actor     int64
	mutations []legacyMutation
}

func format2Database(t *testing.T, events []legacyEvent) string {
	t.Helper()
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	Open(dbPath).Close()
	db := sqlitedb.MustOpenWriter(dbPath)
	defer db.Close()
	if _, err := db.Exec(format2AuthzTables); err != nil {
		t.Fatal(err)
	}
	next := map[int64]uint64{}
	for i, e := range events {
		seq := int64(i + 1)
		if _, err := db.Exec(`INSERT INTO write_events (seq, time, actor) VALUES (?, ?, ?)`, seq, 1000*seq, e.actor); err != nil {
			t.Fatal(err)
		}
		for idx, m := range e.mutations {
			if _, err := db.Exec(`INSERT INTO write_event_mutations (seq, idx, entity_type, entity_id, op, payload) VALUES (?, ?, ?, ?, ?, ?)`,
				seq, idx, m.entityType, m.entityID, int64(m.op), m.payload); err != nil {
				t.Fatal(err)
			}
			if m.entityID >= next[m.entityType] {
				next[m.entityType] = m.entityID + 1
			}
		}
	}
	if _, err := db.Exec(`UPDATE global_seq SET value = ? WHERE id = 1`, len(events)); err != nil {
		t.Fatal(err)
	}
	for entityType, n := range next {
		if _, err := db.Exec(`INSERT INTO entity_ids (entity_type, next) VALUES (?, ?) ON CONFLICT (entity_type) DO UPDATE SET next = excluded.next`, entityType, n); err != nil {
			t.Fatal(err)
		}
	}
	return dbPath
}

func grantsByName(t *testing.T, q *Queries) (map[string]apigen.AuthzGrant, []apigen.AuthzGrant) {
	t.Helper()
	rows, err := q.ListAuthzGrants(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	named := map[string]apigen.AuthzGrant{}
	var all []apigen.AuthzGrant
	for _, row := range rows {
		g, err := AuthzGrantEntity(row)
		if err != nil {
			t.Fatal(err)
		}
		if g.Name.Present {
			named[g.Name.Value] = g
		}
		all = append(all, g)
	}
	return named, all
}

func TestFormat3ConversionTurnsGlobalRulesIntoGrants(t *testing.T) {
	ctx := context.Background()
	const create, del = apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_DELETE
	visibility := testAllowRule(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER).Encode()
	nodes := testAllowRule(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE)
	access := testAllowRule(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS)
	refToRule2 := ruleWithRefs(t, access, legacyRefList(11, 2))
	dbPath := format2Database(t, []legacyEvent{
		{actor: 0, mutations: []legacyMutation{{14, 1, create, legacyRulePayload(1, builtinUserVisibilityGrantName, visibility)}}},
		{actor: 5, mutations: []legacyMutation{
			{13, 1, create, legacyGrantPayload(1, 7, wireOf(wireBytes(1, nodes.Encode())))},
			{13, 2, create, legacyGrantPayload(2, 8, wireOf(wireBytes(1, nodes.Encode())))},
		}},
		{actor: 5, mutations: []legacyMutation{{14, 2, create, legacyRulePayload(2, "all_nodes", nodes.Encode())}}},
		{actor: 5, mutations: []legacyMutation{{13, 3, create, legacyGrantPayload(3, 7, wireOf(wireBytes(1, refToRule2)))}}},
		{actor: 5, mutations: []legacyMutation{{13, 2, del, nil}}},
		{actor: 5, mutations: []legacyMutation{{14, 3, create, legacyRulePayload(3, "gone", nodes.Encode())}}},
		{actor: 5, mutations: []legacyMutation{{14, 3, del, nil}, {14, 1, del, nil}}},
	})

	q := Open(dbPath)
	defer q.Close()
	if _, err := os.Stat(dbPath + preFormat3Suffix); err != nil {
		t.Fatalf("no backup beside the database: %v", err)
	}
	if got := storedDataModelFormat(q.sqlDB()); got != DataModelFormatVersion {
		t.Fatalf("format after the open: %d", got)
	}
	named, all := grantsByName(t, q)
	if len(all) != 4 {
		t.Fatalf("live grants: %d, want the two user grants and the two rules: %+v", len(all), all)
	}
	builtin := named[builtinUserVisibilityGrantName]
	if builtin.Builtin != apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY || !builtin.Disabled || !builtin.Users.AllUsersExcluding.Present {
		t.Fatalf("the deleted seeded rule is not a disabled builtin grant over all users: %+v", builtin)
	}
	allNodes := named["all_nodes"]
	if allNodes.ID == 0 || allNodes.Disabled || allNodes.Builtin != 0 || !allNodes.Users.AllUsersExcluding.Present || allNodes.Grant.Value.Rule == nil {
		t.Fatalf("all_nodes: %+v", allNodes)
	}
	seen := map[uint64]bool{}
	for _, g := range all {
		if seen[g.ID] {
			t.Fatalf("grant id %d used twice", g.ID)
		}
		seen[g.ID] = true
	}
	first, err := q.GetAuthzGrant(ctx, 1)
	if err != nil {
		t.Fatal(err)
	}
	g1, _ := AuthzGrantEntity(first)
	if got := g1.Users.ExactUsers.Value.Values; len(got) != 1 || got[0] != 7 || g1.Users.AllUsersExcluding.Present || g1.Name.Present {
		t.Fatalf("grant 1 selects %+v", g1.Users)
	}
	if first.Seq != 2 || first.EventTime != 2000 || first.Author != 5 || first.CreatedTime != 2000 {
		t.Fatalf("grant 1 envelope: %+v", first)
	}
	third, err := q.GetAuthzGrant(ctx, 3)
	if err != nil {
		t.Fatal(err)
	}
	g3, _ := AuthzGrantEntity(third)
	refs := g3.Grant.Value.Rule.Selector.EntityRefs.ExactEntityRefs.Value.Values
	if len(refs) != 1 || refs[0].Target.Value.AuthzGrant == nil || *refs[0].Target.Value.AuthzGrant != allNodes.ID {
		t.Fatalf("the ref to global rule 2 does not name grant %d: %+v", allNodes.ID, refs)
	}
	if _, err := q.GetAuthzGrant(ctx, 2); err == nil {
		t.Fatal("deleted grant 2 is live")
	}
	var legacy int
	if err := q.sqlDB().QueryRow(`SELECT COUNT(*) FROM write_event_mutations WHERE entity_type = 14`).Scan(&legacy); err != nil || legacy != 0 {
		t.Fatalf("log rows left under the global rule type: %d %v", legacy, err)
	}
	var tables int
	if err := q.sqlDB().QueryRow(`SELECT COUNT(*) FROM sqlite_master WHERE name = 'authz_global_rules'`).Scan(&tables); err != nil || tables != 0 {
		t.Fatalf("authz_global_rules still exists: %d %v", tables, err)
	}
	var id uint64
	if err := q.Tx(ctx, func(tx *Queries) error {
		var err error
		id, err = tx.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		return err
	}); err != nil {
		t.Fatal(err)
	}
	if seen[id] || id <= 3 {
		t.Fatalf("next grant id %d collides with a converted grant", id)
	}

	before, _ := grantsByName(t, q)
	if err := q.Tx(ctx, func(tx *Queries) error { return tx.RebuildFromLog(ctx) }); err != nil {
		t.Fatal(err)
	}
	after, rebuilt := grantsByName(t, q)
	if len(rebuilt) != 4 || len(after) != len(before) {
		t.Fatalf("a rebuild from the converted log gives %d grants", len(rebuilt))
	}
	for name, g := range before {
		rebuilt := after[name]
		if !bytes.Equal(g.Encode(), rebuilt.Encode()) {
			t.Fatalf("grant %s differs after a rebuild", name)
		}
	}
	q.Close()
	Open(dbPath).Close()
}

func TestFormat3ConversionKeepsAnEditedSeededRuleAsItsOwnGrant(t *testing.T) {
	const create, update = apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	visibility := testAllowRule(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER).Encode()
	edited := testAllowRule(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER)
	edited.Effect.Value.Allow.DelegationAllowed = false
	dbPath := format2Database(t, []legacyEvent{
		{actor: 0, mutations: []legacyMutation{{14, 1, create, legacyRulePayload(1, builtinUserVisibilityGrantName, visibility)}}},
		{actor: 5, mutations: []legacyMutation{{13, 1, create, legacyGrantPayload(1, 7, wireOf(wireBytes(1, visibility)))}}},
		{actor: 5, mutations: []legacyMutation{{14, 1, update, legacyRulePayload(1, builtinUserVisibilityGrantName, edited.Encode())}}},
		{actor: 5, mutations: []legacyMutation{{14, 1, update, legacyRulePayload(1, "narrow_visibility", edited.Encode())}}},
	})
	q := Open(dbPath)
	defer q.Close()
	named, all := grantsByName(t, q)
	if len(all) != 3 {
		t.Fatalf("live grants: %+v", all)
	}
	builtin := named[builtinUserVisibilityGrantName]
	if builtin.Builtin != apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY || !builtin.Disabled {
		t.Fatalf("the builtin grant is not disabled once the operator edited the rule: %+v", builtin)
	}
	if rule := builtin.Grant.Value.Rule; rule == nil || !rule.Effect.Value.Allow.DelegationAllowed {
		t.Fatalf("the builtin grant took the operator's edit: %+v", builtin.Grant)
	}
	custom := named["narrow_visibility"]
	if custom.ID == 0 || custom.ID == builtin.ID || custom.Builtin != 0 || custom.Disabled || custom.Grant.Value.Rule.Effect.Value.Allow.DelegationAllowed {
		t.Fatalf("the operator's rule: %+v", custom)
	}
	var count int
	if err := q.sqlDB().QueryRow(`SELECT COUNT(*) FROM write_event_mutations WHERE seq = 3`).Scan(&count); err != nil || count != 2 {
		t.Fatalf("mutations in the event that edited the seeded rule: %d %v", count, err)
	}
}

func TestFormat3ConversionKeepsARuleCreatedUnderTheSeededNameAfterItsDelete(t *testing.T) {
	const create, del = apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzVerb_AUTHZ_VERB_DELETE
	visibility := testAllowRule(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER).Encode()
	own := testAllowRule(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER)
	own.Effect.Value.Allow.DelegationAllowed = false
	dbPath := format2Database(t, []legacyEvent{
		{actor: 0, mutations: []legacyMutation{{14, 1, create, legacyRulePayload(1, builtinUserVisibilityGrantName, visibility)}}},
		{actor: 5, mutations: []legacyMutation{{14, 1, del, nil}}},
		{actor: 5, mutations: []legacyMutation{{14, 2, create, legacyRulePayload(2, builtinUserVisibilityGrantName, own.Encode())}}},
	})
	q := Open(dbPath)
	defer q.Close()
	named, all := grantsByName(t, q)
	if len(all) != 2 {
		t.Fatalf("live grants: %+v", all)
	}
	builtin := named[builtinUserVisibilityGrantName]
	if builtin.Builtin != apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY || !builtin.Disabled {
		t.Fatalf("the builtin grant should stay disabled: %+v", builtin)
	}
	var custom apigen.AuthzGrant
	for _, g := range all {
		if g.ID != builtin.ID {
			custom = g
		}
	}
	if custom.Builtin != 0 || custom.Disabled || !custom.Name.Present || custom.Name.Value == builtinUserVisibilityGrantName || custom.Grant.Value.Rule.Effect.Value.Allow.DelegationAllowed {
		t.Fatalf("the operator's rule: %+v", custom)
	}
	if want := fmt.Sprintf("%s_%d", builtinUserVisibilityGrantName, custom.ID); custom.Name.Value != want {
		t.Fatalf("the operator's rule is named %q, want %q", custom.Name.Value, want)
	}
}
