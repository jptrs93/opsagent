package state_test

import (
	"context"
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func nodeOf(t *testing.T, store *state.Engine, id uint64) apigen.Node {
	t.Helper()
	row, err := store.Queries().GetNodeRowByID(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	return row.Event.Value
}

func nodeUpdate(t *testing.T, w *writes, id uint64, change func(*apigen.Node)) apigen.Mutation {
	t.Helper()
	node := nodeOf(t, w.Engine, id)
	change(&node)
	return mutation(pq.Update, nodeT, id, w.Version(nodeT, id), apigen.CoreEntityValueOneof{Node: &node})
}

func TestAWriteOfANodeChangesItsNameAndItsDraining(t *testing.T) {
	w, store := open(t)
	primary := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	worker := nodestest.EnsureNode(store, "worker", "worker-id", netip.MustParseAddr("10.0.0.2"), "")
	draining := apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING
	normal := apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL

	refused(t, w, laws.ErrDuplicateNodeName, 0, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Operator.Name = "primary" }))
	refused(t, w, state.ErrUnchanged, 0, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) {}))
	breaksValue(t, w, breaks(apigen.LawLabelTrimmed, ".4.1"), nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Operator.Name = " w" }))
	refused(t, w, laws.ErrFixed, 0, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Reported.WgPublicKey = "other" }))
	refused(t, w, laws.ErrFixed, 0, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Operator.Roles = []apigen.NodeRole{nodes.NodeRolePrimary} }))
	breaksValue(t, w, breaks(apigen.LawNodePrimaryNotDrained, ".2"), nodeUpdate(t, w, primary.ID, func(n *apigen.Node) { n.Status = draining }))
	refused(t, w, laws.ErrNodeNotMember, 0, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) {
		n.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_CANCELLED
	}))
	absent := nodeOf(t, store, worker.ID)
	absent.ID = 999
	refused(t, w, state.ErrNodeNotFound, 0, mutation(pq.Update, nodeT, 999, 2, apigen.CoreEntityValueOneof{Node: &absent}))
	refused(t, w, state.ErrNotWritable, 0, mutation(pq.Delete, nodeT, worker.ID, w.Version(nodeT, worker.ID), apigen.CoreEntityValueOneof{}))

	// The two nodes exchange names in one write.
	mustRun(t, w,
		nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Operator.Name = "primary" }),
		nodeUpdate(t, w, primary.ID, func(n *apigen.Node) { n.Operator.Name = "worker" }),
	)
	if got := nodeOf(t, store, worker.ID); got.Operator.Name != "primary" || got.Reported.Identifier != "worker-id" {
		t.Fatalf("the worker after the rename = %+v, want the new name and its identifier", got)
	}
	mustRun(t, w, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Status = draining }))
	if _, err := nodes.MemberNodeIDByIdentifier(store.Queries(), "worker-id"); err != nil {
		t.Fatalf("a draining node stays a member: %v", err)
	}
	mustRun(t, w, nodeUpdate(t, w, worker.ID, func(n *apigen.Node) { n.Status = normal }))
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}
