package state

import (
	"context"
	"database/sql"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

func countLeaf(t *testing.T, forest *statetree.Forest, typ apigen.CoreEntityType) apigen.StateLeafValueOneof {
	t.Helper()
	raw, ok := forest.Leaf(statetree.Counts(treeOf(typ), typ))
	if !ok {
		t.Fatalf("the tree holds no count of %v", typ)
	}
	return erru.Must(apigen.DecodeStateLeaf(raw)).Value
}

func checkCountsAgainstAStart(t *testing.T, s *Engine, step string) {
	t.Helper()
	fresh := newTrees()
	if err := fresh.seed(context.Background(), s.q); err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(s.Trees().Forest.Dump(), fresh.Forest.Dump()) {
		t.Fatalf("%s: the counts the writes left differ from the counts a start builds", step)
	}
}

// The count leaf of every entity type states what the tables hold of it by
// class, counted here by a query for each class that shares nothing with the
// fold, and what the prune rules removed, which the scenario states.
func TestTheTreesCountEveryEntityTypeAsTheTablesHoldIt(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	s := openForTest(dbPath)
	s.HoldScheduler(true)
	defer s.Close()
	seedEquivalenceScenario(t, s)
	idle := mustCreateDeploymentForNodeRunning(s, apigen.Context{}, 1, "idle", testNode(s, "third").ID, false, testSpecWithVersion("v1"))
	updateDeploymentSpec(s, apigen.Context{}, idle.Deployment.ID, testSpecWithVersion("v2"))
	db := sqlitedb.MustOpen(dbPath)
	defer db.Close()
	one := func(query string, args ...any) uint64 {
		t.Helper()
		var n sql.NullInt64
		if err := db.QueryRow(query, args...).Scan(&n); err != nil {
			t.Fatalf("%s: %v", query, err)
		}
		return uint64(n.Int64)
	}
	prunedOf := func(typ apigen.CoreEntityType) pq.Pruned {
		return pq.Pruned{
			Entities: one(`SELECT entities FROM pruned_counts WHERE entity_type = ? UNION ALL SELECT 0 LIMIT 1`, int64(typ)),
			Versions: one(`SELECT versions FROM pruned_counts WHERE entity_type = ? UNION ALL SELECT 0 LIMIT 1`, int64(typ)),
		}
	}
	plainType, policyType := apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY
	before := map[apigen.CoreEntityType]pq.Pruned{plainType: prunedOf(plainType), policyType: prunedOf(policyType)}
	gone := createPlainValueForTest(s, "gone", "one")
	writePlainValueForTest(s, gone, pq.Update, "two")
	writePlainValueForTest(s, gone, pq.Delete, "")
	deleteNetworkPolicyForTest(s, createNetworkPolicyForTest(s, apigen.UserAuthor(1)))
	if got := prunedOf(plainType); got.Entities != before[plainType].Entities+1 || got.Versions != before[plainType].Versions+2 {
		t.Fatalf("the delete of a plain value with two versions counted %+v pruned after %+v", got, before[plainType])
	}
	if got := prunedOf(policyType); got.Entities != before[policyType].Entities+1 || got.Versions != before[policyType].Versions {
		t.Fatalf("the delete of a network policy counted %+v pruned after %+v", got, before[policyType])
	}
	insertNamedGrantForTest(t, s, "disabled", apigen.UserAuthor(1))
	insertGrantTemplateForTest(t, s, "unused", apigen.UserAuthor(1))
	used := insertGrantTemplateForTest(t, s, "used", apigen.UserAuthor(1))
	commitForTest(s, apigen.UserAuthor(1), func(q *pq.Queries, b *Block) error {
		id, err := q.NextEntityID(context.Background(), apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT)
		if err != nil {
			return err
		}
		b.Apply(context.Background(), pq.AuthzGrantMutation(pq.Create, id, apigen.AuthzGrant{
			Users: apigen.AuthzUserSelector{ExactUsers: apigen.Some(apigen.UserIdList{Values: []uint64{1}})},
			Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: used}}},
		}))
		return nil
	})

	final := int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	deleted := func(of string) string {
		return `EXISTS (SELECT 1 FROM deployment_versions d WHERE d.deployment_id = ` + of + ` AND d.deleted = 1)`
	}
	reconcilingVersion := `((NOT ` + deleted(`v.deployment_id`) + ` AND v.version = (SELECT MAX(version) FROM deployment_versions m WHERE m.deployment_id = v.deployment_id))
OR EXISTS (SELECT 1 FROM scheduled_instances i WHERE i.deployment_id = v.deployment_id AND i.deployment_version = v.version AND i.state != ?))`
	statuses := `FROM scheduled_instance_status_history h JOIN scheduled_instances i ON i.id = h.scheduled_instance_id WHERE `
	latest := `h.n = (SELECT MAX(n) FROM scheduled_instance_status_history l WHERE l.scheduled_instance_id = h.scheduled_instance_id)`
	want := map[apigen.CoreEntityType]apigen.StateLeafValueOneof{
		apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT: {DeploymentCounts: &apigen.DeploymentCounts{
			Total:               one(`SELECT COUNT(DISTINCT deployment_id) FROM deployment_versions`),
			Reconciling:         one(`SELECT COUNT(*) FROM deployments`),
			Deleted:             one(`SELECT COUNT(DISTINCT deployment_id) FROM deployment_versions WHERE deleted = 1`),
			VersionsTotal:       one(`SELECT COUNT(*) FROM deployment_versions`),
			VersionsReconciling: one(`SELECT COUNT(*) FROM deployment_versions v WHERE `+reconcilingVersion, final),
			VersionsDeleted:     one(`SELECT COUNT(*) FROM deployment_versions v WHERE NOT `+reconcilingVersion+` AND `+deleted(`v.deployment_id`), final),
		}},
		apigen.CoreEntityType_CORE_ENTITY_INSTANCE: {InstanceCounts: &apigen.InstanceCounts{
			Total:       one(`SELECT COUNT(*) FROM scheduled_instances`),
			Reconciling: one(`SELECT COUNT(*) FROM scheduled_instances i WHERE i.state != ?`, final),
			Finalised:   one(`SELECT COUNT(*) FROM scheduled_instances i WHERE i.state = ? AND NOT `+deleted(`i.deployment_id`), final),
			Deleted:     one(`SELECT COUNT(*) FROM scheduled_instances i WHERE i.state = ? AND `+deleted(`i.deployment_id`), final),
		}},
		apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS: {InstanceStatusCounts: &apigen.InstanceStatusCounts{
			Total:     one(`SELECT COUNT(*) FROM scheduled_instance_status_history`),
			Latest:    one(`SELECT COUNT(*) `+statuses+`i.state != ? AND `+latest, final),
			Finalised: one(`SELECT COUNT(*) `+statuses+`i.state = ? AND NOT `+deleted(`i.deployment_id`), final),
			Deleted:   one(`SELECT COUNT(*) `+statuses+`i.state = ? AND `+deleted(`i.deployment_id`), final),
		}},
		apigen.CoreEntityType_CORE_ENTITY_NODE: {NodeCounts: &apigen.NodeCounts{
			Total: one(`SELECT COUNT(*) FROM nodes`), Reconciling: one(`SELECT COUNT(*) FROM nodes`),
		}},
		apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS: {NodeStatusCounts: &apigen.NodeStatusCounts{
			Total: one(`SELECT COUNT(*) FROM node_observed_status_history`), Latest: one(`SELECT COUNT(DISTINCT node_id) FROM node_observed_status_history`),
		}},
		apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS: {NodeStatusCounts: &apigen.NodeStatusCounts{
			Total: one(`SELECT COUNT(*) FROM node_reported_status_history`), Latest: one(`SELECT COUNT(DISTINCT node_id) FROM node_reported_status_history`),
		}},
	}
	for typ, tables := range map[apigen.CoreEntityType][2]string{
		apigen.CoreEntityType_CORE_ENTITY_SECRET: {"secrets", "secret_versions"},
		plainType:                                {"configs", "config_versions"},
		apigen.CoreEntityType_CORE_ENTITY_ASSET:  {"assets", "asset_versions"},
	} {
		pruned := prunedOf(typ)
		want[typ] = apigen.StateLeafValueOneof{ValueCounts: &apigen.ValueCounts{
			Total: one(`SELECT COUNT(*) FROM `+tables[0]) + pruned.Entities, Pruned: pruned.Entities,
			VersionsTotal: one(`SELECT COUNT(*) FROM `+tables[1]) + pruned.Versions, VersionsPruned: pruned.Versions,
		}}
	}
	for typ, table := range map[apigen.CoreEntityType]string{
		apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY:       "value_directories",
		apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY:       "asset_directories",
		apigen.CoreEntityType_CORE_ENTITY_USER:                  "users",
		apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT: "acme_issuance_attempts",
		apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT:        "secret_keyslots",
		apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY:              "root_keys",
		apigen.CoreEntityType_CORE_ENTITY_USER_SESSION:          "user_sessions",
		apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION:         "agent_sessions",
		apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE:  "agent_session_invites",
	} {
		pruned := prunedOf(typ).Entities
		want[typ] = apigen.StateLeafValueOneof{Counts: &apigen.EntityCounts{Total: one(`SELECT COUNT(*) FROM `+table) + pruned, Pruned: pruned}}
	}
	for typ, table := range map[apigen.CoreEntityType]string{
		apigen.CoreEntityType_CORE_ENTITY_SPACE: "spaces",
		policyType:                              "network_policies",
		apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY: "space_domain_policies",
		apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY:  "node_access_policies",
		apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG:       "system_config",
	} {
		held, pruned := one(`SELECT COUNT(*) FROM `+table), prunedOf(typ).Entities
		want[typ] = apigen.StateLeafValueOneof{ReconcilingCounts: &apigen.ReconcilingEntityCounts{Total: held + pruned, Reconciling: held, Pruned: pruned}}
	}
	s.View(func() {
		trees := s.Trees()
		var inForce uint64
		applied := map[uint64]struct{}{}
		for _, g := range trees.Grants {
			if g.Disabled {
				continue
			}
			inForce++
			if template := g.Grant.Value.Template; template != nil && trees.Templates[template.TemplateID] != nil {
				applied[template.TemplateID] = struct{}{}
			}
		}
		grants, templates := uint64(len(trees.Grants)), uint64(len(trees.Templates))
		if inForce == 0 || inForce == grants || len(applied) == 0 || uint64(len(applied)) == templates {
			t.Fatalf("the scenario does not hold a grant in force, a disabled grant, a template in use and an unused template: %d of %d grants, %d of %d templates", inForce, grants, len(applied), templates)
		}
		for typ, counted := range map[apigen.CoreEntityType][2]uint64{
			apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:          {grants, inForce},
			apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE: {templates, uint64(len(applied))},
		} {
			pruned := prunedOf(typ).Entities
			want[typ] = apigen.StateLeafValueOneof{ReconcilingCounts: &apigen.ReconcilingEntityCounts{Total: counted[0] + pruned, Reconciling: counted[1], Pruned: pruned}}
		}
		d, i, st := want[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT].DeploymentCounts, want[apigen.CoreEntityType_CORE_ENTITY_INSTANCE].InstanceCounts, want[apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS].InstanceStatusCounts
		if d.Reconciling == 0 || d.Deleted == 0 || d.VersionsReconciling == 0 || d.VersionsDeleted == 0 || d.VersionsTotal == d.VersionsReconciling+d.VersionsDeleted ||
			i.Reconciling == 0 || i.Finalised == 0 || i.Deleted == 0 || st.Latest == 0 || st.Finalised == 0 || st.Deleted == 0 || st.Total == st.Latest+st.Finalised+st.Deleted {
			t.Fatalf("the scenario does not hold every class of a deployment, its versions, its instances and their statuses: %+v %+v %+v", d, i, st)
		}
		for _, typ := range pq.ReducedTypes() {
			got := countLeaf(t, trees.Forest, typ)
			if v := got.ValueCounts; v != nil {
				v.Reconciling, v.VersionsReconciling = 0, 0
			}
			if expected, checked := want[typ]; checked && !reflect.DeepEqual(got, expected) {
				t.Fatalf("the count of %v is %s, the tables hold %s", typ, erru.Must(got.MarshalJSON()), erru.Must(expected.MarshalJSON()))
			}
		}
		for typ := range want {
			if other := treeOf(typ) ^ statetree.Core ^ statetree.Reported; trees.Forest.Has(statetree.Counts(other, typ)) {
				t.Fatalf("the count of %v is in the tree of the other stream", typ)
			}
		}
		checkCountsAgainstAStart(t, s, "the scenario")
	})
}

// A version of a value is reconciling while a version of a deployment the
// cluster is reconciled against pins it, and a value while one of its
// versions is. A delete prunes the value with its versions and leaves the
// totals. Each step is compared with the counts a start builds.
func TestAValueIsReconcilingWhileAVersionOfItIsPinned(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	ctx := apigen.Context{}
	secretType, plainType := apigen.CoreEntityType_CORE_ENTITY_SECRET, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	check := func(step string, secret, plain apigen.ValueCounts) {
		t.Helper()
		s.View(func() {
			for typ, want := range map[apigen.CoreEntityType]apigen.ValueCounts{secretType: secret, plainType: plain} {
				if got := countLeaf(t, s.Trees().Forest, typ).ValueCounts; !reflect.DeepEqual(*got, want) {
					t.Fatalf("%s: the counts of %v are %+v, want %+v", step, typ, *got, want)
				}
			}
			checkCountsAgainstAStart(t, s, step)
		})
	}
	counts := func(total, reconciling, pruned, versions, versionsReconciling, versionsPruned uint64) apigen.ValueCounts {
		return apigen.ValueCounts{Total: total, Reconciling: reconciling, Pruned: pruned, VersionsTotal: versions, VersionsReconciling: versionsReconciling, VersionsPruned: versionsPruned}
	}
	node := testNode(s, "primary")
	secret := createSecretForTest(s, "token")
	appendSecretVersionForTest(s, secret, []byte{2})
	appendSecretVersionForTest(s, secret, []byte{3})
	plain := createPlainValueForTest(s, "config", "one")
	writePlainValueForTest(s, plain, pq.Update, "two")
	check("no deployment pins a version", counts(1, 0, 0, 3, 0, 0), counts(1, 0, 0, 2, 0, 0))

	pinning := func(secretVersion uint32) *apigen.DeploymentSpec {
		return envRefSpec(map[string]apigen.ValueRef{"CONFIG": {ID: plain, Version: 2}}, map[string]apigen.ValueRef{"TOKEN": {ID: secret, Version: secretVersion}})
	}
	d := mustCreateDeploymentForNodeRunning(s, ctx, 1, "app", node.ID, true, pinning(1))
	check("the current version pins a version of each", counts(1, 1, 0, 3, 1, 0), counts(1, 1, 0, 2, 1, 0))

	run := createInstanceForTest(s, d.Deployment.ID, d.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	updateDeploymentSpec(s, ctx, d.Deployment.ID, pinning(2))
	check("an instance still runs the version before", counts(1, 1, 0, 3, 2, 0), counts(1, 1, 0, 2, 1, 0))

	setInstanceState(s, run.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	check("the instance is final", counts(1, 1, 0, 3, 1, 0), counts(1, 1, 0, 2, 1, 0))

	appendSecretVersionForTest(s, secret, []byte{4})
	writePlainValueForTest(s, plain, pq.Update, "three")
	check("each value has a later version that nothing pins", counts(1, 1, 0, 4, 1, 0), counts(1, 1, 0, 3, 1, 0))

	deleteDeployment(s, ctx, d.Deployment.ID)
	check("the deployment is deleted", counts(1, 0, 0, 4, 0, 0), counts(1, 0, 0, 3, 0, 0))

	writePlainValueForTest(s, plain, pq.Delete, "")
	check("the plain value is deleted", counts(1, 0, 0, 4, 0, 0), counts(1, 0, 1, 3, 0, 3))
}
