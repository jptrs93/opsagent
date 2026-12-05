package grants

import (
	"bytes"
	"context"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/authz"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

// The builtins shipped before host permissions existed. Keep this independent
// of BuiltinTemplates so the test exercises upgrading a persisted old policy.
func builtinBeforeHostPermissions(operatorSpaces, agentSpaces apigen.AuthzTemplateSpaceSelector) *apigen.AuthzGrantTemplateSpec {
	return &apigen.AuthzGrantTemplateSpec{Rules: []apigen.AuthzTemplateRule{
		templateRule(authz.Allow(false), apigen.AuthzTemplateSelector{
			Permissions: authz.TemplatePermissions(authz.AllVerbsExcluding()),
			Spaces:      operatorSpaces,
			EntityTypes: authz.TemplateEntityTypes(authz.AllEntityTypesExcluding()),
			EntityRefs:  authz.TemplateEntityRefs(authz.AllEntityRefs()),
		}),
		templateRule(authz.Allow(true), apigen.AuthzTemplateSelector{
			Permissions: authz.TemplatePermissions(authz.AllVerbsExcluding(apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS)),
			Spaces:      agentSpaces,
			EntityTypes: authz.TemplateEntityTypes(authz.AllEntityTypesExcluding(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET)),
			EntityRefs:  authz.TemplateEntityRefs(authz.AllEntityRefs()),
		}),
		templateRule(authz.Allow(true), apigen.AuthzTemplateSelector{
			Permissions: authz.TemplatePermissions(authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzVerb_AUTHZ_VERB_CREATE)),
			Spaces:      agentSpaces,
			EntityTypes: authz.TemplateEntityTypes(authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET)),
			EntityRefs:  authz.TemplateEntityRefs(authz.AllEntityRefs()),
		}),
	}}
}

func TestBuiltinHostAccessUpgrade(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	cluster := builtinBeforeHostPermissions(authz.TemplateSpaces(authz.AllSpacesExcluding()), authz.TemplateSpaces(authz.AllSpacesExcluding(0)))
	space := builtinBeforeHostPermissions(authz.TemplateSpacesArgument(1), authz.TemplateSpacesArgument(1))
	space.Arguments = []apigen.AuthzTemplateArgument{spaceArg(1, "spaces")}
	for _, old := range []struct {
		id       uint64
		name     string
		template *apigen.AuthzGrantTemplateSpec
	}{
		{authz.ClusterAdminTemplateID, "cluster_admin", cluster}, {authz.SpaceAdminTemplateID, "space_admin", space},
	} {
		if err := upsertBuiltinGrantTemplate(store, old.id, old.name, old.template.Encode()); err != nil {
			t.Fatal(err)
		}
	}
	seedUsers(t, store, 1, 2)
	if err := ensureBuiltinGrants(store); err != nil {
		t.Fatal(err)
	}
	for _, old := range []*apigen.AuthzGrant{
		{Users: authz.ExactUsers(1), Grant: templateSource(authz.ClusterAdminTemplateID)},
		{Users: authz.ExactUsers(2), Grant: templateSource(authz.SpaceAdminTemplateID, spaceBinding(1, 2))},
	} {
		if _, err := insertGrant(store, apigen.RootKeyAuthor(), old); err != nil {
			t.Fatal(err)
		}
	}
	grantsBefore, err := store.Queries().ListAuthzGrants(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	templatesBefore, err := store.Queries().ListAuthzGrantTemplates(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	blockBefore, err := store.Queries().LastBlockSeq(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}

	store = statetest.Open(dbPath)
	svc := mustOpen(t, store)
	assertHostAccessDefaults(t, svc)
	grantsAfter, err := store.Queries().ListAuthzGrants(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(grantsBefore, grantsAfter) {
		t.Fatal("upgrade rewrote existing grants")
	}
	updated, err := store.Queries().ListAuthzGrantTemplates(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if len(updated) != 2 || len(templatesBefore) != 2 {
		t.Fatalf("templates = %d, want 2", len(updated))
	}
	for i, row := range updated {
		before := templatesBefore[i]
		if row.ID != before.ID || row.Meta.BlockSeq() <= blockBefore || row.Meta.CreatedTime != before.Meta.CreatedTime || !row.Builtin || bytes.Equal(row.DataBlob, before.DataBlob) {
			t.Fatalf("template %d: %+v after %+v, want one update keeping the creation time", row.ID, row, before)
		}
		if m, err := store.Queries().LatestMutation(context.Background(), apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, row.ID); err != nil || m.Kind() != apigen.MutationKind_MUTATION_KIND_UPDATE {
			t.Fatalf("template %d: newest logged mutation %v %v, want an update", row.ID, m, err)
		}
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}

	store = statetest.Open(dbPath)
	defer store.Close()
	svc = mustOpen(t, store)
	assertHostAccessDefaults(t, svc)
	again, err := store.Queries().ListAuthzGrantTemplates(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(updated, again) {
		t.Fatal("second startup wrote the templates again")
	}
}

func assertHostAccessDefaults(t *testing.T, svc *Service) {
	t.Helper()
	for _, user := range []uint64{1, 2} {
		for _, delegated := range []bool{false, true} {
			for _, space := range []uint64{0, 2, 3} {
				for _, verb := range []apigen.AuthzVerb{apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS, apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK, apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS} {
					req := authz.RequestedAccess{Verb: verb, SpaceID: space, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, EntityID: 7, Delegated: delegated}
					want := user == 1 && !delegated
					if got := svc.HasAccess(user, req); got != want {
						t.Fatalf("user %d access %+v = %v, want %v", user, req, got, want)
					}
				}
			}
			if !svc.HasAccess(user, authz.RequestedAccess{Verb: apigen.AuthzVerb_AUTHZ_VERB_UPDATE, SpaceID: 2,
				EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, EntityID: 7, Delegated: delegated}) {
				t.Fatalf("user %d delegated=%v lost ordinary deployment updates", user, delegated)
			}
		}
	}
}
