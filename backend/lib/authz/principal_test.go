package authz

import (
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const (
	kindServiceAccount = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT
	kindDeployment     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT
	verbView           = apigen.AuthzVerb_AUTHZ_VERB_VIEW
	verbUpdate         = apigen.AuthzVerb_AUTHZ_VERB_UPDATE
	verbRunAs          = apigen.AuthzVerb_AUTHZ_VERB_RUN_AS
)

func everything(id uint64, users apigen.AuthzUserSelector) *apigen.AuthzGrant {
	var admin, deployments apigen.AuthzRule
	admin.Effect, deployments.Effect = Allow(false), Allow(false)
	admin.Kind.Value.Access = &apigen.AuthzAccessRule{Permissions: []apigen.AuthzAccessPermission{apigen.AuthzAccessPermission_AUTHZ_ACCESS_PERMISSION_WRITE}}
	d := &apigen.AuthzDeploymentRule{Permissions: []apigen.AuthzDeploymentPermission{apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_WRITE}}
	d.Scope.Value.Spaces = &apigen.AuthzSpaceScope{AllSpaces: true}
	deployments.Kind.Value.Deployment = d
	return &apigen.AuthzGrant{ID: id, Users: users, Grant: Direct(admin, deployments)}
}
func accountGrant(users apigen.AuthzUserSelector, effect apigen.AuthzEffect, ids []uint64, permissions ...apigen.AuthzServiceAccountPermission) *apigen.AuthzGrant {
	rule := apigen.AuthzRule{Effect: effect}
	rule.Kind.Value.ServiceAccount = &apigen.AuthzServiceAccountRule{Permissions: permissions, ServiceAccounts: apigen.Some(apigen.AuthzServiceAccountValues{Values: ids})}
	return &apigen.AuthzGrant{Users: users, Grant: Direct(rule)}
}
func deny() apigen.AuthzEffect {
	return apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Deny: &apigen.AuthzDeny{}}}
}

func TestAGrantSelectsUsersOrServiceAccounts(t *testing.T) {
	everyUser, users, accounts := everything(1, AllUsersExcluding()), everything(2, ExactUsers(7)), everything(3, ExactServiceAccounts(7))
	for _, tc := range []struct {
		name string
		g    *apigen.AuthzGrant
		who  Principal
		want bool
	}{
		{"every user, a user", everyUser, User(7), true},
		{"every user, an account", everyUser, ServiceAccount(7), false},
		{"exact users, the user", users, User(7), true},
		{"exact users, the account with the id of the user", users, ServiceAccount(7), false},
		{"exact accounts, the account", accounts, ServiceAccount(7), true},
		{"exact accounts, the user with the id of the account", accounts, User(7), false},
		{"exact accounts, another account", accounts, ServiceAccount(8), false},
	} {
		if got := GrantSelects(tc.g, tc.who); got != tc.want {
			t.Errorf("%s: selects = %v, want %v", tc.name, got, tc.want)
		}
	}

	rules := NewRules(nil, []*apigen.AuthzGrant{everyUser, accounts}, map[uint64]struct{}{9: {}})
	update := RequestedAccess{Verb: verbUpdate, SpaceID: 1, EntityType: kindDeployment, EntityID: 5}
	if !rules.HasAccess(User(9), update) || !rules.HasAccess(ServiceAccount(7), update) {
		t.Fatal("a user of the grant of every user and the account of its grant hold the access")
	}
	if rules.HasAccess(User(10), update) {
		t.Fatal("a user that is not approved holds what the grant of every user gives")
	}
	if rules.HasAccess(ServiceAccount(8), update) {
		t.Fatal("an account that no grant names holds what the grant of every user gives")
	}
	if set := rules.Deployments(ServiceAccount(8), verbView, 1, false); set.AllBut || len(set.IDs) != 0 {
		t.Fatalf("the deployments of an account that no grant names = %+v", set)
	}
}

func TestAServiceAccountSeesAndRunsAsItself(t *testing.T) {
	own := func(verb apigen.AuthzVerb, id uint64) RequestedAccess {
		return RequestedAccess{Verb: verb, EntityType: kindServiceAccount, EntityID: id}
	}
	rules := NewRules(nil, nil, nil)
	if !rules.HasAccess(ServiceAccount(7), own(verbView, 7)) || !rules.HasAccess(ServiceAccount(7), own(verbRunAs, 7)) {
		t.Fatal("an account does not see or run as itself")
	}
	for name, req := range map[string]RequestedAccess{
		"another account":        own(verbRunAs, 8),
		"an update of itself":    own(verbUpdate, 7),
		"the kind with no id":    own(verbView, 0),
		"a deployment of its id": {Verb: verbView, SpaceID: 1, EntityType: kindDeployment, EntityID: 7},
	} {
		if rules.HasAccess(ServiceAccount(7), req) {
			t.Errorf("%s: an account with no grant holds the access", name)
		}
	}
	if rules.HasAccess(User(7), own(verbView, 7)) {
		t.Fatal("a user with the id of an account sees the account")
	}
	if set := rules.ServiceAccounts(ServiceAccount(7), verbView, false); set.AllBut || len(set.IDs) != 1 || set.IDs[0] != 7 {
		t.Fatalf("the accounts an account with no grant sees = %+v, want itself", set)
	}

	// A deny still beats what an account holds of itself.
	denied := NewRules(nil, []*apigen.AuthzGrant{
		accountGrant(ExactServiceAccounts(7), deny(), []uint64{7}, apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_RUN_AS),
	}, nil)
	if denied.HasAccess(ServiceAccount(7), own(verbRunAs, 7)) {
		t.Fatal("an account runs as itself against a deny")
	}
	if !denied.HasAccess(ServiceAccount(7), own(verbView, 7)) {
		t.Fatal("a deny of run_as took the view an account has of itself")
	}
}

func TestARuleNamesSingleServiceAccounts(t *testing.T) {
	rules := NewRules(nil, []*apigen.AuthzGrant{
		accountGrant(ExactUsers(1), Allow(false), []uint64{4, 5}, apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_RUN_AS, apigen.AuthzServiceAccountPermission_AUTHZ_SERVICE_ACCOUNT_PERMISSION_VIEW),
	}, nil)
	runAs := func(id uint64) RequestedAccess {
		return RequestedAccess{Verb: verbRunAs, EntityType: kindServiceAccount, EntityID: id}
	}
	if !rules.HasAccess(User(1), runAs(4)) || !rules.HasAccess(User(1), runAs(5)) || rules.HasAccess(User(1), runAs(6)) {
		t.Fatal("a rule that names accounts 4 and 5 gives run_as on those alone")
	}
	if rules.HasAccess(User(1), RequestedAccess{Verb: verbView, SpaceID: 1, EntityType: kindDeployment, EntityID: 4}) {
		t.Fatal("a rule that names account 4 gives access to deployment 4")
	}
	if set := rules.ServiceAccounts(User(1), verbView, false); set.AllBut || len(set.IDs) != 2 {
		t.Fatalf("the accounts the user sees = %+v, want 4 and 5", set)
	}
	if set := rules.ServiceAccounts(User(2), verbView, false); set.AllBut || len(set.IDs) != 0 {
		t.Fatalf("the accounts a user with no grant sees = %+v", set)
	}
}

func TestAServiceAccountIsOfTheSystemSpace(t *testing.T) {
	if !SystemSpaceAllows(RequestedAccess{Verb: verbRunAs, EntityType: kindServiceAccount, EntityID: 1}) {
		t.Fatal("run_as on an account is refused in the system space")
	}
	if SystemSpaceAllows(RequestedAccess{Verb: verbRunAs, SpaceID: 3, EntityType: kindServiceAccount, EntityID: 1}) {
		t.Fatal("run_as on an account is allowed in a space of users")
	}
}

func TestAGrantOfServiceAccountsGivesNoAdmin(t *testing.T) {
	accounts := Held{Grants: map[uint64]*apigen.AuthzGrant{1: everything(1, ExactServiceAccounts(7))}}
	if accounts.GivesAdmin() {
		t.Fatal("a grant that selects service accounts counts as a grant of a cluster admin")
	}
	users := Held{Approved: map[uint64]struct{}{7: {}}, Grants: map[uint64]*apigen.AuthzGrant{1: everything(1, ExactUsers(7))}}
	if !users.GivesAdmin() || !LastAdmin(users, accounts) {
		t.Fatal("replacing the grant of the last admin by a grant of accounts is not seen as the last admin leaving")
	}
}

func TestAGrantOfEveryUserGivesAdminToAnApprovedUserItDoesNotLeaveOut(t *testing.T) {
	held := func(approved ...uint64) Held {
		h := Held{Grants: map[uint64]*apigen.AuthzGrant{1: everything(1, AllUsersExcluding(7))}, Approved: map[uint64]struct{}{}}
		for _, id := range approved {
			h.Approved[id] = struct{}{}
		}
		return h
	}
	if held().GivesAdmin() || held(7).GivesAdmin() {
		t.Fatal("a grant of every user counts as a grant of a cluster admin with no approved user that it selects")
	}
	if !held(7, 8).GivesAdmin() {
		t.Fatal("a grant of every user does not count with an approved user that it selects")
	}
	if !held(7, 8).Rules().IsAdmin(User(8), false) || held(7, 8).Rules().IsAdmin(User(7), false) || held(7, 8).Rules().IsAdmin(User(9), false) {
		t.Fatal("a grant of every user makes a cluster admin of the approved users it does not leave out, and of no other")
	}
}

func TestTheSelectorOfAGrantIsOneArm(t *testing.T) {
	for name, tc := range map[string]struct {
		sel apigen.AuthzUserSelector
		ok  bool
	}{
		"exact accounts":          {ExactServiceAccounts(1, 2), true},
		"no arm":                  {apigen.AuthzUserSelector{}, false},
		"users and accounts":      {apigen.AuthzUserSelector{ExactUsers: ExactUsers(1).ExactUsers, ExactServiceAccounts: ExactServiceAccounts(1).ExactServiceAccounts}, false},
		"every user and accounts": {apigen.AuthzUserSelector{AllUsersExcluding: AllUsersExcluding().AllUsersExcluding, ExactServiceAccounts: ExactServiceAccounts(1).ExactServiceAccounts}, false},
		"no account":              {ExactServiceAccounts(), false},
		"a repeated account":      {ExactServiceAccounts(1, 1), false},
	} {
		g := everything(1, tc.sel)
		g.Name = apigen.Some("g")
		if err := ValidateGrant(g); (err == nil) != tc.ok {
			t.Errorf("%s: error = %v, want ok = %v", name, err, tc.ok)
		}
	}
}
