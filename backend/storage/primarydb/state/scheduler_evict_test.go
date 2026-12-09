package state_test

import (
	"context"
	"net/netip"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestSchedulerNeverPlacesOnEvictedNode(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	store.HoldScheduler(true)
	t.Cleanup(func() { _ = store.Close() })
	nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	node := nodestest.Enroll(store, "secondary", apigen.NodeReported{Identifier: "secondary-id", UnderlayAddress: apigen.AddrOf(netip.MustParseAddr("10.0.0.2"))})
	cfg := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "app", node.ID, testRunningSpec("v1"))
	startScheduler(t, store)
	sweep(t, store)
	if got := statesByID(store, cfg.Deployment.ID); len(got) != 1 {
		t.Fatalf("placements before eviction = %v, want one", got)
	}

	// A deployment of a user stays placed on an evicted node in a cluster
	// that a release up to v0.0.643 evicted with force. The write leaves
	// the node and its placement as that release did.
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		row, err := q.GetNodeRowByID(context.Background(), node.ID)
		if err != nil {
			return err
		}
		evicted := row.Event.Value
		evicted.Status = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_EVICTED
		ms := []pq.Mutation{pq.NodeMutation(pq.Update, &evicted)}
		for _, inst := range statetest.NonFinalInstances(store, cfg.Deployment.ID) {
			finalised := *inst
			finalised.State = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
			finalised.Ending = apigen.InstanceEnding_INSTANCE_ENDING_NODE_EVICTED
			ms = append(ms, pq.InstanceMutation(pq.Update, &finalised))
		}
		b.Apply(context.Background(), ms...)
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	if got := statetest.NonFinalInstances(store, cfg.Deployment.ID); len(got) != 0 {
		t.Fatalf("eviction commit left placements %v on the evicted node", got)
	}
	store.View(func() {
		raw, _ := store.Trees().Forest.Leaf(statetree.Counts(statetree.Core, apigen.CoreEntityType_CORE_ENTITY_NODE))
		leaf, err := apigen.DecodeStateLeaf(raw)
		if err != nil || !reflect.DeepEqual(*leaf.Value.NodeCounts, apigen.NodeCounts{Total: 2, Reconciling: 1, Evicted: 1}) {
			t.Fatalf("the count of the nodes is not one reconciling and one evicted of two: %+v, %v", leaf.Value.NodeCounts, err)
		}
	})
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
	sweep(t, store)
	if got := statetest.NonFinalInstances(store, cfg.Deployment.ID); len(got) != 0 {
		t.Fatalf("sweep recreated placements %v on the evicted node", got)
	}
	statetest.UpdateDeploymentSpec(store, apigen.Context{}, cfg.Deployment.ID, testRunningSpec("v2"))
	if got := statetest.NonFinalInstances(store, cfg.Deployment.ID); len(got) != 0 {
		t.Fatalf("spec update placed %v on the evicted node", got)
	}
}
