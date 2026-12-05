package grants

import (
	"errors"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/authz"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func minimalTemplateSpec() *apigen.AuthzGrantTemplateSpec {
	return &apigen.AuthzGrantTemplateSpec{Rules: []apigen.AuthzTemplateRule{templateRule(authz.Allow(false), anyTemplateSelector())}}
}

func TestAuthzStoreRoundTrip(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)

	seedUsers(t, store, 7, 8)
	svc, err := Open(store)
	if err != nil {
		t.Fatalf("authz.Open: %v", err)
	}
	viewSel := spacesArgTemplateSelector(1)
	viewSel.Permissions = authz.TemplatePermissions(authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW))
	created, err := svc.CreateGrantTemplate("deployer", spacesTemplate(1, templateRule(authz.Allow(false), viewSel)), apigen.UserAuthor(1))
	if err != nil {
		t.Fatalf("CreateGrantTemplate: %v", err)
	}
	if created.ID <= authz.SpaceAdminTemplateID {
		t.Fatalf("custom template id %d should follow the seeded builtins", created.ID)
	}
	grant, err := svc.CreateGrant(templateGrant(7, created.ID, spaceBinding(1, 2)), apigen.UserAuthor(1))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if _, err := svc.CreateGrant(templateGrant(8, authz.ClusterAdminTemplateID), apigen.UserAuthor(1)); err != nil {
		t.Fatalf("CreateGrant builtin: %v", err)
	}
	rule, err := createRuleForAll(svc, "no_reveal_space_2", denyRule(false, apigen.AuthzSelector{
		Permissions: authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_REVEAL),
		Spaces:      authz.ExactSpaces(2),
		EntityTypes: authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET),
		EntityRefs:  authz.AllEntityRefs(),
	}), apigen.UserAuthor(1))
	if err != nil {
		t.Fatalf("create grant for all users: %v", err)
	}
	if err := store.Close(); err != nil {
		t.Fatalf("Close: %v", err)
	}

	store = statetest.Open(dbPath)
	defer store.Close()
	svc, err = Open(store)
	if err != nil {
		t.Fatalf("authz.Open after reopen: %v", err)
	}
	req := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_VIEW,
		SpaceID:    2,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT,
		EntityID:   4,
	}
	if !svc.HasAccess(7, req) {
		t.Fatal("template grant should survive a database reopen")
	}
	other := req
	other.SpaceID = 3
	if svc.HasAccess(7, other) {
		t.Fatal("reopen must not widen access")
	}
	if !svc.HasAccess(8, other) {
		t.Fatal("cluster_admin grant should survive a database reopen")
	}
	reveal := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_REVEAL,
		SpaceID:    2,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET,
		EntityID:   4,
	}
	if svc.HasAccess(8, reveal) {
		t.Fatal("the grant for all users should survive a database reopen")
	}
	if err := svc.DeleteGrant(rule.ID, apigen.RootKeyAuthor()); err != nil {
		t.Fatalf("DeleteGrant: %v", err)
	}
	if !svc.HasAccess(8, reveal) {
		t.Fatal("deleting the grant should restore cluster_admin access")
	}
	got, err := svc.Grant(grant.ID)
	if err != nil {
		t.Fatalf("Grant: %v", err)
	}
	if tg := got.Grant.Value.Template; !authz.GrantSelects(got, 7) || authz.GrantSelects(got, 8) || tg == nil || tg.TemplateID != created.ID || len(tg.Args) != 1 {
		t.Fatalf("unexpected grant after reopen: %+v", got)
	}
	if row, err := store.Queries().GetAuthzGrant(t.Context(), grant.ID); err != nil || row.Meta.Authorship.User() != 1 || row.TemplateID != created.ID {
		t.Fatalf("grant row = %+v, %v, want the creating operator and the template id", row, err)
	}
	if err := svc.DeleteGrant(grant.ID, apigen.RootKeyAuthor()); err != nil {
		t.Fatalf("DeleteGrant: %v", err)
	}
	if svc.HasAccess(7, req) {
		t.Fatal("deleted grant should drop access")
	}
	if err := svc.DeleteGrantTemplate(created.ID, apigen.RootKeyAuthor()); err != nil {
		t.Fatalf("DeleteGrantTemplate: %v", err)
	}
	if _, err := svc.CreateGrantTemplate("deployer", minimalTemplateSpec(), apigen.UserAuthor(1)); err != nil {
		t.Fatalf("name should be reusable after delete: %v", err)
	}
}

func TestDeleteAuthzRowsThroughStore(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	seedUsers(t, store, 7)

	templateID, err := insertGrantTemplate(store, apigen.RootKeyAuthor(), GrantTemplateRow{Name: "plain", Blob: minimalTemplateSpec().Encode()})
	if err != nil {
		t.Fatalf("insertGrantTemplate: %v", err)
	}
	grantID, err := insertGrant(store, apigen.RootKeyAuthor(), &apigen.AuthzGrant{Users: authz.ExactUsers(7), Grant: templateSource(templateID)})
	if err != nil {
		t.Fatalf("insertGrant: %v", err)
	}
	if _, err := insertGrant(store, apigen.RootKeyAuthor(), &apigen.AuthzGrant{Users: authz.ExactUsers(70), Grant: templateSource(templateID)}); !errors.Is(err, authz.ErrInvalid) {
		t.Fatalf("a grant for a user that does not exist: got %v, want ErrInvalid", err)
	}
	if err := deleteGrant(store, apigen.RootKeyAuthor(), grantID); err != nil {
		t.Fatalf("deleteGrant: %v", err)
	}
	if err := deleteGrantTemplate(store, apigen.RootKeyAuthor(), templateID); err != nil {
		t.Fatalf("deleteGrantTemplate: %v", err)
	}
}

func TestBuiltinGrantIsWrittenOnceAndRepaired(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	if _, err := Open(store); err != nil {
		t.Fatalf("authz.Open: %v", err)
	}
	builtinRow := func() pq.AuthzGrantRow {
		t.Helper()
		rows, err := store.Queries().ListAuthzGrants(t.Context())
		if err != nil {
			t.Fatal(err)
		}
		if len(rows) != 1 || rows[0].Builtin != apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY || rows[0].Name != authz.UserVisibilityGrantName {
			t.Fatalf("grant rows: %+v, want the one builtin grant", rows)
		}
		return rows[0]
	}
	seeded := builtinRow()
	drifted, err := pq.AuthzGrantEntity(seeded)
	if err != nil {
		t.Fatal(err)
	}
	drifted.Disabled = true
	drifted.Grant = ruleSource(allowRule(false, anySelector()))
	if err := updateGrant(store, apigen.UserAuthor(5), seeded.ID, 0, &drifted); err != nil {
		t.Fatal(err)
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}

	store = statetest.Open(dbPath)
	defer store.Close()
	svc, err := Open(store)
	if err != nil {
		t.Fatalf("authz.Open after an edit: %v", err)
	}
	repaired := builtinRow()
	if repaired.ID != seeded.ID || repaired.Disabled || repaired.Meta.CreatedTime != seeded.Meta.CreatedTime {
		t.Fatalf("repaired builtin grant: %+v after %+v", repaired, seeded)
	}
	want := authz.BuiltinGrants()[0]
	got := builtinGrant(t, svc)
	if !authz.SameGrantDefinition(got, &want) {
		t.Fatalf("the builtin grant was not returned to the shipped definition: %+v", got)
	}
	if _, err := Open(store); err != nil {
		t.Fatal(err)
	}
	if again := builtinRow(); again.Meta.BlockSeq() != repaired.Meta.BlockSeq() {
		t.Fatalf("a second open wrote the builtin grant again: block %d after %d", again.Meta.BlockSeq(), repaired.Meta.BlockSeq())
	}
}

func TestAuthzWriterPublicationMatchesPersistedRows(t *testing.T) {
	s := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer s.Close()
	sub, unsub := state.SubscribeBlocks(s)
	defer unsub()
	seedUsers(t, s, 7)
	<-sub
	check := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		statetest.AssertBlockMatchesLog(t, s, <-sub)
	}
	id, err := insertGrantTemplate(s, apigen.RootKeyAuthor(), GrantTemplateRow{Name: "template", Blob: minimalTemplateSpec().Encode()})
	check(err)
	check(updateGrantTemplate(s, apigen.UserAuthor(1), id, "renamed", minimalTemplateSpec().Encode()))
	rec := &apigen.AuthzGrant{Users: authz.ExactUsers(7), Grant: templateSource(id)}
	grant, err := insertGrant(s, apigen.UserAuthor(1), rec)
	check(err)
	rec.Name = apigen.Some("named")
	rec.Users = authz.AllUsersExcluding(7)
	rec.Disabled = true
	check(updateGrant(s, apigen.UserAuthor(1), grant, 0, rec))
	check(deleteGrant(s, apigen.RootKeyAuthor(), grant))
	check(deleteGrantTemplate(s, apigen.RootKeyAuthor(), id))
}
