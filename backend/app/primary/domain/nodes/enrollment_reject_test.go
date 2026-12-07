package nodes

import (
	"bytes"
	"context"
	"errors"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func workerReported(identifier, underlay string, hostAddresses ...string) apigen.NodeReported {
	return apigen.NodeReported{Identifier: identifier, UnderlayAddress: mustAddr(underlay), WgPublicKey: statetest.WGKeyOf(identifier), HostAddresses: addrs(hostAddresses...)}
}

func requestEnrollment(t testing.TB, store *state.Engine, reported apigen.NodeReported) (id uint64, blockSeq int64) {
	t.Helper()
	id, blockSeq, err := statetest.RequestEnrollment(store, reported)
	if err != nil {
		t.Fatalf("request for enrolment of %q: %v", reported.Identifier, err)
	}
	return id, blockSeq
}

// accept states the accept of the request of the node under name, as the
// node of the primary, and returns the member it makes.
func accept(t testing.TB, store *state.Engine, id uint64, name string) *state.Node {
	t.Helper()
	if _, err := statetest.AcceptEnrollment(store, store.Self(), id, name); err != nil {
		t.Fatalf("the accept of the node %d: %v", id, err)
	}
	for _, node := range ListNodes(store.Queries()) {
		if node.ID == id {
			return node
		}
	}
	t.Fatalf("the accepted node %d is not listed", id)
	return nil
}

func groupRule(err error) apigen.GroupRule {
	var group *apigen.GroupError
	if errors.As(err, &group) {
		return group.Rule
	}
	return apigen.GroupRule_GROUP_RULE_UNSPECIFIED
}

func brokenLaw(err error) apigen.Law {
	var law *apigen.LawError
	if errors.As(err, &law) {
		return law.Law
	}
	return apigen.Law{}
}

func TestARequestOfAnIdentifierTheClusterHoldsIsRefusedAndWritesNothing(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ctx := context.Background()
	primary := ensureNode(store, "primary", "primary", testUnderlay, "")
	requestEnrollment(t, store, workerReported("pending", "192.0.2.8"))
	before := fingerprint(t, store)
	if _, _, err := statetest.RequestEnrollment(store, workerReported(primary.Identifier, "192.0.2.9")); brokenLaw(err) != apigen.LawNodeNodeIdentifier {
		t.Fatalf("a request of the identifier of the primary = %v, want the law of the node identifier", err)
	}
	if _, _, err := statetest.RequestEnrollment(store, workerReported("pending", "192.0.2.10")); brokenLaw(err) != apigen.LawNodeNodeIdentifier {
		t.Fatalf("a second request of a pending identifier = %v, want the law of the node identifier", err)
	}
	if !bytes.Equal(before, fingerprint(t, store)) {
		t.Fatal("a refused request changed state or the last block")
	}

	id, _ := requestEnrollment(t, store, workerReported("worker", "192.0.2.2"))
	accept(t, store, id, "worker")
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	before = fingerprint(t, store)
	if _, _, err := statetest.RequestEnrollment(store, workerReported("worker", "192.0.2.3")); brokenLaw(err) != apigen.LawNodeNodeIdentifier {
		t.Fatalf("a request of the identifier of a member = %v, want the law of the node identifier", err)
	}
	if !bytes.Equal(before, fingerprint(t, store)) {
		t.Fatal("a refused request changed state or the last block")
	}
	select {
	case <-sub:
		t.Fatal("a refused request published a block")
	default:
	}
	row, err := store.Queries().GetNodeRowByIdentifier(ctx, "worker")
	if err != nil {
		t.Fatal(err)
	}
	if row.Event.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL || row.Event.Value.Reported.UnderlayAddress.Addr().String() != "192.0.2.2" {
		t.Fatalf("member row after the refused request = %+v", row.Event.Value)
	}
}

func TestARejectedRequestIsClosedForGood(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	id, _ := requestEnrollment(t, store, workerReported("worker", "192.0.2.2"))
	if _, err := statetest.RejectEnrollment(store, store.Self(), id); err != nil {
		t.Fatalf("the reject: %v", err)
	}
	node := latestNodeEvent(t, store, "worker")
	if node.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED || nodeVersion(t, store, id) != 2 {
		t.Fatalf("rejected node = %+v at version %d", node.Value, nodeVersion(t, store, id))
	}
	if a := node.Meta.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.Author != store.Self().ID {
		t.Fatalf("the rejection is authored by %v %d, want the node of the primary", a.AuthorKind, a.Author)
	}
	if members := ListNodes(store.Queries()); len(members) != 1 {
		t.Fatalf("a rejected node is listed as a member: %+v", members)
	}
	before := fingerprint(t, store)
	if _, err := statetest.RejectEnrollment(store, store.Self(), id); !errors.Is(err, state.ErrUnchanged) {
		t.Fatalf("a second rejection = %v, want the refusal of an update that changes nothing", err)
	}
	if _, err := statetest.AcceptEnrollment(store, store.Self(), id, "worker"); groupRule(err) != apigen.GroupRule_GROUP_RULE_NODE_STATUS_CHANGE {
		t.Fatalf("accepting a rejected request = %v, want the rule of a change of the status of a node", err)
	}
	if _, _, err := statetest.RequestEnrollment(store, workerReported("worker", "192.0.2.2")); brokenLaw(err) != apigen.LawNodeNodeIdentifier {
		t.Fatalf("a request of a rejected identifier = %v, want the law of the node identifier", err)
	}
	if !bytes.Equal(before, fingerprint(t, store)) {
		t.Fatal("a refused write changed state or the last block")
	}
}

func TestAcceptAndRejectRefuseARequestThatChanged(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	reported := workerReported("worker", "192.0.2.2")
	id, _ := requestEnrollment(t, store, reported)
	stale, staleReject := statetest.Accepted(store, id, "worker"), statetest.Rejected(store, id)
	if _, err := statetest.WriteEntities(store, store.Self(), statetest.NodeUpdate(store, id, func(n *apigen.Node) { n.Operator.Name = "renamed" })); err != nil {
		t.Fatalf("renaming the request: %v", err)
	}
	if _, err := statetest.WriteEntities(store, store.Self(), stale); !errors.Is(err, state.ErrVersion) {
		t.Fatalf("accept of a request that changed = %v, want a stale refusal", err)
	}
	if _, err := statetest.WriteEntities(store, store.Self(), staleReject); !errors.Is(err, state.ErrVersion) {
		t.Fatalf("reject of a request that changed = %v, want a stale refusal", err)
	}
	if members := ListNodes(store.Queries()); len(members) != 1 || members[0].ID != store.Self().ID {
		t.Fatalf("a stale accept made a member: %+v", members)
	}
	missing := statetest.Accepted(store, id, "worker")
	missing.Header.EntityID = id + 50
	missing.Entity().Value.Node.ID = id + 50
	if _, err := statetest.WriteEntities(store, store.Self(), missing); !errors.Is(err, state.ErrNodeNotFound) {
		t.Fatalf("accept of a node that does not exist = %v, want ErrNodeNotFound", err)
	}
	accept(t, store, id, "worker")
}

func TestAnAcceptStatesTheSoftwareOfTheNodeAndWritesNothingElse(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ctx := context.Background()
	id, _ := requestEnrollment(t, store, workerReported("worker", "192.0.2.2"))

	noSoftware := statetest.Accepted(store, id, "worker")
	noSoftware.Entity().Value.Node.Software = apigen.Maybe[apigen.NodeSoftware]{}
	if _, err := statetest.WriteEntities(store, store.Self(), noSoftware); !errors.Is(err, laws.ErrNodeSoftwareMissing) {
		t.Fatalf("an accept with no software = %v, want rule 11", err)
	}
	noHash := statetest.Accepted(store, id, "worker")
	noHash.Entity().Value.Node.Software.Value.Net.Sha256 = apigen.Maybe[[]byte]{}
	if _, err := statetest.WriteEntities(store, store.Self(), noHash); !errors.Is(err, laws.ErrNodeSoftwareHash) {
		t.Fatalf("an accept with a release that states no hash = %v, want rule 11", err)
	}

	accepted, err := statetest.AcceptEnrollment(store, store.Self(), id, "worker")
	if err != nil {
		t.Fatal(err)
	}
	blocks, err := store.Queries().Blocks(ctx, accepted.BlockSeq-1, accepted.BlockSeq)
	if err != nil || len(blocks) != 1 {
		t.Fatalf("reading block %d: %v", accepted.BlockSeq, err)
	}
	if events := blocks[0].Core.Value.Events; len(events) != 1 || len(events[0].Mutations) != 1 {
		t.Fatalf("the block of the accept holds %+v, want the update of the node alone", events)
	}
	records, err := store.Queries().ListActiveDeployments(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if len(records) != 0 {
		t.Fatalf("the accept wrote the deployments %+v", records)
	}
	row, err := store.Queries().GetNodeRowByID(ctx, id)
	if err != nil {
		t.Fatal(err)
	}
	if got := row.Event.Value.Software; !got.Present || got.Value.Agent.Version != statetest.Software().Agent.Version {
		t.Fatalf("the accepted node states the software %+v", got)
	}

	upgrade := func(version string, hash bool) apigen.Mutation {
		return statetest.NodeUpdate(store, id, func(n *apigen.Node) {
			n.Software.Value.Agent = apigen.SoftwareRelease{Version: version}
			if hash {
				n.Software.Value.Agent.Sha256 = apigen.Some(make([]byte, 32))
			}
		})
	}
	if _, err := statetest.WriteEntities(store, store.Self(), upgrade("v0.0.2", false)); !errors.Is(err, laws.ErrNodeSoftwareHash) {
		t.Fatalf("an upgrade that states no hash = %v, want rule 11", err)
	}
	if _, err := statetest.WriteEntities(store, store.Self(), upgrade("v0.0.2", true)); err != nil {
		t.Fatalf("an upgrade: %v", err)
	}
}
