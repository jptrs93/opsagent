package webuihandler

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/grants"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/serviceaccounts"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/viewscope"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/instancesession"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	serviceAccountEntity = apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT
	accountSecret        = "a secret the container made"
)

var accountSessionPolicy = apigen.AccessPolicy{PolicyType: apigen.AccessPolicyType_ANY_OF, Scopes: []string{"full", "account"}}

// instanceSessionForTest is a handler with a deployment that runs as a
// service account, an instance of it on a worker, and a session the worker
// stated for that instance.
func instanceSessionForTest(t *testing.T) (h *Handler, account, instance, session uint64) {
	t.Helper()
	h, _ = newAuthTestHandler(t)
	store := h.Store
	t.Cleanup(func() { store.Close() })
	h.Authz = grants.Open(store)
	worker := nodestest.EnsureNode(store, "worker", "worker-id", netip.MustParseAddr("10.0.0.2"), "")
	made, err := seedWrite(store, pq.Create, serviceAccountEntity, 0, apigen.CoreEntityValueOneof{ServiceAccount: &apigen.ServiceAccount{Name: "deployer"}})
	if err != nil {
		t.Fatalf("creating the service account: %v", err)
	}
	account = made.Mutation.EntityID()
	spec := statetest.NonEmptySpec()
	spec.ServiceAccount = apigen.Some(account)
	dep := statetest.MustCreateStoppedDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "web", worker.ID, spec)
	instance = statetest.CreateInstance(store, dep.Deployment.ID, dep.Version(), worker.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING).ID
	stated := apigen.InstanceSession{ServiceAccountID: account, InstanceID: instance, NodeID: worker.ID, SecretHash: instancesession.SecretHash(accountSecret)}
	m := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{InstanceSession: &stated}})
	m.Header.Version = 1
	receipt, err := store.Submit(context.Background(), state.Operation{
		Author: apigen.NodeAuthor(worker.ID), Group: apigen.OperationGroup_OPERATION_GROUP_INSTANCE_SESSION, Mutations: []apigen.Mutation{m},
	}).Wait(context.Background())
	if err != nil {
		t.Fatalf("stating the session: %v", err)
	}
	return h, account, instance, receipt.Applied[0].Mutation.EntityID()
}

func (h *Handler) verifyUnder(token string, policy apigen.AccessPolicy) (apigen.Context, error) {
	r := httptest.NewRequest(http.MethodPost, "/v1/write", nil)
	r.Header.Set("Authorization", "Bearer "+token)
	return h.VerifyAuth(context.Background(), httptest.NewRecorder(), r, policy)
}

func TestTheTokenOfAnInstanceSessionIsItsServiceAccount(t *testing.T) {
	h, account, instance, session := instanceSessionForTest(t)
	token := instancesession.Token(session, accountSecret)

	ctx, err := h.verifyUnder(token, accountSessionPolicy)
	if err != nil {
		t.Fatalf("the token of the session on a route an account may use: %v", err)
	}
	if ctx.User != nil || ctx.Account == nil || ctx.Account.ID != account || ctx.Account.Name != "deployer" || ctx.Delegated {
		t.Fatalf("the token resolved to user %v and account %+v", ctx.User, ctx.Account)
	}
	if ctx.PolicyLabel() != "account" || ctx.SessionEntityID != session {
		t.Fatalf("label %q and session %d, want account and %d", ctx.PolicyLabel(), ctx.SessionEntityID, session)
	}
	if until := time.Until(ctx.SessionExpiresAt); until <= instancesession.RenewAfter || until > instancesession.Lifetime {
		t.Fatalf("the session ends in %s, want it within %s and after the time to renew", until, instancesession.Lifetime)
	}
	author := ctx.Author()
	if author.Kind != apigen.AuthorKind_AUTHOR_KIND_SERVICE_ACCOUNT || author.ID != account ||
		!author.Session.Present || author.Session.Value.Value.InstanceSession == nil || *author.Session.Value.Value.InstanceSession != session {
		t.Fatalf("the author of a write of the session = %+v", author)
	}

	var apiErr apigen.ApiErr
	if _, err := h.verifyUnder(token, fullSessionPolicy); !errors.As(err, &apiErr) || apiErr.Code != http.StatusForbidden {
		t.Fatalf("the token on a route of users alone = %v, want a 403", err)
	}
	for name, bad := range map[string]string{
		"another secret":             instancesession.Token(session, "another secret"),
		"a session that is not held": instancesession.Token(session+1, accountSecret),
		"no session id":              instancesession.TokenKind + "x." + accountSecret,
		"the hash as the secret":     instancesession.Token(session, string(instancesession.SecretHash(accountSecret))),
	} {
		if _, err := h.verifyUnder(bad, accountSessionPolicy); !errors.Is(err, InvalidAuthTokenErr) {
			t.Errorf("%s: error = %v, want InvalidAuthTokenErr", name, err)
		}
	}

	q := h.Store.Queries()
	created := time.Now()
	if _, _, err := serviceaccounts.Session(context.Background(), q, session, accountSecret, created.Add(instancesession.Lifetime-time.Minute)); err != nil {
		t.Fatalf("the session a minute before its end: %v", err)
	}
	if _, _, err := serviceaccounts.Session(context.Background(), q, session, accountSecret, created.Add(instancesession.Lifetime+time.Minute)); !errors.Is(err, serviceaccounts.ErrInvalidSession) {
		t.Fatalf("the session after its lifetime = %v, want ErrInvalidSession", err)
	}

	// The session is of the instance: it ends when the instance is final.
	statetest.SetInstanceState(h.Store, instance, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	if _, err := h.verifyUnder(token, accountSessionPolicy); !errors.Is(err, InvalidAuthTokenErr) {
		t.Fatalf("the token of a final instance = %v, want InvalidAuthTokenErr", err)
	}
}

func TestAServiceAccountReadsAndWritesWithItsGrants(t *testing.T) {
	h, account, _, session := instanceSessionForTest(t)
	ctx, err := h.verifyUnder(instancesession.Token(session, accountSecret), accountSessionPolicy)
	if err != nil {
		t.Fatal(err)
	}
	kDeployment, kAccount := apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT
	if h.canAccess(ctx, vCreate, kDeployment, nodes.DefaultSpaceID, 0) {
		t.Fatal("an account that no grant selects may create a deployment")
	}
	if !h.canAccess(ctx, vView, kAccount, 0, account) || h.canAccess(ctx, vView, kAccount, 0, account+1) {
		t.Fatal("an account sees itself and no other account")
	}
	if _, err := seedGrant(h.Store, &apigen.AuthzGrant{Users: authz.ExactServiceAccounts(account), Grant: ruleSource(allowRule(apigen.AuthzSelector{
		Permissions: authz.AllVerbsExcluding(), Spaces: exactSpaces(nodes.DefaultSpaceID), EntityTypes: exactEntityTypes(kDeployment), EntityRefs: allEntityRefs(),
	}))}); err != nil {
		t.Fatalf("seeding the grant of the account: %v", err)
	}
	if !h.canAccess(ctx, vCreate, kDeployment, nodes.DefaultSpaceID, 0) {
		t.Fatal("the grant of the account does not let it create a deployment")
	}
	if !h.spaceVisible(ctx, nodes.DefaultSpaceID) {
		t.Fatal("the account does not see the space its grant names")
	}

	var viewer viewscope.Viewer
	h.Store.View(func() { viewer = h.viewerLocked(ctx, h.Store.Trees()) })
	if viewer.Admin() || !viewer.Who.Account || viewer.Who.ID != account {
		t.Fatalf("the viewer of the session = %+v, admin %v", viewer.Who, viewer.Admin())
	}
	if err := requireHuman(ctx); err == nil {
		t.Fatal("a session of an account passes as a user signed in as itself")
	}
}
