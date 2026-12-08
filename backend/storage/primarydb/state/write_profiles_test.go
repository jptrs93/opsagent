package state_test

import (
	"context"
	"errors"
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const nodeProfileT = apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE

const (
	keyA = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
	keyB = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"
)

func profile(kind apigen.MutationKind, id uint64, version uint32, name string, ssh *apigen.SshServer) apigen.Mutation {
	p := &apigen.NodeProfile{ID: id, Name: name}
	if ssh != nil {
		p.Ssh = apigen.Some(*ssh)
	}
	return mutation(kind, nodeProfileT, id, version, apigen.CoreEntityValueOneof{NodeProfile: p})
}

func sudoProfile(name string, users ...string) apigen.Mutation {
	p := &apigen.NodeProfile{Name: name, Sudo: apigen.Some(apigen.Sudo{PasswordlessUsers: users})}
	return mutation(pq.Create, nodeProfileT, 0, 1, apigen.CoreEntityValueOneof{NodeProfile: p})
}

// keysOnly is an Exact section that accepts the keys for the account ops
// alone.
func keysOnly(keys ...string) *apigen.SshServer {
	access := apigen.SshAccess{Users: []string{"ops"}}
	for _, k := range keys {
		access.AuthorizedKeys = append(access.AuthorizedKeys, apigen.AuthorizedKey{Key: k})
	}
	ssh := &apigen.SshServer{Mode: apigen.SshKeysMode_SSH_KEYS_MODE_EXACT}
	if len(keys) > 0 {
		ssh.Access = []apigen.SshAccess{access}
	}
	return ssh
}

func TestANodeProfileIsWrittenWithItsLaws(t *testing.T) {
	w, store := open(t)
	worker := nodestest.EnsureNode(store, "worker", "worker-id", netip.MustParseAddr("10.0.0.2"), "")

	breaksValue(t, w, breaks(apigen.LawSshServerExactNeedsAWayIn, ".3"), profile(pq.Create, 0, 1, "ops", keysOnly()))
	breaksValue(t, w, breaks(apigen.LawSshAccessKeysUnique, ".3.3[0].2[1].1"), profile(pq.Create, 0, 1, "ops", keysOnly(keyA, keyA+" other comment")))
	breaksValue(t, w, breaks(apigen.LawSshAccessKeysOneLine, ".3.3[0].2[0].1"), profile(pq.Create, 0, 1, "ops", keysOnly(keyA+"\n"+keyB)))
	breaksValue(t, w, breaks(apigen.LawLabelTrimmed, ".2"), profile(pq.Create, 0, 1, " ops", nil))
	twice := keysOnly(keyA)
	twice.Access[0].Users = []string{"ops", "deploy", "ops"}
	breaksValue(t, w, breaks(apigen.LawSshAccessUsersUnique, ".3.3[0].1[2]"), profile(pq.Create, 0, 1, "ops", twice))
	badName := keysOnly(keyA)
	badName.Access[0].Users = []string{"ops", "Ops/../root"}
	breaksValue(t, w, breaks(apigen.LawSshAccessUserIsAnAccountName, ".3.3[0].1[1]"), profile(pq.Create, 0, 1, "ops", badName))
	noUser := keysOnly(keyA)
	noUser.Access[0].Users = nil
	breaksValue(t, w, breaks(apigen.LawSshAccessHasAUser, ".3.3[0].1"), profile(pq.Create, 0, 1, "ops", noUser))
	noKey := keysOnly(keyA)
	noKey.Access[0].AuthorizedKeys = nil
	noKey.PasswordAuthentication = true
	breaksValue(t, w, breaks(apigen.LawSshAccessHasAKey, ".3.3[0].2"), profile(pq.Create, 0, 1, "ops", noKey))
	breaksValue(t, w, breaks(apigen.LawSudoUserIsAnAccountName, ".4.1[0]"), sudoProfile("ops", "ALL"))
	breaksValue(t, w, breaks(apigen.LawSudoUsersUnique, ".4.1[1]"), sudoProfile("ops", "ops", "ops"))
	mustRun(t, w, sudoProfile("admins", "ops", "deploy"))
	inTwoGroups := keysOnly(keyA)
	inTwoGroups.Access = append(inTwoGroups.Access, apigen.SshAccess{Users: []string{"ops"}, AuthorizedKeys: []apigen.AuthorizedKey{{Key: keyB}}})
	mustRun(t, w, profile(pq.Create, 0, 1, "two groups", inTwoGroups))
	addedNoKeys := &apigen.SshServer{Mode: apigen.SshKeysMode_SSH_KEYS_MODE_ADDED}
	mustRun(t, w, profile(pq.Create, 0, 1, "own keys", addedNoKeys))

	id := mustRun(t, w, profile(pq.Create, 0, 1, "ops", keysOnly(keyA)))[0].Mutation.EntityID()
	refused(t, w, laws.NodeProfileDuplicateNameErr, 0, profile(pq.Create, 0, 1, "ops", nil))
	mustRun(t, w, profile(pq.Create, 0, 1, "unmanaged", nil))

	refused(t, w, laws.NodeProfileNotFoundErr, 0, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Profile = apigen.Some[uint64](999) }))
	mustRun(t, w, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Profile = apigen.Some(id) }))
	refused(t, w, laws.NodeProfileInUseErr, 0, mutation(pq.Delete, nodeProfileT, id, w.Version(nodeProfileT, id), apigen.CoreEntityValueOneof{}))

	mustRun(t, w,
		nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Profile = apigen.Maybe[uint64]{} }),
		mutation(pq.Delete, nodeProfileT, id, w.Version(nodeProfileT, id), apigen.CoreEntityValueOneof{}),
	)
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestTheProfileOfANodeIsChangedWithThePermissionOfTheCluster(t *testing.T) {
	w, store := open(t)
	worker := nodestest.EnsureNode(store, "worker", "worker-id", netip.MustParseAddr("10.0.0.2"), "")
	var user uint64
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		var err error
		if user, err = q.NextEntityID(context.Background(), userT); err != nil {
			return err
		}
		b.Apply(context.Background(), pq.UserMutation(pq.Create, apigen.User{ID: user, Name: apigen.Some("operator"),
			Authentication: apigen.UserAuthentication{WebAuthnID: []byte{1}}, Status: apigen.UserStatus_USER_STATUS_ACTIVE}))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	nodesOnly := apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Rule: &apigen.AuthzRule{Effect: allowAll(), Selector: apigen.AuthzSelector{
		Permissions: apigen.AuthzPermissionSelector{AllVerbsExcluding: apigen.Some(apigen.AuthzVerbList{})},
		Spaces:      apigen.AuthzSpaceSelector{AllSpacesExcluding: apigen.Some(apigen.SpaceIdList{})},
		EntityTypes: apigen.AuthzEntityTypeSelector{ExactEntityTypes: apigen.Some(apigen.AuthzEntityKindList{Values: []apigen.AuthzEntityKind{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE}})},
		EntityRefs:  apigen.AuthzEntityRefSelector{AllEntityRefsExcluding: apigen.Some(apigen.AuthzEntityRefList{})},
	}}}}
	mustRun(t, w, grant(pq.Create, 0, 1, "nodes", apigen.AuthzUserSelector{ExactUsers: apigen.Some(apigen.UserIdList{Values: []uint64{user}})}, nodesOnly))
	id := mustRun(t, w, profile(pq.Create, 0, 1, "ops", keysOnly(keyA)))[0].Mutation.EntityID()

	if _, err := w.run(apigen.UserAuthor(user), []apigen.Mutation{profile(pq.Create, 0, 1, "mine", keysOnly(keyB))}); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("a create of a profile without the permission of the cluster = %v, want state.ErrDenied", err)
	}
	if _, err := w.run(apigen.UserAuthor(user), []apigen.Mutation{nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Operator.Name = "renamed" })}); err != nil {
		t.Fatalf("a rename of a node with update on the node: %v", err)
	}
	if got := rejectedOf(t, w, apigen.UserAuthor(user), nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Profile = apigen.Some(id) })); got != noAccess(apigen.AuthzVerb_AUTHZ_VERB_UPDATE, kOfCluster, ".9") {
		t.Fatalf("a change of the profile of a node without update on the cluster = %q", got)
	}
}

func TestTheProjectionOfANodeHoldsItsProfile(t *testing.T) {
	w, store := open(t)
	worker := nodestest.EnsureNode(store, "worker", "worker-id", netip.MustParseAddr("10.0.0.2"), "")
	held := func() *apigen.DesiredProfile {
		t.Helper()
		if err := store.CheckProjection(context.Background()); err != nil {
			t.Fatal(err)
		}
		p, err := projection.ProfileOf(store.Projection().Tree(), worker.ID)
		if err != nil {
			t.Fatal(err)
		}
		return p
	}
	id := mustRun(t, w, profile(pq.Create, 0, 1, "ops", keysOnly(keyA)))[0].Mutation.EntityID()
	if p := held(); p != nil {
		t.Fatalf("a node that references no profile holds %+v", p)
	}
	mustRun(t, w, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Profile = apigen.Some(id) }))
	if p := held(); p == nil || p.Profile.ID != id || p.Version != 1 || len(p.Profile.Ssh.Value.Access[0].AuthorizedKeys) != 1 {
		t.Fatalf("the profile of the node = %+v, want profile %d at version 1", p, id)
	}
	mustRun(t, w, profile(pq.Update, id, 2, "ops", keysOnly(keyA, keyB)))
	if p := held(); p == nil || p.Version != 2 || len(p.Profile.Ssh.Value.Access[0].AuthorizedKeys) != 2 {
		t.Fatalf("the profile of the node after an update = %+v, want version 2 with two keys", p)
	}
	mustRun(t, w, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Profile = apigen.Maybe[uint64]{} }))
	if p := held(); p != nil {
		t.Fatalf("a node that references no profile any more holds %+v", p)
	}
}
