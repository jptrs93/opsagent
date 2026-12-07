package grants

import (
	"context"
	"errors"
	"fmt"
	"path/filepath"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/authz"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func newTestStore(t *testing.T) *state.Engine {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { _ = store.Close() })
	seedUsers(t, store, 1, 2, 3, 4, 5, 6, 7, 8, 9)
	return store
}

func seedUsers(t *testing.T, store *state.Engine, ids ...uint64) {
	t.Helper()
	ctx := context.Background()
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		ms := make([]pq.Mutation, 0, len(ids))
		for _, id := range ids {
			ms = append(ms, pq.UserMutation(pq.Create, apigen.User{ID: id, Name: apigen.Some(fmt.Sprintf("user%d", id)), Status: apigen.UserStatus_USER_STATUS_ACTIVE}))
		}
		b.Apply(ctx, ms...)
		return nil
	})
	if err != nil {
		t.Fatalf("seed users: %v", err)
	}
}

func ruleSource(rule *apigen.AuthzRule) apigen.AuthzGrantSource {
	return apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: rule}}
}

func createRuleForAll(s *Service, name string, rule *apigen.AuthzRule, author apigen.Author) (*apigen.AuthzGrant, error) {
	g := &apigen.AuthzGrant{Users: authz.AllUsersExcluding(), Grant: ruleSource(rule)}
	if name != "" {
		g.Name = apigen.Some(name)
	}
	return s.CreateGrant(g, author)
}

func grantsForAll(s *Service) []*apigen.AuthzGrant {
	var out []*apigen.AuthzGrant
	for _, g := range s.Grants() {
		if g.Users.AllUsersExcluding.Present {
			out = append(out, g)
		}
	}
	return out
}

func exactGrants(s *Service, userID uint64) []*apigen.AuthzGrant {
	var out []*apigen.AuthzGrant
	for _, g := range s.GrantsForUser(userID) {
		if g.Users.ExactUsers.Present {
			out = append(out, g)
		}
	}
	return out
}

func builtinGrant(t *testing.T, s *Service) *apigen.AuthzGrant {
	t.Helper()
	for _, g := range s.Grants() {
		if g.Builtin == apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY {
			return g
		}
	}
	t.Fatal("no builtin user visibility grant")
	return nil
}

func mustOpen(t *testing.T, store *state.Engine) *Service {
	t.Helper()
	return Open(store)
}

func deny(delegatedOnly bool) apigen.AuthzEffect {
	return apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Deny: &apigen.AuthzDeny{DelegatedOnly: delegatedOnly}}}
}

func anySelector() apigen.AuthzSelector {
	return apigen.AuthzSelector{
		Permissions: authz.AllVerbsExcluding(),
		Spaces:      authz.AllSpacesExcluding(),
		EntityTypes: authz.AllEntityTypesExcluding(),
		EntityRefs:  authz.AllEntityRefs(),
	}
}

func allowRule(delegationAllowed bool, sel apigen.AuthzSelector) *apigen.AuthzRule {
	return &apigen.AuthzRule{Effect: authz.Allow(delegationAllowed), Selector: sel}
}

func denyRule(delegatedOnly bool, sel apigen.AuthzSelector) *apigen.AuthzRule {
	return &apigen.AuthzRule{Effect: deny(delegatedOnly), Selector: sel}
}

func anyTemplateSelector() apigen.AuthzTemplateSelector {
	return apigen.AuthzTemplateSelector{
		Permissions: authz.TemplatePermissions(authz.AllVerbsExcluding()),
		Spaces:      authz.TemplateSpaces(authz.AllSpacesExcluding()),
		EntityTypes: authz.TemplateEntityTypes(authz.AllEntityTypesExcluding()),
		EntityRefs:  authz.TemplateEntityRefs(authz.AllEntityRefs()),
	}
}

func spacesArgTemplateSelector(argID uint32) apigen.AuthzTemplateSelector {
	sel := anyTemplateSelector()
	sel.Spaces = authz.TemplateSpacesArgument(argID)
	return sel
}

func templateRule(effect apigen.AuthzEffect, sel apigen.AuthzTemplateSelector) apigen.AuthzTemplateRule {
	return apigen.AuthzTemplateRule{Effect: effect, Selector: sel}
}

func spaceArg(id uint32, name string) apigen.AuthzTemplateArgument {
	return apigen.AuthzTemplateArgument{ID: id, Name: name, Kind: apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE}
}

func spacesTemplate(argID uint32, rules ...apigen.AuthzTemplateRule) *apigen.AuthzGrantTemplateSpec {
	return &apigen.AuthzGrantTemplateSpec{
		Arguments: []apigen.AuthzTemplateArgument{spaceArg(argID, "spaces")},
		Rules:     rules,
	}
}

func spaceBinding(argID uint32, ids ...uint64) apigen.AuthzArgumentBinding {
	return apigen.AuthzArgumentBinding{
		ArgumentID: argID,
		Values:     apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{Spaces: &apigen.AuthzSpaceValues{Values: ids}}},
	}
}

func templateSource(templateID uint64, args ...apigen.AuthzArgumentBinding) apigen.AuthzGrantSource {
	return apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: templateID, Args: args}}}
}

func templateGrant(userID, templateID uint64, args ...apigen.AuthzArgumentBinding) *apigen.AuthzGrant {
	return &apigen.AuthzGrant{Users: authz.ExactUsers(userID), Grant: templateSource(templateID, args...)}
}

func ruleGrant(userID uint64, rule *apigen.AuthzRule) *apigen.AuthzGrant {
	return &apigen.AuthzGrant{Users: authz.ExactUsers(userID), Grant: ruleSource(rule)}
}

func deploymentRef(id uint64) apigen.AuthzEntityRef { return authz.DeploymentRef(id) }

func exactRefs(refs ...apigen.AuthzEntityRef) apigen.AuthzEntityRefSelector {
	return apigen.AuthzEntityRefSelector{ExactEntityRefs: apigen.Some(apigen.AuthzEntityRefList{Values: refs})}
}

func viewDeployment(space uint64) authz.RequestedAccess {
	return authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_VIEW,
		SpaceID:    space,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT,
		EntityID:   7,
	}
}

func TestBuiltinsSeededAndListed(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	templates := s.GrantTemplates()
	if len(templates) != 2 {
		t.Fatalf("expected 2 builtin templates, got %d", len(templates))
	}
	if templates[0].Name != "cluster_admin" || !templates[0].Builtin || templates[0].ID != authz.ClusterAdminTemplateID {
		t.Fatalf("unexpected first template: %+v", templates[0])
	}
	if templates[1].Name != "space_admin" || templates[1].ID != authz.SpaceAdminTemplateID {
		t.Fatalf("unexpected second template: %+v", templates[1])
	}
}

func TestNoGrantsDeniesEverything(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if s.HasAccess(authz.User(1), viewDeployment(0)) {
		t.Fatal("user with no grants should have no access")
	}
}

func TestClusterAdminGrant(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	for _, req := range []authz.RequestedAccess{
		viewDeployment(0),
		viewDeployment(9),
		{Verb: apigen.AuthzVerb_AUTHZ_VERB_REVEAL, SpaceID: 3, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, EntityID: 12},
		{Verb: apigen.AuthzVerb_AUTHZ_VERB_CREATE, SpaceID: 1, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT},
	} {
		if !s.HasAccess(authz.User(1), req) {
			t.Fatalf("cluster_admin should allow %+v", req)
		}
	}
	if s.HasAccess(authz.User(2), viewDeployment(1)) {
		t.Fatal("grant must not leak to another user")
	}
	if s.HasAccess(authz.User(1), authz.RequestedAccess{SpaceID: 1, EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT}) {
		t.Fatal("unknown verb must never match")
	}
	if s.HasAccess(authz.User(1), authz.RequestedAccess{Verb: apigen.AuthzVerb_AUTHZ_VERB_VIEW, SpaceID: 1}) {
		t.Fatal("unknown entity type must never match")
	}
}

func TestSpaceAdminArgumentBinding(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(templateGrant(1, authz.SpaceAdminTemplateID, spaceBinding(1, 2, 3)), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if !s.HasAccess(authz.User(1), viewDeployment(2)) || !s.HasAccess(authz.User(1), viewDeployment(3)) {
		t.Fatal("bound spaces should be allowed")
	}
	if s.HasAccess(authz.User(1), viewDeployment(0)) || s.HasAccess(authz.User(1), viewDeployment(4)) {
		t.Fatal("unbound spaces should be denied")
	}
	delegated := viewDeployment(2)
	delegated.Delegated = true
	if !s.HasAccess(authz.User(1), delegated) {
		t.Fatal("delegated view in a bound space should be allowed")
	}
	reveal := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_REVEAL,
		SpaceID:    2,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET,
		EntityID:   4,
	}
	if !s.HasAccess(authz.User(1), reveal) {
		t.Fatal("direct reveal in a bound space should be allowed")
	}
	reveal.Delegated = true
	if s.HasAccess(authz.User(1), reveal) {
		t.Fatal("delegated reveal must be denied")
	}
	logs := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS,
		SpaceID:    2,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT,
		EntityID:   7,
	}
	if !s.HasAccess(authz.User(1), logs) {
		t.Fatal("direct view_logs in a bound space should be allowed")
	}
	logs.Delegated = true
	if s.HasAccess(authz.User(1), logs) {
		t.Fatal("delegated view_logs must be denied")
	}
}

func TestDirectRuleWithExclusion(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	sel := anySelector()
	sel.Spaces = authz.AllSpacesExcluding(0)
	if _, err := s.CreateGrant(ruleGrant(1, allowRule(false, sel)), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if s.HasAccess(authz.User(1), viewDeployment(0)) {
		t.Fatal("excluded space 0 should be denied")
	}
	if !s.HasAccess(authz.User(1), viewDeployment(1)) || !s.HasAccess(authz.User(1), viewDeployment(65535)) {
		t.Fatal("all other spaces should be allowed")
	}
}

func TestEntityRefSelector(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	_, err := s.CreateGrant(ruleGrant(1, allowRule(false, apigen.AuthzSelector{
		Permissions: authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW),
		Spaces:      authz.AllSpacesExcluding(),
		EntityTypes: authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT),
		EntityRefs:  exactRefs(deploymentRef(7)),
	})), apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if !s.HasAccess(authz.User(1), viewDeployment(5)) {
		t.Fatal("ref 7 should be allowed")
	}
	other := viewDeployment(5)
	other.EntityID = 8
	if s.HasAccess(authz.User(1), other) {
		t.Fatal("ref 8 should be denied")
	}
	noTarget := viewDeployment(5)
	noTarget.EntityID = 0
	if s.HasAccess(authz.User(1), noTarget) {
		t.Fatal("untargeted request should not match a ref-restricted rule")
	}
	edit := viewDeployment(5)
	edit.Verb = apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	if s.HasAccess(authz.User(1), edit) {
		t.Fatal("verbs outside the include list should be denied")
	}
}

func TestEntityRefNamesADeploymentAndNoOtherEntity(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	sel := anySelector()
	sel.EntityRefs = exactRefs(deploymentRef(7))
	if _, err := s.CreateGrant(ruleGrant(1, allowRule(false, sel)), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if !s.HasAccess(authz.User(1), viewDeployment(5)) {
		t.Fatal("deployment 7 should be allowed")
	}
	secret := viewDeployment(5)
	secret.EntityType = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET
	if s.HasAccess(authz.User(1), secret) {
		t.Fatal("a ref to deployment 7 must not match a secret with the same id")
	}
	excluding := anySelector()
	excluding.EntityRefs = apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{Values: []apigen.AuthzEntityRef{deploymentRef(7)}})}
	if _, err := s.CreateGrant(ruleGrant(2, allowRule(false, excluding)), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if s.HasAccess(authz.User(2), viewDeployment(5)) {
		t.Fatal("excluded deployment 7 should be denied")
	}
	if !s.HasAccess(authz.User(2), secret) {
		t.Fatal("secret 7 is not the excluded deployment 7")
	}
}

func TestGrantValidation(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	withSpaces := func(sel apigen.AuthzSpaceSelector) *apigen.AuthzRule {
		r := anySelector()
		r.Spaces = sel
		return allowRule(false, r)
	}
	withPermissions := func(sel apigen.AuthzPermissionSelector) *apigen.AuthzRule {
		r := anySelector()
		r.Permissions = sel
		return allowRule(false, r)
	}
	withRefs := func(sel apigen.AuthzEntityRefSelector) *apigen.AuthzRule {
		r := anySelector()
		r.EntityRefs = sel
		return allowRule(false, r)
	}
	bothLists := apigen.AuthzSpaceSelector{
		ExactSpaces:        apigen.Some(apigen.SpaceIdList{Values: []uint64{1}}),
		AllSpacesExcluding: apigen.Some(apigen.SpaceIdList{}),
	}
	denyAccess := anySelector()
	denyAccess.EntityTypes = authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS)
	cases := []struct {
		name  string
		grant *apigen.AuthzGrant
	}{
		{"no user", templateGrant(0, authz.ClusterAdminTemplateID)},
		{"neither form", &apigen.AuthzGrant{Users: authz.ExactUsers(1)}},
		{"both forms", &apigen.AuthzGrant{Users: authz.ExactUsers(1), Grant: apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{
			Rule:     allowRule(false, anySelector()),
			Template: &apigen.AuthzTemplateGrant{TemplateID: authz.ClusterAdminTemplateID},
		}}}},
		{"unknown template", templateGrant(1, 99)},
		{"args without template argument", templateGrant(1, authz.ClusterAdminTemplateID, spaceBinding(1, 1))},
		{"missing bindings", templateGrant(1, authz.SpaceAdminTemplateID)},
		{"empty binding values", templateGrant(1, authz.SpaceAdminTemplateID, spaceBinding(1))},
		{"binding without values", templateGrant(1, authz.SpaceAdminTemplateID, apigen.AuthzArgumentBinding{ArgumentID: 1})},
		{"binding of another kind", templateGrant(1, authz.SpaceAdminTemplateID, apigen.AuthzArgumentBinding{
			ArgumentID: 1,
			Values:     apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{Permissions: &apigen.AuthzPermissionValues{Values: []apigen.AuthzVerb{apigen.AuthzVerb_AUTHZ_VERB_VIEW}}}},
		})},
		{"binding value out of domain", templateGrant(1, authz.SpaceAdminTemplateID, spaceBinding(1, 70000))},
		{"unknown argument id", templateGrant(1, authz.SpaceAdminTemplateID, spaceBinding(9, 2))},
		{"duplicate binding", templateGrant(1, authz.SpaceAdminTemplateID, spaceBinding(1, 2), spaceBinding(1, 3))},
		{"direct rule without effect", ruleGrant(1, &apigen.AuthzRule{Selector: anySelector()})},
		{"direct rule matching nothing", ruleGrant(1, withSpaces(authz.ExactSpaces()))},
		{"direct rule missing selector", ruleGrant(1, withSpaces(apigen.AuthzSpaceSelector{}))},
		{"direct rule with both lists", ruleGrant(1, withSpaces(bothLists))},
		{"direct rule invalid verb", ruleGrant(1, withPermissions(authz.ExactVerbs(99)))},
		{"direct rule invalid ref", ruleGrant(1, withRefs(exactRefs(apigen.AuthzEntityRef{})))},
		{"direct rule zero ref", ruleGrant(1, withRefs(exactRefs(deploymentRef(0))))},
		{"direct deny of access", ruleGrant(1, denyRule(false, denyAccess))},
	}
	for _, tc := range cases {
		if _, err := s.CreateGrant(tc.grant, apigen.RootKeyAuthor(0)); err == nil {
			t.Errorf("%s: expected error", tc.name)
		}
	}
	if len(s.Grants()) != 1 {
		t.Fatal("no grants should have been stored")
	}
}

func TestGrantTemplateCRUD(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	viewSel := spacesArgTemplateSelector(1)
	viewSel.Permissions = authz.TemplatePermissions(authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW))
	content := spacesTemplate(1, templateRule(authz.Allow(false), viewSel))
	created, err := s.CreateGrantTemplate("deployer", content, apigen.UserAuthor(5))
	if err != nil {
		t.Fatalf("CreateGrantTemplate: %v", err)
	}
	if created.ID <= authz.SpaceAdminTemplateID {
		t.Fatalf("unexpected created template: %+v", created)
	}

	if _, err := s.CreateGrantTemplate("deployer", content, apigen.UserAuthor(5)); !errors.Is(err, authz.ErrNameTaken) {
		t.Fatalf("duplicate name: expected ErrNameTaken, got %v", err)
	}
	if _, err := s.CreateGrantTemplate("Bad Name", content, apigen.UserAuthor(5)); err == nil {
		t.Fatal("invalid name should be rejected")
	}
	if _, err := s.UpdateGrantTemplate(authz.ClusterAdminTemplateID, "cluster_admin", content, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrBuiltin) {
		t.Fatalf("builtin update: expected ErrBuiltin, got %v", err)
	}
	if err := s.DeleteGrantTemplate(authz.SpaceAdminTemplateID, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrBuiltin) {
		t.Fatalf("builtin delete: expected ErrBuiltin, got %v", err)
	}

	grant, err := s.CreateGrant(templateGrant(1, created.ID, spaceBinding(1, 2)), apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if !s.HasAccess(authz.User(1), viewDeployment(2)) {
		t.Fatal("custom template grant should allow view in space 2")
	}
	if err := s.DeleteGrantTemplate(created.ID, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrTemplateInUse) {
		t.Fatalf("referenced delete: expected ErrTemplateInUse, got %v", err)
	}

	updated, err := s.UpdateGrantTemplate(created.ID, "release_manager", spacesTemplate(1, templateRule(authz.Allow(false), spacesArgTemplateSelector(1))), apigen.UserAuthor(7))
	if err != nil {
		t.Fatalf("UpdateGrantTemplate: %v", err)
	}
	if updated.Name != "release_manager" {
		t.Fatalf("unexpected updated template: %+v", updated)
	}
	edit := viewDeployment(2)
	edit.Verb = apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	if !s.HasAccess(authz.User(1), edit) {
		t.Fatal("template edits should apply to existing grants immediately")
	}

	if err := s.DeleteGrant(grant.ID, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("DeleteGrant: %v", err)
	}
	if s.HasAccess(authz.User(1), viewDeployment(2)) {
		t.Fatal("deleting the grant should drop access")
	}
	if err := s.DeleteGrantTemplate(created.ID, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("DeleteGrantTemplate: %v", err)
	}
	if _, err := s.GrantTemplate(created.ID); !errors.Is(err, authz.ErrNotFound) {
		t.Fatalf("deleted template lookup: expected ErrNotFound, got %v", err)
	}
	if _, err := s.CreateGrantTemplate("release_manager", content, apigen.UserAuthor(5)); err != nil {
		t.Fatalf("name should be reusable after delete: %v", err)
	}
}

func TestTemplateValidation(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	arg := func(id uint32, name string, kind apigen.AuthzArgumentKind) apigen.AuthzTemplateArgument {
		return apigen.AuthzTemplateArgument{ID: id, Name: name, Kind: kind}
	}
	space := apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_SPACE
	wildcardRule := func() apigen.AuthzTemplateRule { return templateRule(authz.Allow(false), anyTemplateSelector()) }
	argSpacesRule := func(id uint32) apigen.AuthzTemplateRule {
		return templateRule(authz.Allow(false), spacesArgTemplateSelector(id))
	}
	twoPositions := spacesArgTemplateSelector(1)
	twoPositions.Permissions = apigen.AuthzTemplatePermissionSelector{Value: apigen.AuthzTemplatePermissionSelectorValueOneof{Argument: &apigen.AuthzArgument{ArgumentID: 1}}}
	missingPosition := anyTemplateSelector()
	missingPosition.EntityRefs = apigen.AuthzTemplateEntityRefSelector{}
	denyAccess := anyTemplateSelector()
	denyAccess.EntityTypes = authz.TemplateEntityTypes(authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS))
	cases := []struct {
		name    string
		content *apigen.AuthzGrantTemplateSpec
	}{
		{"nil content", nil},
		{"no rules", &apigen.AuthzGrantTemplateSpec{}},
		{"undeclared argument", &apigen.AuthzGrantTemplateSpec{
			Rules: []apigen.AuthzTemplateRule{argSpacesRule(1)}}},
		{"unused argument", &apigen.AuthzGrantTemplateSpec{
			Arguments: []apigen.AuthzTemplateArgument{arg(1, "spaces", space)},
			Rules:     []apigen.AuthzTemplateRule{wildcardRule()}}},
		{"argument kind differs from its position", &apigen.AuthzGrantTemplateSpec{
			Arguments: []apigen.AuthzTemplateArgument{arg(1, "verbs", apigen.AuthzArgumentKind_AUTHZ_ARGUMENT_KIND_PERMISSION)},
			Rules:     []apigen.AuthzTemplateRule{argSpacesRule(1)}}},
		{"argument in two position kinds", &apigen.AuthzGrantTemplateSpec{
			Arguments: []apigen.AuthzTemplateArgument{arg(1, "xs", space)},
			Rules:     []apigen.AuthzTemplateRule{templateRule(authz.Allow(false), twoPositions)}}},
		{"duplicate argument id", &apigen.AuthzGrantTemplateSpec{
			Arguments: []apigen.AuthzTemplateArgument{arg(1, "a", space), arg(1, "b", space)},
			Rules:     []apigen.AuthzTemplateRule{argSpacesRule(1)}}},
		{"duplicate argument name", &apigen.AuthzGrantTemplateSpec{
			Arguments: []apigen.AuthzTemplateArgument{arg(1, "a", space), arg(2, "a", space)},
			Rules:     []apigen.AuthzTemplateRule{argSpacesRule(1), argSpacesRule(2)}}},
		{"invalid argument name", &apigen.AuthzGrantTemplateSpec{
			Arguments: []apigen.AuthzTemplateArgument{arg(1, "Bad Name", space)},
			Rules:     []apigen.AuthzTemplateRule{argSpacesRule(1)}}},
		{"invalid argument id", &apigen.AuthzGrantTemplateSpec{
			Arguments: []apigen.AuthzTemplateArgument{arg(0, "spaces", space)},
			Rules:     []apigen.AuthzTemplateRule{argSpacesRule(1)}}},
		{"invalid argument kind", &apigen.AuthzGrantTemplateSpec{
			Arguments: []apigen.AuthzTemplateArgument{arg(1, "spaces", 0)},
			Rules:     []apigen.AuthzTemplateRule{argSpacesRule(1)}}},
		{"missing position", &apigen.AuthzGrantTemplateSpec{
			Rules: []apigen.AuthzTemplateRule{templateRule(authz.Allow(false), missingPosition)}}},
		{"rule without effect", &apigen.AuthzGrantTemplateSpec{
			Rules: []apigen.AuthzTemplateRule{{Selector: anyTemplateSelector()}}}},
		{"deny of access", &apigen.AuthzGrantTemplateSpec{
			Rules: []apigen.AuthzTemplateRule{templateRule(deny(false), denyAccess)}}},
	}
	for _, tc := range cases {
		if _, err := s.CreateGrantTemplate("t1", tc.content, apigen.UserAuthor(1)); err == nil {
			t.Errorf("%s: expected error", tc.name)
		}
	}
	if len(s.GrantTemplates()) != 2 {
		t.Fatal("no templates should have been stored")
	}
}

func TestUpdateTemplateSignatureGuard(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	created, err := s.CreateGrantTemplate("deployer", spacesTemplate(1, templateRule(authz.Allow(false), spacesArgTemplateSelector(1))), apigen.UserAuthor(1))
	if err != nil {
		t.Fatalf("CreateGrantTemplate: %v", err)
	}
	grant, err := s.CreateGrant(templateGrant(1, created.ID, spaceBinding(1, 2)), apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	changed := spacesTemplate(2, templateRule(authz.Allow(false), spacesArgTemplateSelector(2)))
	if _, err := s.UpdateGrantTemplate(created.ID, "deployer", changed, apigen.RootKeyAuthor(0)); err == nil {
		t.Fatal("changing the argument signature must be rejected while grants bind it")
	}
	renamed := spacesTemplate(1, templateRule(authz.Allow(false), spacesArgTemplateSelector(1)))
	renamed.Arguments[0].Name = "space_ids"
	if _, err := s.UpdateGrantTemplate(created.ID, "deployer", renamed, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("renaming an argument must not invalidate bindings: %v", err)
	}
	if !s.HasAccess(authz.User(1), viewDeployment(2)) {
		t.Fatal("grant should still resolve after the argument rename")
	}
	if err := s.DeleteGrant(grant.ID, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("DeleteGrant: %v", err)
	}
	if _, err := s.UpdateGrantTemplate(created.ID, "deployer", changed, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("signature change should be allowed once no grants bind it: %v", err)
	}
}

func TestDenyForAllUsersOverridesAllow(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	rule, err := createRuleForAll(s, "no_prod_reveal", denyRule(false, apigen.AuthzSelector{
		Permissions: authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_REVEAL),
		Spaces:      authz.ExactSpaces(3),
		EntityTypes: authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET),
		EntityRefs:  authz.AllEntityRefs(),
	}), apigen.UserAuthor(1))
	if err != nil {
		t.Fatalf("create grant for all users: %v", err)
	}
	reveal := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_REVEAL,
		SpaceID:    3,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET,
		EntityID:   4,
	}
	if s.HasAccess(authz.User(1), reveal) {
		t.Fatal("the grant for all users should beat cluster_admin")
	}
	elsewhere := reveal
	elsewhere.SpaceID = 2
	if !s.HasAccess(authz.User(1), elsewhere) {
		t.Fatal("the grant for all users should be scoped to its selectors")
	}
	view := reveal
	view.Verb = apigen.AuthzVerb_AUTHZ_VERB_VIEW
	if !s.HasAccess(authz.User(1), view) {
		t.Fatal("other verbs should be unaffected")
	}
	if err := s.DeleteGrant(rule.ID, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("DeleteGrant: %v", err)
	}
	if !s.HasAccess(authz.User(1), reveal) {
		t.Fatal("deleting the grant should restore access")
	}
	if err := s.DeleteGrant(rule.ID, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrNotFound) {
		t.Fatalf("double delete: expected ErrNotFound, got %v", err)
	}
}

func TestGrantDenyRuleOverridesAllow(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	for _, user := range []uint64{1, 2} {
		if _, err := s.CreateGrant(templateGrant(user, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
			t.Fatalf("CreateGrant: %v", err)
		}
	}
	denied, err := s.CreateGrant(ruleGrant(1, denyRule(false, apigen.AuthzSelector{
		Permissions: authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_REVEAL),
		Spaces:      authz.ExactSpaces(3),
		EntityTypes: authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET),
		EntityRefs:  authz.AllEntityRefs(),
	})), apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant deny: %v", err)
	}
	reveal := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_REVEAL,
		SpaceID:    3,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET,
		EntityID:   4,
	}
	if s.HasAccess(authz.User(1), reveal) {
		t.Fatal("a deny grant rule should beat the user's cluster_admin grant")
	}
	if !s.HasAccess(authz.User(2), reveal) {
		t.Fatal("a deny grant rule is scoped to its user")
	}
	if !s.SpaceVisible(authz.User(1), 3, false) {
		t.Fatal("deny rules do not withdraw space visibility the allow grants")
	}
	if _, err := s.CreateGrant(ruleGrant(1, denyRule(false, anySelector())), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant deny everything: %v", err)
	}
	if !s.HasAccess(authz.User(1), authz.AdminAccess) {
		t.Fatal("deny grant rules must not reach access management")
	}
	if err := s.DeleteGrant(denied.ID, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("DeleteGrant: %v", err)
	}
}

func TestClusterAdminDelegationLimits(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	direct := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_REVEAL,
		SpaceID:    1,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET,
		EntityID:   4,
	}
	if !s.HasAccess(authz.User(1), direct) {
		t.Fatal("direct access should cover reveal in a user space")
	}
	delegated := viewDeployment(2)
	delegated.Delegated = true
	if !s.HasAccess(authz.User(1), delegated) {
		t.Fatal("delegated access should be allowed outside the opendeploy space")
	}
	opendeploy := viewDeployment(0)
	opendeploy.Delegated = true
	if s.HasAccess(authz.User(1), opendeploy) {
		t.Fatal("delegated access must not reach the opendeploy space")
	}
	reveal := direct
	reveal.SpaceID = 2
	reveal.Delegated = true
	if s.HasAccess(authz.User(1), reveal) {
		t.Fatal("delegated access must not reveal secrets")
	}
	secretView := reveal
	secretView.Verb = apigen.AuthzVerb_AUTHZ_VERB_VIEW
	if !s.HasAccess(authz.User(1), secretView) {
		t.Fatal("delegated access should view secret metadata")
	}
	secretCreate := reveal
	secretCreate.Verb = apigen.AuthzVerb_AUTHZ_VERB_CREATE
	secretCreate.EntityID = 0
	if !s.HasAccess(authz.User(1), secretCreate) {
		t.Fatal("delegated access should create secrets")
	}
	logs := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS,
		SpaceID:    2,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT,
		EntityID:   7,
	}
	if !s.HasAccess(authz.User(1), logs) {
		t.Fatal("direct access should cover view_logs")
	}
	logs.Delegated = true
	if s.HasAccess(authz.User(1), logs) {
		t.Fatal("delegated access must not view logs")
	}
}

func TestDenyForAllUsersDelegatedOnly(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(ruleGrant(1, allowRule(true, anySelector())), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if _, err := createRuleForAll(s, "no_agent_reveal", denyRule(true, apigen.AuthzSelector{
		Permissions: authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_REVEAL),
		Spaces:      authz.AllSpacesExcluding(),
		EntityTypes: authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET),
		EntityRefs:  authz.AllEntityRefs(),
	}), apigen.UserAuthor(1)); err != nil {
		t.Fatalf("create grant for all users: %v", err)
	}
	reveal := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_REVEAL,
		SpaceID:    2,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET,
		EntityID:   4,
	}
	if !s.HasAccess(authz.User(1), reveal) {
		t.Fatal("delegated-only rule should not affect direct access")
	}
	reveal.Delegated = true
	if s.HasAccess(authz.User(1), reveal) {
		t.Fatal("delegated access should be denied")
	}
}

func TestGrantDelegationFlag(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(ruleGrant(1, allowRule(false, anySelector())), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	req := viewDeployment(2)
	if !s.HasAccess(authz.User(1), req) {
		t.Fatal("direct access should be allowed")
	}
	req.Delegated = true
	if s.HasAccess(authz.User(1), req) {
		t.Fatal("a rule without delegation_allowed must not satisfy delegated access")
	}

	if _, err := s.CreateGrant(templateGrant(2, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if !s.HasAccess(authz.User(2), req) {
		t.Fatal("cluster_admin allows delegation")
	}
}

func TestDenyForAllUsersAccessCarveOut(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if _, err := createRuleForAll(s, "deny_everything", denyRule(false, anySelector()), apigen.UserAuthor(1)); err != nil {
		t.Fatalf("create grant for all users: %v", err)
	}
	if s.HasAccess(authz.User(1), viewDeployment(1)) {
		t.Fatal("deny-everything rule should deny deployments")
	}
	access := authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_UPDATE,
		SpaceID:    0,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS,
	}
	if !s.HasAccess(authz.User(1), access) {
		t.Fatal("ACCESS checks must skip denies so the grant stays removable")
	}
}

func TestGrantForAllUsersValidation(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	withSpaces := func(sel apigen.AuthzSpaceSelector) *apigen.AuthzRule {
		r := anySelector()
		r.Spaces = sel
		return allowRule(false, r)
	}
	denyAccess := anySelector()
	denyAccess.EntityTypes = authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS)
	cases := []struct {
		name     string
		ruleName string
		rule     *apigen.AuthzRule
	}{
		{"nil", "p", nil},
		{"bad name", "Bad Name", allowRule(false, anySelector())},
		{"missing selector", "p", withSpaces(apigen.AuthzSpaceSelector{})},
		{"matches nothing", "p", withSpaces(authz.ExactSpaces())},
		{"denies access entity", "p", denyRule(false, denyAccess)},
		{"invalid space", "p", withSpaces(authz.ExactSpaces(70000))},
		{"no effect", "p", &apigen.AuthzRule{Selector: anySelector()}},
	}
	for _, tc := range cases {
		if _, err := createRuleForAll(s, tc.ruleName, tc.rule, apigen.UserAuthor(1)); err == nil {
			t.Errorf("%s: expected error", tc.name)
		}
	}
	if rules := grantsForAll(s); len(rules) != 1 || rules[0].Name.Value != authz.UserVisibilityGrantName {
		t.Fatalf("only the builtin grant should be stored, got %+v", rules)
	}
	// An allow rule targeting access is only additive, so the deny carve-out
	// does not apply to it.
	if _, err := createRuleForAll(s, "access_allow", allowRule(false, denyAccess), apigen.UserAuthor(1)); err != nil {
		t.Fatalf("allow rule targeting access: %v", err)
	}
}

func TestReloadPreservesState(t *testing.T) {
	store := newTestStore(t)
	s := mustOpen(t, store)
	created, err := s.CreateGrantTemplate("deployer", spacesTemplate(1, templateRule(authz.Allow(false), spacesArgTemplateSelector(1))), apigen.UserAuthor(5))
	if err != nil {
		t.Fatalf("CreateGrantTemplate: %v", err)
	}
	if _, err := s.CreateGrant(templateGrant(1, created.ID, spaceBinding(1, 3)), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	noDeletes := anySelector()
	noDeletes.Permissions = authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_DELETE)
	if _, err := createRuleForAll(s, "no_deletes", denyRule(false, noDeletes), apigen.UserAuthor(5)); err != nil {
		t.Fatalf("create grant for all users: %v", err)
	}

	reloaded := mustOpen(t, store)
	if !reloaded.HasAccess(authz.User(1), viewDeployment(3)) {
		t.Fatal("access should survive a reload")
	}
	if reloaded.HasAccess(authz.User(1), viewDeployment(4)) {
		t.Fatal("reload must not widen access")
	}
	del := viewDeployment(3)
	del.Verb = apigen.AuthzVerb_AUTHZ_VERB_DELETE
	if reloaded.HasAccess(authz.User(1), del) {
		t.Fatal("the grant for all users should survive a reload")
	}
	if len(grantsForAll(reloaded)) != 2 {
		t.Fatalf("expected the builtin grant plus 1 created grant for all users after reload, got %d", len(grantsForAll(reloaded)))
	}
	if len(reloaded.GrantTemplates()) != 3 {
		t.Fatalf("expected 3 templates after reload, got %d", len(reloaded.GrantTemplates()))
	}
	grants := exactGrants(reloaded, 1)
	if len(grants) != 1 || grants[0].Grant.Value.Template == nil || grants[0].Grant.Value.Template.TemplateID != created.ID {
		t.Fatalf("unexpected grants after reload: %+v", grants)
	}
}

func TestSpaceVisible(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(templateGrant(1, authz.SpaceAdminTemplateID, spaceBinding(1, 3)), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if !s.SpaceVisible(authz.User(1), 3, false) {
		t.Fatal("granted space should be visible")
	}
	if !s.SpaceVisible(authz.User(1), 0, false) {
		t.Fatal("space touched by the seeded default_user_visibility rule should be visible")
	}
	if s.SpaceVisible(authz.User(1), 4, false) {
		t.Fatal("untouched space must not be visible")
	}
	if s.SpaceVisible(authz.User(2), 3, false) {
		t.Fatal("visibility must not leak to another user")
	}
	if !s.SpaceVisible(authz.User(1), 3, true) {
		t.Fatal("space_admin delegable rule should keep the space visible to agents")
	}
	sel := anySelector()
	sel.Spaces = authz.ExactSpaces(6)
	if _, err := s.CreateGrant(ruleGrant(5, allowRule(false, sel)), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if !s.SpaceVisible(authz.User(5), 6, false) {
		t.Fatal("direct grant should make its space visible")
	}
	if s.SpaceVisible(authz.User(5), 6, true) {
		t.Fatal("non-delegable grant must not make the space visible to agents")
	}
}

func TestLastAdminGrantGuard(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	admin, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	limited, err := s.CreateGrant(templateGrant(2, authz.SpaceAdminTemplateID, spaceBinding(1, 3)), apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if err := s.DeleteGrant(admin.ID, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrLastAdmin) {
		t.Fatalf("deleting the only admin grant: got %v, want ErrLastAdmin", err)
	}
	if err := s.DeleteGrant(limited.ID, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("deleting a non-admin grant should be allowed: %v", err)
	}
	second, err := s.CreateGrant(templateGrant(2, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if err := s.DeleteGrant(admin.ID, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("deleting an admin grant with another admin present: %v", err)
	}
	if err := s.DeleteGrant(second.ID, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrLastAdmin) {
		t.Fatalf("the remaining admin grant must be protected: got %v, want ErrLastAdmin", err)
	}
}

func viewUser(userID uint64) authz.RequestedAccess {
	return authz.RequestedAccess{
		Verb:       apigen.AuthzVerb_AUTHZ_VERB_VIEW,
		SpaceID:    0,
		EntityType: apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER,
		EntityID:   userID,
	}
}

func TestSeededDefaultUserVisibility(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	roster := viewUser(3)
	if !s.HasAccess(authz.User(9), roster) {
		t.Fatal("a user with no grants should view the user roster")
	}
	delegated := roster
	delegated.Delegated = true
	if !s.HasAccess(authz.User(9), delegated) {
		t.Fatal("the seeded rule extends to delegated sessions")
	}
	edit := roster
	edit.Verb = apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	if s.HasAccess(authz.User(9), edit) {
		t.Fatal("the seeded rule grants view only")
	}
	if s.HasAccess(authz.User(9), viewDeployment(1)) {
		t.Fatal("the seeded rule must not grant anything beyond the roster")
	}
}

func TestDenyForAllUsersBeatsAllow(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := createRuleForAll(s, "no_roster", denyRule(false, apigen.AuthzSelector{
		Permissions: authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW),
		Spaces:      authz.AllSpacesExcluding(),
		EntityTypes: authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_USER),
		EntityRefs:  authz.AllEntityRefs(),
	}), apigen.UserAuthor(1)); err != nil {
		t.Fatalf("create grant for all users: %v", err)
	}
	if s.HasAccess(authz.User(9), viewUser(3)) {
		t.Fatal("a deny for all users must beat the seeded allow rule")
	}
	// A grant does not survive the deny either: denies stay first.
	if _, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	if s.HasAccess(authz.User(1), viewUser(3)) {
		t.Fatal("a deny for all users must beat grants")
	}
}

func TestAllowForAllUsersDelegationFlag(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := createRuleForAll(s, "humans_view_deployments", allowRule(false, apigen.AuthzSelector{
		Permissions: authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW),
		Spaces:      authz.ExactSpaces(2),
		EntityTypes: authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT),
		EntityRefs:  authz.AllEntityRefs(),
	}), apigen.UserAuthor(1)); err != nil {
		t.Fatalf("create grant for all users: %v", err)
	}
	direct := viewDeployment(2)
	if !s.HasAccess(authz.User(9), direct) {
		t.Fatal("allow rule should grant direct access to everyone")
	}
	delegated := direct
	delegated.Delegated = true
	if s.HasAccess(authz.User(9), delegated) {
		t.Fatal("allow rule without delegation_allowed must not reach agents")
	}
	if !s.SpaceVisible(authz.User(9), 2, false) {
		t.Fatal("a space an allow rule touches should be visible")
	}
	if s.SpaceVisible(authz.User(9), 2, true) {
		t.Fatal("space visibility through a non-delegable allow rule must not reach agents")
	}
}

func TestBuiltinGrantIsReadOnly(t *testing.T) {
	store := newTestStore(t)
	s := mustOpen(t, store)
	builtin := builtinGrant(t, s)
	if builtin.Name.Value != authz.UserVisibilityGrantName || builtin.Disabled || !authz.GrantSelects(builtin, authz.User(9)) {
		t.Fatalf("unexpected builtin grant: %+v", builtin)
	}
	if err := s.DeleteGrant(builtin.ID, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrBuiltinGrant) {
		t.Fatalf("deleting the builtin grant: got %v, want ErrBuiltinGrant", err)
	}
	renamed := *builtin
	renamed.Name = apigen.Some("renamed")
	if _, err := s.UpdateGrant(builtin.ID, 0, &renamed, apigen.UserAuthor(1)); !errors.Is(err, authz.ErrBuiltinGrant) {
		t.Fatalf("renaming the builtin grant: got %v, want ErrBuiltinGrant", err)
	}
	narrowed := *builtin
	narrowed.Users = authz.ExactUsers(1)
	if _, err := s.UpdateGrant(builtin.ID, 0, &narrowed, apigen.UserAuthor(1)); !errors.Is(err, authz.ErrBuiltinGrant) {
		t.Fatalf("changing the users of the builtin grant: got %v, want ErrBuiltinGrant", err)
	}
	disabled := *builtin
	disabled.Disabled = true
	if _, err := s.UpdateGrant(builtin.ID, 0, &disabled, apigen.UserAuthor(1)); !errors.Is(err, authz.ErrBuiltinGrant) {
		t.Fatalf("disabling the builtin grant: got %v, want ErrBuiltinGrant", err)
	}
	if !s.HasAccess(authz.User(9), viewUser(3)) {
		t.Fatal("the builtin grant should still show the roster")
	}

	closed := userViewSelector()
	if _, err := s.CreateGrant(&apigen.AuthzGrant{Name: apigen.Some("closed_roster"), Users: authz.ExactUsers(9), Grant: ruleSource(denyRule(false, closed))}, apigen.UserAuthor(1)); err != nil {
		t.Fatalf("a deny over the roster: %v", err)
	}
	if s.HasAccess(authz.User(9), viewUser(3)) {
		t.Fatal("a deny grant should close the roster to the users it selects")
	}
	if !s.HasAccess(authz.User(8), viewUser(3)) {
		t.Fatal("the deny closed the roster to a user it does not select")
	}
}

func userViewSelector() apigen.AuthzSelector {
	return authz.DefaultUserVisibilityRule().Selector
}

func TestGrantUserSelector(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	sel := anySelector()
	sel.Spaces = authz.ExactSpaces(2)
	shared, err := s.CreateGrant(&apigen.AuthzGrant{Name: apigen.Some("team"), Users: authz.ExactUsers(1, 2), Grant: ruleSource(allowRule(false, sel))}, apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	for user, want := range map[uint64]bool{1: true, 2: true, 3: false} {
		if got := s.HasAccess(authz.User(user), viewDeployment(2)); got != want {
			t.Fatalf("user %d through a grant listing 1 and 2: %v", user, got)
		}
	}
	sel.Spaces = authz.ExactSpaces(4)
	if _, err := s.CreateGrant(&apigen.AuthzGrant{Users: authz.AllUsersExcluding(3), Grant: ruleSource(allowRule(false, sel))}, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	for user, want := range map[uint64]bool{1: true, 9: true, 3: false} {
		if got := s.HasAccess(authz.User(user), viewDeployment(4)); got != want {
			t.Fatalf("user %d through a grant for all users but 3: %v", user, got)
		}
		if got := s.SpaceVisible(authz.User(user), 4, false); got != want {
			t.Fatalf("space 4 visible to user %d: %v", user, got)
		}
	}
	if got := len(s.GrantsForUser(3)); got != 1 {
		t.Fatalf("user 3 is selected by %d grants, want the builtin grant alone", got)
	}
	updated := *shared
	updated.Users = authz.ExactUsers(3)
	if _, err := s.UpdateGrant(shared.ID, 0, &updated, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("UpdateGrant: %v", err)
	}
	if s.HasAccess(authz.User(1), viewDeployment(2)) || !s.HasAccess(authz.User(3), viewDeployment(2)) {
		t.Fatal("an update of the users must move the access")
	}
	updated.Disabled = true
	if _, err := s.UpdateGrant(shared.ID, 0, &updated, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("UpdateGrant: %v", err)
	}
	if s.HasAccess(authz.User(3), viewDeployment(2)) {
		t.Fatal("a disabled grant must give nothing")
	}
	if got := len(s.GrantsForUser(3)); got != 2 {
		t.Fatalf("a disabled grant still selects its users, got %d grants", got)
	}
}

func TestGrantNameUsersAndVersion(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	rule := ruleSource(allowRule(false, anySelector()))
	named, err := s.CreateGrant(&apigen.AuthzGrant{Name: apigen.Some("ops"), Users: authz.ExactUsers(1), Grant: rule}, apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	cases := []struct {
		name  string
		grant *apigen.AuthzGrant
		want  error
	}{
		{"name in use", &apigen.AuthzGrant{Name: apigen.Some("ops"), Users: authz.ExactUsers(2), Grant: rule}, authz.ErrGrantNameTaken},
		{"builtin name in use", &apigen.AuthzGrant{Name: apigen.Some(authz.UserVisibilityGrantName), Users: authz.ExactUsers(2), Grant: rule}, authz.ErrGrantNameTaken},
		{"bad name", &apigen.AuthzGrant{Name: apigen.Some("Bad Name"), Users: authz.ExactUsers(2), Grant: rule}, authz.ErrInvalid},
		{"no selector", &apigen.AuthzGrant{Grant: rule}, authz.ErrInvalid},
		{"both selectors", &apigen.AuthzGrant{Users: apigen.AuthzUserSelector{
			ExactUsers:        apigen.Some(apigen.UserIdList{Values: []uint64{1}}),
			AllUsersExcluding: apigen.Some(apigen.UserIdList{}),
		}, Grant: rule}, authz.ErrInvalid},
		{"selects nobody", &apigen.AuthzGrant{Users: authz.ExactUsers(), Grant: rule}, authz.ErrInvalid},
		{"repeated user", &apigen.AuthzGrant{Users: authz.ExactUsers(1, 1), Grant: rule}, authz.ErrInvalid},
		{"unknown user", &apigen.AuthzGrant{Users: authz.ExactUsers(1, 400), Grant: rule}, authz.ErrInvalid},
		{"unknown excluded user", &apigen.AuthzGrant{Users: authz.AllUsersExcluding(400), Grant: rule}, authz.ErrInvalid},
	}
	for _, tc := range cases {
		if _, err := s.CreateGrant(tc.grant, apigen.RootKeyAuthor(0)); !errors.Is(err, tc.want) {
			t.Errorf("%s: got %v, want %v", tc.name, err, tc.want)
		}
	}
	if _, err := s.CreateGrant(&apigen.AuthzGrant{Users: authz.ExactUsers(2), Grant: rule}, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("two grants without a name: %v", err)
	}
	if _, err := s.CreateGrant(&apigen.AuthzGrant{Users: authz.ExactUsers(3), Grant: rule}, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("two grants without a name: %v", err)
	}
	if got := len(s.Grants()); got != 4 {
		t.Fatalf("stored grants: %d, want the builtin grant and three created", got)
	}
	row, err := s.store.Queries().GetAuthzGrant(context.Background(), named.ID)
	if err != nil {
		t.Fatal(err)
	}
	next := *named
	next.Name = apigen.Some("ops_two")
	if _, err := s.UpdateGrant(named.ID, row.Meta.BlockSeq()-1, &next, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrVersionConflict) {
		t.Fatalf("update with a stale expected_block_seq: got %v, want ErrVersionConflict", err)
	}
	if _, err := s.UpdateGrant(named.ID, row.Meta.BlockSeq(), &next, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("UpdateGrant: %v", err)
	}
	if _, err := s.UpdateGrant(999, 0, &next, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrNotFound) {
		t.Fatalf("update of a missing grant: got %v, want ErrNotFound", err)
	}
	if _, err := s.CreateGrant(&apigen.AuthzGrant{Name: apigen.Some("ops"), Users: authz.ExactUsers(2), Grant: rule}, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("a name is free again after a rename: %v", err)
	}
}

func TestLastAdminGuardCoversUpdates(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	admin, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0))
	if err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	disabled := *admin
	disabled.Disabled = true
	if _, err := s.UpdateGrant(admin.ID, 0, &disabled, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrLastAdmin) {
		t.Fatalf("disabling the only admin grant: got %v, want ErrLastAdmin", err)
	}
	limited := *admin
	limited.Grant = templateSource(authz.SpaceAdminTemplateID, spaceBinding(1, 3))
	if _, err := s.UpdateGrant(admin.ID, 0, &limited, apigen.RootKeyAuthor(0)); !errors.Is(err, authz.ErrLastAdmin) {
		t.Fatalf("narrowing the only admin grant: got %v, want ErrLastAdmin", err)
	}
	moved := *admin
	moved.Users = authz.ExactUsers(2)
	if _, err := s.UpdateGrant(admin.ID, 0, &moved, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("handing the admin grant to another user: %v", err)
	}
	if _, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("CreateGrant: %v", err)
	}
	disabled.Users = authz.ExactUsers(2)
	if _, err := s.UpdateGrant(admin.ID, 0, &disabled, apigen.RootKeyAuthor(0)); err != nil {
		t.Fatalf("disabling an admin grant with another present: %v", err)
	}
}

func TestSystemSpaceFenceBeatsEveryGrant(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	if _, err := s.CreateGrant(templateGrant(1, authz.ClusterAdminTemplateID), apigen.RootKeyAuthor(0)); err != nil {
		t.Fatal(err)
	}
	cases := []struct {
		verb   apigen.AuthzVerb
		entity apigen.AuthzEntityKind
		space  uint64
		want   bool
	}{
		{apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, 0, true},
		{apigen.AuthzVerb_AUTHZ_VERB_REVEAL, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, 0, true},
		{apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE, 0, false},
		{apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET, 0, false},
		{apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, 0, false},
		{apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, 0, true},
		{apigen.AuthzVerb_AUTHZ_VERB_VIEW_LOGS, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, 0, true},
		{apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE, 0, true},
		{apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ACCESS, 0, true},
		{apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, 1, true},
		{apigen.AuthzVerb_AUTHZ_VERB_CREATE, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, 1, true},
	}
	for _, c := range cases {
		got := s.HasAccess(authz.User(1), authz.RequestedAccess{Verb: c.verb, SpaceID: c.space, EntityType: c.entity})
		if got != c.want {
			t.Errorf("cluster admin %v %v in space %d = %v, want %v", c.verb, c.entity, c.space, got, c.want)
		}
	}
}

func deploymentIDs(s *Service, userID, spaceID uint64) authz.IDSet {
	return s.current().rules.Deployments(authz.User(userID), apigen.AuthzVerb_AUTHZ_VERB_VIEW, spaceID, false)
}

func deploymentSelector(spaces apigen.AuthzSpaceSelector, refs apigen.AuthzEntityRefSelector) apigen.AuthzSelector {
	return apigen.AuthzSelector{
		Permissions: authz.ExactVerbs(apigen.AuthzVerb_AUTHZ_VERB_VIEW),
		Spaces:      spaces,
		EntityTypes: authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT),
		EntityRefs:  refs,
	}
}

func allRefsBut(ids ...uint64) apigen.AuthzEntityRefSelector {
	refs := make([]apigen.AuthzEntityRef, 0, len(ids))
	for _, id := range ids {
		refs = append(refs, deploymentRef(id))
	}
	return apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{Values: refs})}
}

// The set of deployments a user holds in a space is every deployment, every
// one but those a deny names, the ones an allow names, or none. It agrees
// with HasAccess for each deployment.
func TestDeploymentsOfASpaceAsASet(t *testing.T) {
	s := mustOpen(t, newTestStore(t))
	grant := func(userID uint64, rule *apigen.AuthzRule) {
		t.Helper()
		if _, err := s.CreateGrant(ruleGrant(userID, rule), apigen.RootKeyAuthor(0)); err != nil {
			t.Fatalf("CreateGrant: %v", err)
		}
	}
	grant(1, allowRule(false, deploymentSelector(authz.ExactSpaces(5), allRefsBut())))
	grant(2, allowRule(false, deploymentSelector(authz.ExactSpaces(5), allRefsBut())))
	grant(2, denyRule(false, deploymentSelector(authz.ExactSpaces(5), exactRefs(deploymentRef(7), deploymentRef(9)))))
	grant(3, allowRule(false, deploymentSelector(authz.ExactSpaces(5), exactRefs(deploymentRef(7)))))
	grant(3, allowRule(false, deploymentSelector(authz.ExactSpaces(6), exactRefs(deploymentRef(8)))))
	grant(4, allowRule(false, deploymentSelector(authz.ExactSpaces(5), allRefsBut(7))))
	grant(5, allowRule(false, deploymentSelector(authz.ExactSpaces(5), exactRefs(deploymentRef(7)))))
	grant(5, denyRule(false, deploymentSelector(authz.ExactSpaces(5), exactRefs(deploymentRef(7)))))

	cases := []struct {
		user  uint64
		space uint64
		want  authz.IDSet
	}{
		{1, 5, authz.IDSet{AllBut: true}},
		{1, 6, authz.IDSet{}},
		{2, 5, authz.IDSet{AllBut: true, IDs: []uint64{7, 9}}},
		{3, 5, authz.IDSet{IDs: []uint64{7}}},
		{3, 6, authz.IDSet{IDs: []uint64{8}}},
		{4, 5, authz.IDSet{AllBut: true, IDs: []uint64{7}}},
		{5, 5, authz.IDSet{}},
		{6, 5, authz.IDSet{}},
	}
	for _, tc := range cases {
		got := deploymentIDs(s, tc.user, tc.space)
		if got.AllBut != tc.want.AllBut || !slices.Equal(got.IDs, tc.want.IDs) {
			t.Errorf("user %d space %d: %+v, want %+v", tc.user, tc.space, got, tc.want)
		}
		if got.Empty() != (len(tc.want.IDs) == 0 && !tc.want.AllBut) {
			t.Errorf("user %d space %d: Empty() = %v for %+v", tc.user, tc.space, got.Empty(), got)
		}
		for id := uint64(1); id <= 10; id++ {
			req := viewDeployment(tc.space)
			req.EntityID = id
			if got.Has(id) != s.HasAccess(authz.User(tc.user), req) {
				t.Errorf("user %d space %d deployment %d: the set says %v and HasAccess says %v", tc.user, tc.space, id, got.Has(id), !got.Has(id))
			}
		}
	}
}
