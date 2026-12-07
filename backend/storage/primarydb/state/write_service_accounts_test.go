package state_test

import (
	"context"
	"errors"
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/instancesession"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	serviceAccountT  = apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT
	instanceSessionT = apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION
	kServiceAccount  = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT
	runAs            = apigen.AuthzVerb_AUTHZ_VERB_RUN_AS
)

func serviceAccount(kind apigen.MutationKind, id uint64, version uint32, name string) apigen.Mutation {
	return mutation(kind, serviceAccountT, id, version, apigen.CoreEntityValueOneof{ServiceAccount: &apigen.ServiceAccount{ID: id, Name: name}})
}

// runningAs is a stopped deployment whose spec names the service account.
func runningAs(name string, nodeID, account uint64) *apigen.Deployment {
	d := stopped(name, nodeID)
	d.Spec.ServiceAccount = apigen.Some(account)
	return d
}

func ruleOn(verbs apigen.AuthzPermissionSelector, kinds apigen.AuthzEntityTypeSelector, refs apigen.AuthzEntityRefSelector) apigen.AuthzGrantSource {
	return apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: &apigen.AuthzRule{Effect: allowAll(), Selector: apigen.AuthzSelector{
		Permissions: verbs, Spaces: authz.AllSpacesExcluding(), EntityTypes: kinds, EntityRefs: refs,
	}}}}
}

// deploymentsOnly is every verb on deployments, which gives no verb on a
// service account.
func deploymentsOnly() apigen.AuthzGrantSource {
	return ruleOn(authz.AllVerbsExcluding(), authz.ExactEntityTypes(apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT), authz.AllEntityRefs())
}

func runAsAccount(id uint64) apigen.AuthzGrantSource {
	return ruleOn(authz.ExactVerbs(runAs), authz.ExactEntityTypes(kServiceAccount),
		apigen.AuthzEntityRefSelector{ExactEntityRefs: apigen.Some(apigen.AuthzEntityRefList{Values: []apigen.AuthzEntityRef{authz.ServiceAccountRef(id)}})})
}

func userForTest(t *testing.T, store *state.Engine, name string) uint64 {
	t.Helper()
	var user uint64
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		var err error
		if user, err = q.NextEntityID(context.Background(), userT); err != nil {
			return err
		}
		b.Apply(context.Background(), pq.UserMutation(pq.Create, apigen.User{ID: user, Name: apigen.Some(name),
			Authentication: apigen.UserAuthentication{WebAuthnID: []byte(name)}, Status: apigen.UserStatus_USER_STATUS_ACTIVE}))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return user
}

func TestAServiceAccountIsWrittenWithItsLaws(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")

	breaksValue(t, w, breaks(apigen.LawLabelTrimmed, ".2"), serviceAccount(pq.Create, 0, 1, " deployer"))
	id := created(mustRun(t, w, serviceAccount(pq.Create, 0, 1, "deployer")), 0)
	refused(t, w, laws.ServiceAccountDuplicateNameErr, 0, serviceAccount(pq.Create, 0, 1, "deployer"))

	refused(t, w, laws.ServiceAccountNotFoundErr, 0, createDeployment(runningAs("web", node.ID, 999)))
	wantClass(t, "a grant that selects an account that does not exist",
		rejected(t, w, grant(pq.Create, 0, 1, "ghost", authz.ExactServiceAccounts(999), adminRule())),
		noAccess(apigen.AuthzVerb_AUTHZ_VERB_VIEW, kServiceAccount, ".5.3[0]"))

	dep := created(mustRun(t, w, createDeployment(runningAs("web", node.ID, id))), 0)
	held := created(mustRun(t, w, grant(pq.Create, 0, 1, "of_the_account", authz.ExactServiceAccounts(id), deploymentsOnly())), 0)
	del := func() apigen.Mutation {
		return mutation(pq.Delete, serviceAccountT, id, w.Version(serviceAccountT, id), apigen.CoreEntityValueOneof{})
	}
	refused(t, w, laws.ServiceAccountInUseErr, 0, del())
	mustRun(t, w, updateDeployment(t, w, dep, func(d *apigen.DeploymentRecord) { d.Deployment.Spec.ServiceAccount = apigen.Maybe[uint64]{} }))
	refused(t, w, laws.ServiceAccountInUseErr, 0, del())
	mustRun(t, w, mutation(pq.Delete, grantT, held, w.Version(grantT, held), apigen.CoreEntityValueOneof{}), del())
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestADeploymentThatRunsAsAnAccountNeedsRunAsOnIt(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	user := apigen.UserAuthor(userForTest(t, store, "operator"))
	deployer := created(mustRun(t, w, serviceAccount(pq.Create, 0, 1, "deployer")), 0)
	other := created(mustRun(t, w, serviceAccount(pq.Create, 0, 1, "other")), 0)
	mustRun(t, w, grant(pq.Create, 0, 1, "deployments", authz.ExactUsers(user.ID), deploymentsOnly()))

	denied := noAccess(runAs, kServiceAccount, ".4.3")
	wantClass(t, "a create that names an account without run_as", rejectedOf(t, w, user, createDeployment(runningAs("web", node.ID, deployer))), denied)
	mustRun(t, w, grant(pq.Create, 0, 1, "run_as_deployer", authz.ExactUsers(user.ID), runAsAccount(deployer)))
	applied, err := w.run(user, []apigen.Mutation{createDeployment(runningAs("web", node.ID, deployer))})
	if err != nil {
		t.Fatalf("a create that names an account with run_as on it: %v", err)
	}
	dep := created(applied, 0)
	wantClass(t, "a change to an account without run_as",
		rejectedOf(t, w, user, updateDeployment(t, w, dep, func(d *apigen.DeploymentRecord) { d.Deployment.Spec.ServiceAccount = apigen.Some(other) })), denied)

	// The saved spec names the account too: a user that holds run_as on no
	// account changes nothing of a deployment that runs as one.
	plain := apigen.UserAuthor(userForTest(t, store, "plain"))
	mustRun(t, w, grant(pq.Create, 0, 1, "deployments_of_plain", authz.ExactUsers(plain.ID), deploymentsOnly()))
	wantClass(t, "a rename of a deployment that runs as an account",
		rejectedOf(t, w, plain, updateDeployment(t, w, dep, func(d *apigen.DeploymentRecord) { d.Deployment.Name = "renamed" })), noAccess(runAs, kServiceAccount))
	wantClass(t, "a write that removes the account",
		rejectedOf(t, w, plain, updateDeployment(t, w, dep, func(d *apigen.DeploymentRecord) { d.Deployment.Spec.ServiceAccount = apigen.Maybe[uint64]{} })), noAccess(runAs, kServiceAccount))
}

func TestAServiceAccountWritesWithItsGrants(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	deployer := created(mustRun(t, w, serviceAccount(pq.Create, 0, 1, "deployer")), 0)
	other := created(mustRun(t, w, serviceAccount(pq.Create, 0, 1, "other")), 0)
	account := apigen.ServiceAccountAuthor(deployer).InInstanceSession(7)

	// A grant that selects every user selects no account.
	mustRun(t, w, grant(pq.Create, 0, 1, "everyone", everyUser(), adminRule()))
	if _, err := w.run(account, []apigen.Mutation{createDeployment(stopped("web", node.ID))}); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("a create by an account that no grant selects = %v, want state.ErrDenied", err)
	}
	mustRun(t, w, grant(pq.Create, 0, 1, "of_the_deployer", authz.ExactServiceAccounts(deployer), deploymentsOnly()))
	applied, err := w.run(account, []apigen.Mutation{createDeployment(stopped("web", node.ID))})
	if err != nil {
		t.Fatalf("a create by an account its grant allows: %v", err)
	}
	md, err := store.Queries().MetadataOf(context.Background(), deploymentT, created(applied, 0))
	if err != nil {
		t.Fatal(err)
	}
	if md.Authorship.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_SERVICE_ACCOUNT || md.Authorship.Author != deployer {
		t.Fatalf("the author of the deployment = %v %d, want the service account", md.Authorship.AuthorKind, md.Authorship.Author)
	}

	// An account runs a deployment as itself and as no other account.
	if _, err := w.run(account, []apigen.Mutation{createDeployment(runningAs("self", node.ID, deployer))}); err != nil {
		t.Fatalf("a deployment that runs as its author: %v", err)
	}
	wantClass(t, "a deployment that runs as another account", rejectedOf(t, w, account, createDeployment(runningAs("as other", node.ID, other))), noAccess(runAs, kServiceAccount, ".4.3"))
	if _, err := w.run(account, []apigen.Mutation{serviceAccount(pq.Create, 0, 1, "made by an account")}); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("a create of an account by an account = %v, want state.ErrDenied", err)
	}
}

func sessionOf(account, instance, node uint64) apigen.Mutation {
	return mutation(pq.Create, instanceSessionT, 0, 1, apigen.CoreEntityValueOneof{InstanceSession: &apigen.InstanceSession{
		ServiceAccountID: account, InstanceID: instance, NodeID: node, SecretHash: instancesession.SecretHash("secret")}})
}

func TestANodeStatesTheSessionOfAnInstanceItRuns(t *testing.T) {
	w, store := open(t)
	ctx := context.Background()
	primary := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	worker := nodestest.EnsureNode(store, "worker", "worker-id", netip.MustParseAddr("10.0.0.2"), "")
	deployer := created(mustRun(t, w, serviceAccount(pq.Create, 0, 1, "deployer")), 0)
	other := created(mustRun(t, w, serviceAccount(pq.Create, 0, 1, "other")), 0)
	dep := created(mustRun(t, w, createDeployment(runningAs("web", worker.ID, deployer))), 0)
	plain := created(mustRun(t, w, createDeployment(stopped("plain", worker.ID))), 0)
	inst := statetest.CreateInstance(store, dep, 1, worker.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	plainInst := statetest.CreateInstance(store, plain, 1, worker.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	sessions := w.in(apigen.OperationGroup_OPERATION_GROUP_INSTANCE_SESSION)
	byWorker, byPrimary := apigen.NodeAuthor(worker.ID), apigen.NodeAuthor(primary.ID)

	wantClass(t, "two mutations", rejectedOf(t, sessions, byWorker, sessionOf(deployer, inst.ID, worker.ID), sessionOf(deployer, inst.ID, worker.ID)),
		againstGroup(apigen.GroupRule_GROUP_RULE_INSTANCE_SESSION_SHAPE))
	wantClass(t, "a write of another entity", rejectedOf(t, sessions, byWorker, serviceAccount(pq.Create, 0, 1, "x")),
		againstGroup(apigen.GroupRule_GROUP_RULE_INSTANCE_SESSION_SHAPE))
	short := sessionOf(deployer, inst.ID, worker.ID)
	short.Body.Payload.Value.Value.InstanceSession.SecretHash = []byte{1, 2, 3}
	if _, err := sessions.run(byWorker, []apigen.Mutation{short}); err == nil {
		t.Fatal("a session whose hash is not 32 bytes was taken")
	}
	create := apigen.AuthzVerb_AUTHZ_VERB_CREATE
	wantClass(t, "an instance of another node", rejectedOf(t, sessions, byPrimary, sessionOf(deployer, inst.ID, primary.ID)), noAccess(create, kServiceAccount))
	wantClass(t, "an instance that runs as no account", rejectedOf(t, sessions, byWorker, sessionOf(deployer, plainInst.ID, worker.ID)), noAccess(create, kServiceAccount))
	wantClass(t, "an instance that does not exist", rejectedOf(t, sessions, byWorker, sessionOf(deployer, 999, worker.ID)), noAccess(create, kServiceAccount))
	wantClass(t, "another account than the instance runs as", rejectedOf(t, sessions, byWorker, sessionOf(other, inst.ID, worker.ID)),
		againstGroup(apigen.GroupRule_GROUP_RULE_INSTANCE_SESSION_ACCOUNT))
	wantClass(t, "another node than the author", rejectedOf(t, sessions, byWorker, sessionOf(deployer, inst.ID, primary.ID)),
		againstGroup(apigen.GroupRule_GROUP_RULE_INSTANCE_SESSION_ACCOUNT))
	if _, err := sessions.run(apigen.UserAuthor(1), []apigen.Mutation{sessionOf(deployer, inst.ID, worker.ID)}); !errors.Is(err, state.ErrAuthor) {
		t.Fatalf("a session stated by a user = %v, want state.ErrAuthor", err)
	}
	if _, err := w.run(store.Self(), []apigen.Mutation{sessionOf(deployer, inst.ID, worker.ID)}); err == nil {
		t.Fatal("a session was taken by the group of entity writes")
	}

	applied, err := sessions.run(byWorker, []apigen.Mutation{sessionOf(deployer, inst.ID, worker.ID)})
	if err != nil {
		t.Fatalf("a session of an instance the node runs: %v", err)
	}
	row, err := store.Queries().GetInstanceSession(ctx, created(applied, 0))
	if err != nil {
		t.Fatal(err)
	}
	if row.Value.ID != created(applied, 0) || row.Value.ServiceAccountID != deployer || row.Value.InstanceID != inst.ID || row.Value.NodeID != worker.ID {
		t.Fatalf("the session held = %+v", row.Value)
	}
	if md := row.Meta; md.Authorship.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || md.Authorship.Author != worker.ID || md.CreatedTime == 0 {
		t.Fatalf("the metadata of the session = %+v", md)
	}

	account := func() (uint64, bool) {
		t.Helper()
		id, ok, err := state.InstanceAccount(ctx, store.Queries(), inst.ID, worker.ID)
		if err != nil {
			t.Fatal(err)
		}
		return id, ok
	}
	if id, ok := account(); !ok || id != deployer {
		t.Fatalf("the account of the instance = %d %v, want the deployer", id, ok)
	}
	// The instance runs version 1 of the deployment: the account that
	// version names stays its account when a later version names none.
	mustRun(t, w, updateDeployment(t, w, dep, func(d *apigen.DeploymentRecord) { d.Deployment.Spec.ServiceAccount = apigen.Maybe[uint64]{} }))
	if id, ok := account(); !ok || id != deployer {
		t.Fatalf("the account of an instance of an earlier version = %d %v, want the deployer", id, ok)
	}
	statetest.SetInstanceState(store, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	if _, ok := account(); ok {
		t.Fatal("a final instance runs as an account")
	}
	wantClass(t, "a final instance", rejectedOf(t, sessions, byWorker, sessionOf(deployer, inst.ID, worker.ID)), noAccess(create, kServiceAccount))
	if err := store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}
