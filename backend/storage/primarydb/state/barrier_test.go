package state

import (
	"path/filepath"
	"testing"
)

func newTestBarrier(t *testing.T, stamp int64) *Engine {
	t.Helper()
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { s.Close() })
	s.View(func() {
		for _, nodeID := range []uint64{1, 2} {
			s.scheduler.routeChanged[nodeID] = stamp
		}
	})
	return s
}

func inForce(s *Engine, seq int64) (ok bool) {
	s.View(func() { ok = s.scheduler.decisionInForce(seq) })
	return ok
}

// A node whose routes last changed before the decision was not changed by
// it, so its applied stamp is not consulted even when it is behind.
func TestBarrierIgnoresNodesOutsideTheDecision(t *testing.T) {
	s := newTestBarrier(t, 8)
	s.View(func() { s.scheduler.routeChanged[2] = 3 })
	s.RecordApplied(1, 8)
	s.RecordApplied(2, 2)
	if !inForce(s, 8) {
		t.Fatal("node 2's routes last changed before the decision and must not hold it")
	}
	if inForce(s, 3) {
		t.Fatal("node 2 has not applied stamp 3 yet")
	}
	s.RecordApplied(2, 3)
	if !inForce(s, 3) {
		t.Fatal("both nodes applied their stamps at or after 3")
	}
}

func TestBarrierWaitsForEveryReportingNode(t *testing.T) {
	s := newTestBarrier(t, 6)
	s.RecordApplied(1, 5)
	s.RecordApplied(2, 5)
	if inForce(s, 6) {
		t.Fatal("no node has applied the current map yet")
	}
	s.RecordApplied(1, 6)
	if inForce(s, 6) {
		t.Fatal("one node at the current stamp is not everywhere")
	}
	s.RecordApplied(2, 6)
	if !inForce(s, 6) {
		t.Fatal("both nodes applied the current map")
	}
}

// A decision that changed no route is in force at once. That is the
// same-node rollover, with no special case.
func TestBarrierPassesADecisionThatChangedNoRoute(t *testing.T) {
	s := newTestBarrier(t, 5)
	s.RecordApplied(1, 5)
	s.RecordApplied(2, 5)
	if !inForce(s, 6) {
		t.Fatal("no route changed at or after 6, so nothing holds the decision")
	}
}

// A node that has never reported holds no accepted map, so it cannot be
// routing to the placement the barrier is trying to retire. Counting it would
// stall every rollover behind any node without network state.
func TestBarrierIgnoresSilentNodes(t *testing.T) {
	s := newTestBarrier(t, 7)
	if !inForce(s, 7) {
		t.Fatal("a cluster with no reported maps must not hold the barrier")
	}
	s.RecordApplied(1, 7)
	if !inForce(s, 7) {
		t.Fatal("the only reporting node is caught up")
	}
}

// A node that goes away mid-drain takes a whole snapshot when it connects
// again, so it must not hold the placement in the meantime.
func TestBarrierReleasesOnDisconnect(t *testing.T) {
	s := newTestBarrier(t, 9)
	s.RecordApplied(1, 9)
	s.RecordApplied(2, 3)
	if inForce(s, 9) {
		t.Fatal("node 2 is behind")
	}
	s.ForgetNode(2)
	if !inForce(s, 9) {
		t.Fatal("a disconnected node must not hold the barrier")
	}
}

func TestBarrierDoesNotRegress(t *testing.T) {
	s := newTestBarrier(t, 9)
	s.RecordApplied(1, 9)
	s.RecordApplied(1, 2)
	if !inForce(s, 9) {
		t.Fatal("an older report rolled the applied stamp backwards")
	}
}
