package core

import (
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// takeNodeStatus returns the write of the status of the node the session
// stated since the last take, and nil when it stated none.
func takeNodeStatus(t *testing.T, out *outbox) *apigen.NodeWrite {
	t.Helper()
	var found *apigen.NodeWrite
	for {
		select {
		case msg := <-out.ch:
			if msg.Write.Present && msg.Write.Value.Write.OperationGroupID == apigen.OperationGroup_OPERATION_GROUP_NODE_STATUS {
				if found != nil {
					t.Fatalf("the session stated two statuses of the node: %+v and %+v", found, msg.Write.Value)
				}
				w := msg.Write.Value
				found = &w
			}
		default:
			return found
		}
	}
}

func unchangedReply(seq uint64) *apigen.NodeWriteReply {
	return &apigen.NodeWriteReply{Seq: seq, Refused: apigen.Some(apigen.OperationError{Rejection: apigen.OperationRejection{Value: apigen.OperationRejectionValueOneof{
		Group: &apigen.GroupRejection{Group: apigen.OperationGroup_OPERATION_GROUP_NODE_STATUS, Rule: apigen.GroupRule_GROUP_RULE_UNCHANGED},
	}}})}
}

func TestTheNodeStatesItsStatusAfterTheSnapshotOneWriteAtATime(t *testing.T) {
	const nodeID uint64 = 4
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	tc := newTestCore(t, nodeID, dbPath)
	sess := tc.newSession()
	report := func(nodeVersion uint32, failures ...apigen.ReconcileFailure) {
		tc.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{NodeStatus: &apigen.NodeReportedStatus{NodeVersion: nodeVersion, Failures: failures}}})
	}
	answer := func(reply *apigen.NodeWriteReply) {
		t.Helper()
		if ours, err := sess.node.answered(reply); !ours || err != nil {
			t.Fatalf("the answer of write %d: ours = %v, %v", reply.Seq, ours, err)
		}
	}

	report(3)
	if w := takeNodeStatus(t, sess.out); w != nil {
		t.Fatalf("a status was stated before the snapshot of the session: %+v", w)
	}
	sess.node.snapshot(6)
	first := takeNodeStatus(t, sess.out)
	if first == nil || len(first.Write.Mutations) != 1 {
		t.Fatalf("the status after the snapshot = %+v", first)
	}
	m := first.Write.Mutations[0]
	stated := m.Entity().Value.NodeReportedStatus
	if m.Kind() != apigen.MutationKind_MUTATION_KIND_UPDATE || m.EntityID() != nodeID || m.Header.Version != 7 || stated.NodeID != nodeID || stated.NodeVersion != 3 {
		t.Fatalf("the status is a %v of node %d at version %d that states %+v, want an update of node %d at version 7 of version 3 of the node", m.Kind(), m.EntityID(), m.Header.Version, stated, nodeID)
	}

	report(4)
	report(5, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: "the proxy crashed"})
	if w := takeNodeStatus(t, sess.out); w != nil {
		t.Fatalf("a second status was stated before the first was answered: %+v", w)
	}
	if ours, _ := sess.node.answered(&apigen.NodeWriteReply{Seq: first.Seq + 9}); ours {
		t.Fatal("the answer of another write was taken as the answer of the status")
	}
	answer(&apigen.NodeWriteReply{Seq: first.Seq})
	second := takeNodeStatus(t, sess.out)
	if second == nil || second.Write.Mutations[0].Header.Version != 8 || second.Write.Mutations[0].Entity().Value.NodeReportedStatus.NodeVersion != 5 {
		t.Fatalf("the status after the answer = %+v, want version 8 with the last status the reconciler reported", second)
	}
	answer(&apigen.NodeWriteReply{Seq: second.Seq})
	report(5, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: "the proxy crashed"})
	if w := takeNodeStatus(t, sess.out); w != nil {
		t.Fatalf("the status the primary holds was stated again: %+v", w)
	}

	same := tc.newSession()
	same.node.snapshot(8)
	if w := takeNodeStatus(t, same.out); w != nil {
		t.Fatalf("a new session whose snapshot states the version the node stored stated the status again: %+v", w)
	}
	if err := tc.store.Close(); err != nil {
		t.Fatal(err)
	}
	tc = newTestCore(t, nodeID, dbPath)
	report(5, apigen.ReconcileFailure{Part: apigen.ReconcilePart_RECONCILE_PART_PROXY, Reason: "the proxy crashed"})
	restarted := tc.newSession()
	restarted.node.snapshot(8)
	if w := takeNodeStatus(t, restarted.out); w != nil {
		t.Fatalf("a node that started again and reconciled to the status the primary holds stated it again: %+v", w)
	}

	again := tc.newSession()
	again.node.snapshot(9)
	held := takeNodeStatus(t, again.out)
	if held == nil || held.Write.Mutations[0].Header.Version != 10 {
		t.Fatalf("a session whose snapshot states another version than the node stored states the status once at the version after it: %+v", held)
	}
	if ours, err := again.node.answered(unchangedReply(held.Seq)); !ours || err != nil {
		t.Fatalf("a status refused as unchanged: ours = %v, %v", ours, err)
	}
	learnt := tc.newSession()
	learnt.node.snapshot(9)
	if w := takeNodeStatus(t, learnt.out); w != nil {
		t.Fatalf("the status the primary refused as unchanged was stated again in the next session: %+v", w)
	}
	again = learnt
	report(6)
	next := takeNodeStatus(t, again.out)
	if next == nil || next.Write.Mutations[0].Header.Version != 10 {
		t.Fatalf("the status after one the primary held = %+v, want version 10, as the refused write made none", next)
	}
	refused := &apigen.NodeWriteReply{Seq: next.Seq, Refused: apigen.Some(apigen.OperationError{Rejection: apigen.OperationRejection{Value: apigen.OperationRejectionValueOneof{Stale: &apigen.Stale{}}}})}
	if ours, err := again.node.answered(refused); !ours || err == nil {
		t.Fatalf("a status refused as stale: ours = %v, %v, want an error that ends the session", ours, err)
	}
}

func TestANodeWithNoFirstStatusCreatesIt(t *testing.T) {
	const nodeID uint64 = 4
	tc := newTestCore(t, nodeID, filepath.Join(t.TempDir(), "secondary.db"))
	sess := tc.newSession()
	sess.node.snapshot(0)
	if w := takeNodeStatus(t, sess.out); w != nil {
		t.Fatalf("a node whose reconciler reported no status stated %+v", w)
	}
	tc.Report(apigen.ReconcilerStatus{Value: apigen.ReconcilerStatusValueOneof{NodeStatus: &apigen.NodeReportedStatus{NodeVersion: 2}}})
	w := takeNodeStatus(t, sess.out)
	if w == nil || w.Write.Mutations[0].Kind() != apigen.MutationKind_MUTATION_KIND_CREATE || w.Write.Mutations[0].Header.Version != 1 {
		t.Fatalf("the first status of a node = %+v, want a create at version 1", w)
	}
}
