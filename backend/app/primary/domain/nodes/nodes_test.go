package nodes

import (
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func testNode(store *state.Engine, identifier string) *state.Node {
	return ensureNode(store, identifier, identifier, testUnderlay, "")
}

func TestANewClusterHoldsTheNodeOfThePrimary(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()

	nodes := ListNodes(store.Queries())
	if len(nodes) != 1 {
		t.Fatalf("node count = %d, want 1: %+v", len(nodes), nodes)
	}
	node := nodes[0]
	if node.Name != "primary" || node.Identifier != "primary" {
		t.Fatalf("node identity = name %q identifier %q, want primary/primary", node.Name, node.Identifier)
	}
	if node.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL {
		t.Fatalf("primary status = %v, want member normal", node.Status)
	}
	if len(node.Roles) != 1 || node.Roles[0] != NodeRolePrimary {
		t.Fatalf("primary roles = %+v, want primary", node.Roles)
	}
}

func TestAcceptEnrollmentRequestCreatesNode(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	reported := workerReported("requesting-id", "10.0.0.2")
	id, _ := requestEnrollment(t, store, reported)
	pending := latestNodeEvent(t, store, "requesting-id")
	if pending.Value.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED || pending.Value.Operator.Name != "requesting-id" || pending.Value.Operator.EnrolledTime.Present {
		t.Fatalf("pending node = %+v, want a request for enrolment named by its identifier", pending.Value)
	}
	if members := ListNodes(store.Queries()); len(members) != 1 || members[0].ID != store.Self().ID {
		t.Fatalf("requested node listed as member: %+v", members)
	}

	accepted := accept(t, store, id, "secondary-1")
	if accepted.Status != apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL || accepted.ID != id || accepted.Name != "secondary-1" {
		t.Fatalf("accepted = %+v, want the member secondary-1", accepted)
	}
	nodes := ListNodes(store.Queries())
	if len(nodes) != 2 {
		t.Fatalf("node count = %d, want the primary and the accepted node: %+v", len(nodes), nodes)
	}
	node := nodes[1]
	if node.Name != "secondary-1" || node.Identifier != "requesting-id" {
		t.Fatalf("node identity = name %q identifier %q, want secondary-1/requesting-id", node.Name, node.Identifier)
	}
	if node.ID != id {
		t.Fatalf("node id = %d, want request id %d", node.ID, id)
	}
	if node.EnrolledAt.IsZero() || node.CreatedAt.IsZero() {
		t.Fatalf("node timestamps = %+v, want created and enrolled set", node)
	}
	if len(node.Roles) != 1 || node.Roles[0] != NodeRoleSecondary {
		t.Fatalf("node roles = %+v, want secondary", node.Roles)
	}
	if node.UnderlayAddress.String() != "10.0.0.2" {
		t.Fatalf("node underlay address = %v, want 10.0.0.2", node.UnderlayAddress)
	}
	if node.WGPublicKey != reported.WgPublicKey {
		t.Fatalf("node wg public key = %q, want %q", node.WGPublicKey, reported.WgPublicKey)
	}
	row := latestNodeEvent(t, store, "requesting-id")
	if !row.Value.Invite.Present {
		t.Fatal("the accepted node no longer names the invite its request followed")
	}
	if a := row.Meta.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || a.Author != store.Self().ID || a.Version != 2 {
		t.Fatalf("the accept is authored by %v %d at version %d, want the node of the primary at version 2", a.AuthorKind, a.Author, a.Version)
	}
}
