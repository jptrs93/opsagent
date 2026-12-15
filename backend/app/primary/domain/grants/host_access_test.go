package grants

import (
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/authz"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestBuiltinHostAccessDefaults(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	seedUsers(t, store, 1, 2)
	for _, grant := range []*apigen.AuthzGrant{
		{Users: authz.ExactUsers(1), Grant: templateSource(authz.ClusterAdminTemplateID)},
		{Users: authz.ExactUsers(2), Grant: templateSource(authz.SpaceAdminTemplateID, spaceBinding(1, 2))},
	} {
		if _, err := insertGrant(store, apigen.RootKeyAuthor(0), grant); err != nil {
			t.Fatal(err)
		}
	}
	assertHostAccessDefaults(t, Open(store))
}

func assertHostAccessDefaults(t *testing.T, svc *Service) {
	t.Helper()
	for _, user := range []uint64{1, 2} {
		for _, delegated := range []bool{false, true} {
			for _, space := range []uint64{0, 2, 3} {
				for _, verb := range []apigen.AuthzVerb{apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS, apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK, apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS} {
					req := authz.RequestedAccess{Verb: verb, SpaceID: space, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, EntityID: 7, Delegated: delegated}
					want := user == 1 && !delegated && space != 0
					if got := svc.HasAccess(authz.User(user), req); got != want {
						t.Fatalf("user %d access %+v = %v, want %v", user, req, got, want)
					}
				}
			}
			if !svc.HasAccess(authz.User(user), authz.RequestedAccess{Verb: apigen.AuthzVerb_AUTHZ_VERB_UPDATE, SpaceID: 2,
				EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, EntityID: 7, Delegated: delegated}) {
				t.Fatalf("user %d delegated=%v lost ordinary deployment updates", user, delegated)
			}
		}
	}
}
