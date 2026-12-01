package webuihandler

import (
	"context"
	"errors"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func newAccessTestHandler(t *testing.T) (*Handler, apigen.Context) {
	t.Helper()
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { store.Close() })
	authzService, err := authz.Open(store)
	if err != nil {
		t.Fatalf("authz.Open: %v", err)
	}
	for id, name := range map[uint64]string{1: "operator", 3: "three", 7: "seven", 8: "eight"} {
		users.Write(store, &apigen.User{ID: id, Name: apigen.Some(name)})
	}
	if _, err := authzService.CreateGrant(clusterAdminGrant(1), 0); err != nil {
		t.Fatalf("seed admin grant: %v", err)
	}
	h := &Handler{Store: store, Queries: store.Queries(), Authz: authzService}
	ctx := apigen.Context{Ctx: context.Background(), User: &apigen.User{ID: 1, Name: apigen.Some("operator")}}
	return h, ctx
}

func anyTemplateSelector() apigen.AuthzTemplateSelector {
	return templateSelectorOf(anySelector())
}

func templateSelectorOf(sel apigen.AuthzSelector) apigen.AuthzTemplateSelector {
	return apigen.AuthzTemplateSelector{
		Permissions: apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Selector: &sel.Permissions}},
		Spaces:      apigen.AuthzTemplateSpaceSelector{Value: apigen.AuthzTemplateSpaceSelectorValueOneof{Selector: &sel.Spaces}},
		EntityTypes: apigen.AuthzTemplateEntityTypeSelector{Value: apigen.AuthzTemplateEntityTypeSelectorValueOneof{Selector: &sel.EntityTypes}},
		EntityRefs:  apigen.AuthzTemplateEntityRefSelector{Value: apigen.AuthzTemplateEntityRefSelectorValueOneof{Selector: &sel.EntityRefs}},
	}
}

func templateRules(rules ...apigen.AuthzTemplateRule) apigen.AuthzGrantTemplateSpec {
	return apigen.AuthzGrantTemplateSpec{Rules: rules}
}

func allowTemplateRule(sel apigen.AuthzSelector) apigen.AuthzTemplateRule {
	return apigen.AuthzTemplateRule{Effect: allowEffect(true), Selector: templateSelectorOf(sel)}
}

func TestAccessGrantTemplateCRUD(t *testing.T) {
	h, ctx := newAccessTestHandler(t)

	listed, err := h.PostV1AccessGrantTemplatesList(ctx)
	if err != nil {
		t.Fatalf("list: %v", err)
	}
	if len(listed.Items) != 2 {
		t.Fatalf("expected the 2 builtins, got %d", len(listed.Items))
	}

	viewer := anySelector()
	viewer.Permissions = exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW)
	created, err := h.accessGrantTemplatesCreate(ctx, &apigen.AuthzGrantTemplateCreateRequest{
		Name: "viewer",
		Spec: templateRules(allowTemplateRule(viewer)),
	})
	if err != nil {
		t.Fatalf("create: %v", err)
	}
	if created.ID <= authz.SpaceAdminTemplateID {
		t.Fatalf("unexpected created template: %+v", created)
	}

	if _, err := h.accessGrantTemplatesCreate(ctx, &apigen.AuthzGrantTemplateCreateRequest{
		Name: "viewer",
		Spec: templateRules(allowTemplateRule(anySelector())),
	}); !errors.Is(err, AccessNameTakenErr) {
		t.Fatalf("duplicate name should map to AccessNameTakenErr, got %v", err)
	}

	if _, err := h.accessGrantTemplatesCreate(ctx, &apigen.AuthzGrantTemplateCreateRequest{
		Name: "empty",
		Spec: apigen.AuthzGrantTemplateSpec{},
	}); err == nil {
		t.Fatal("template without rules should be rejected")
	} else if apiErr, ok := err.(apigen.ApiErr); !ok || apiErr.Code != 400 {
		t.Fatalf("validation failure should map to a 400 ApiErr, got %v", err)
	}

	viewerPlus := anySelector()
	viewerPlus.Permissions = exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS)
	updated, err := h.accessGrantTemplatesUpdate(ctx, &apigen.AuthzGrantTemplateUpdateRequest{
		ID:   created.ID,
		Name: "viewer_plus",
		Spec: templateRules(allowTemplateRule(viewerPlus)),
	})
	if err != nil {
		t.Fatalf("update: %v", err)
	}
	if updated.Name != "viewer_plus" {
		t.Fatalf("update did not apply: %+v", updated)
	}

	if _, err := h.accessGrantTemplatesUpdate(ctx, &apigen.AuthzGrantTemplateUpdateRequest{
		ID:   authz.ClusterAdminTemplateID,
		Name: "cluster_admin",
		Spec: templateRules(allowTemplateRule(anySelector())),
	}); !errors.Is(err, AccessBuiltinErr) {
		t.Fatalf("builtin update should map to AccessBuiltinErr, got %v", err)
	}

	if err := h.PostV1AccessGrantTemplatesDelete(ctx, &apigen.AuthzGrantTemplateDeleteRequest{ID: authz.ClusterAdminTemplateID}); !errors.Is(err, AccessBuiltinErr) {
		t.Fatalf("builtin delete should map to AccessBuiltinErr, got %v", err)
	}
	if err := h.PostV1AccessGrantTemplatesDelete(ctx, &apigen.AuthzGrantTemplateDeleteRequest{ID: created.ID}); err != nil {
		t.Fatalf("delete: %v", err)
	}
	if err := h.PostV1AccessGrantTemplatesDelete(ctx, &apigen.AuthzGrantTemplateDeleteRequest{ID: created.ID}); !errors.Is(err, AccessNotFoundErr) {
		t.Fatalf("second delete should map to AccessNotFoundErr, got %v", err)
	}
}

func TestAccessGrantCRUD(t *testing.T) {
	h, ctx := newAccessTestHandler(t)

	grant, err := h.accessGrantsCreate(ctx, &apigen.AuthzGrantCreateRequest{
		Users: authz.ExactUsers(7),
		Grant: templateSource(authz.SpaceAdminTemplateID, spaceBinding(1, 2)),
	})
	if err != nil {
		t.Fatalf("create template grant: %v", err)
	}
	if grant.ID == 0 || !authz.GrantSelects(grant, 7) || grant.Name.Present {
		t.Fatalf("grant = %+v", grant)
	}

	if _, err := h.accessGrantsCreate(ctx, &apigen.AuthzGrantCreateRequest{
		Users: authz.ExactUsers(7),
		Grant: templateSource(authz.SpaceAdminTemplateID),
	}); err == nil {
		t.Fatal("missing bindings should be rejected")
	} else if apiErr, ok := err.(apigen.ApiErr); !ok || apiErr.Code != 400 {
		t.Fatalf("missing bindings should map to a 400 ApiErr, got %v", err)
	}
	if _, err := h.accessGrantsCreate(ctx, &apigen.AuthzGrantCreateRequest{
		Users: authz.ExactUsers(70),
		Grant: templateSource(authz.SpaceAdminTemplateID, spaceBinding(1, 2)),
	}); err == nil {
		t.Fatal("a grant for a user that does not exist should be rejected")
	} else if apiErr, ok := err.(apigen.ApiErr); !ok || apiErr.Code != 400 {
		t.Fatalf("an unknown user should map to a 400 ApiErr, got %v", err)
	}

	directSel := anySelector()
	directSel.Permissions = exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW)
	directSel.Spaces = exactSpaces(3)
	direct, err := h.accessGrantsCreate(ctx, &apigen.AuthzGrantCreateRequest{
		Name:  apigen.Some("view_three"),
		Users: authz.ExactUsers(7),
		Grant: ruleSource(allowRule(directSel)),
	})
	if err != nil {
		t.Fatalf("create direct grant: %v", err)
	}
	if _, err := h.accessGrantsCreate(ctx, &apigen.AuthzGrantCreateRequest{
		Name:  apigen.Some("view_three"),
		Users: authz.ExactUsers(8),
		Grant: ruleSource(allowRule(directSel)),
	}); !errors.Is(err, AccessGrantNameTakenErr) {
		t.Fatalf("a second grant by the same name: got %v, want AccessGrantNameTakenErr", err)
	}

	if listed := h.Authz.Grants(); len(listed) != 4 {
		t.Fatalf("expected the builtin grant and the seeded admin grant plus 2 created, got %d", len(listed))
	}

	row, err := h.Queries.GetAuthzGrant(ctx, direct.ID)
	if err != nil {
		t.Fatal(err)
	}
	update := &apigen.AuthzGrantUpdateRequest{
		ID: direct.ID, ExpectedSeq: row.Seq - 1, Name: apigen.Some("view_three"), Disabled: true,
		Users: authz.ExactUsers(7, 8), Grant: ruleSource(allowRule(directSel)),
	}
	if _, err := h.PostV1AccessGrantsUpdate(ctx, update); !errors.Is(err, AccessGrantVersionConflictErr) {
		t.Fatalf("update with a stale expected_seq: got %v, want AccessGrantVersionConflictErr", err)
	}
	update.ExpectedSeq = row.Seq
	written, err := h.PostV1AccessGrantsUpdate(ctx, update)
	if err != nil {
		t.Fatalf("update: %v", err)
	}
	if got := grantOf(written); got == nil || !got.Disabled || !authz.GrantSelects(got, 8) || got.ID != direct.ID {
		t.Fatalf("updated grant = %+v", got)
	}
	if m := writtenMutation(written, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT); m.Kind() != apigen.AuthzVerb_AUTHZ_VERB_UPDATE {
		t.Fatalf("update receipt carries verb %v", m.Kind())
	}

	if err := h.PostV1AccessGrantsDelete(ctx, &apigen.AuthzGrantDeleteRequest{ID: direct.ID}); err != nil {
		t.Fatalf("delete: %v", err)
	}
	if err := h.PostV1AccessGrantsDelete(ctx, &apigen.AuthzGrantDeleteRequest{ID: direct.ID}); !errors.Is(err, AccessNotFoundErr) {
		t.Fatalf("second delete should map to AccessNotFoundErr, got %v", err)
	}
}

func TestAccessGrantForAllUsersAndBuiltin(t *testing.T) {
	h, ctx := newAccessTestHandler(t)

	noReveal := anySelector()
	noReveal.Permissions = exactVerbs(apigen.AuthzVerb_AUTHZ_VERB_REVEAL)
	noReveal.EntityTypes = exactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET)
	rule, err := h.accessGrantsCreate(ctx, &apigen.AuthzGrantCreateRequest{
		Name:  apigen.Some("no_reveal"),
		Users: authz.AllUsersExcluding(8),
		Grant: ruleSource(denyRule(noReveal)),
	})
	if err != nil {
		t.Fatalf("create: %v", err)
	}
	if !authz.GrantSelects(rule, 7) || authz.GrantSelects(rule, 8) {
		t.Fatalf("grant for all users but 8 = %+v", rule)
	}

	targetsAccess := anySelector()
	targetsAccess.EntityTypes = exactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS)
	if _, err := h.accessGrantsCreate(ctx, &apigen.AuthzGrantCreateRequest{
		Name:  apigen.Some("targets_access"),
		Users: authz.AllUsersExcluding(),
		Grant: ruleSource(denyRule(targetsAccess)),
	}); err == nil {
		t.Fatal("a deny rule on the access entity should be rejected")
	} else if apiErr, ok := err.(apigen.ApiErr); !ok || apiErr.Code != 400 {
		t.Fatalf("validation failure should map to a 400 ApiErr, got %v", err)
	}

	listed, err := h.PostV1AccessGrantsList(ctx)
	if err != nil {
		t.Fatalf("list: %v", err)
	}
	if len(listed.Items) != 3 {
		t.Fatalf("an access manager lists the builtin grant, the admin grant and 1 created, got %d", len(listed.Items))
	}
	var builtin *apigen.AuthzGrant
	for i := range listed.Items {
		if listed.Items[i].Builtin == apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY {
			builtin = &listed.Items[i]
		}
	}
	if builtin == nil {
		t.Fatalf("no builtin grant in %+v", listed.Items)
	}
	plain := apigen.Context{Ctx: context.Background(), User: &apigen.User{ID: 7}}
	own, err := h.PostV1AccessGrantsList(plain)
	if err != nil {
		t.Fatalf("list as a user without access management: %v", err)
	}
	if len(own.Items) != 2 {
		t.Fatalf("user 7 lists the grants that select it, got %+v", own.Items)
	}
	excluded, err := h.PostV1AccessGrantsList(apigen.Context{Ctx: context.Background(), User: &apigen.User{ID: 8}})
	if err != nil || len(excluded.Items) != 1 || excluded.Items[0].ID != builtin.ID {
		t.Fatalf("user 8 lists %+v, %v, want the builtin grant alone", excluded, err)
	}

	if err := h.PostV1AccessGrantsDelete(ctx, &apigen.AuthzGrantDeleteRequest{ID: builtin.ID}); !errors.Is(err, AccessBuiltinGrantErr) {
		t.Fatalf("deleting the builtin grant: got %v, want AccessBuiltinGrantErr", err)
	}
	edit := &apigen.AuthzGrantUpdateRequest{ID: builtin.ID, Name: builtin.Name, Users: authz.ExactUsers(7), Grant: builtin.Grant}
	if _, err := h.PostV1AccessGrantsUpdate(ctx, edit); !errors.Is(err, AccessBuiltinGrantErr) {
		t.Fatalf("editing the builtin grant: got %v, want AccessBuiltinGrantErr", err)
	}
	edit.Users, edit.Disabled = builtin.Users, true
	if _, err := h.PostV1AccessGrantsUpdate(ctx, edit); !errors.Is(err, AccessBuiltinGrantErr) {
		t.Fatalf("disabling the builtin grant: got %v, want AccessBuiltinGrantErr", err)
	}

	if err := h.PostV1AccessGrantsDelete(ctx, &apigen.AuthzGrantDeleteRequest{ID: rule.ID}); err != nil {
		t.Fatalf("delete: %v", err)
	}
}

func TestAccessChangeSubscription(t *testing.T) {
	h, ctx := newAccessTestHandler(t)

	sub, unsub := h.Store.SubscribeUpdates()
	defer unsub()

	if _, err := h.accessGrantsCreate(ctx, &apigen.AuthzGrantCreateRequest{
		Users: authz.ExactUsers(3),
		Grant: templateSource(authz.ClusterAdminTemplateID),
	}); err != nil {
		t.Fatalf("create grant: %v", err)
	}
	select {
	case update := <-sub:
		if len(update.Mutations) != 1 || update.Mutations[0].Type() != apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT || !authz.GrantSelects(update.Mutations[0].Entity().Value.AuthzGrant, 3) {
			t.Fatalf("expected grant transaction, got %+v", update)
		}
	default:
		t.Fatal("grant creation should notify subscribers")
	}
}
