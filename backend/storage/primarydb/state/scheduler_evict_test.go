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
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestSchedulerNeverPlacesOnEvictedNode(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	store.HoldScheduler(true)
	t.Cleanup(func() { _ = store.Close() })
	nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	req, version, err := nodes.UpsertEnrollmentRequest(store, "127.0.0.1", "v0.0.1", apigen.NodeReported{Identifier: "secondary-id", UnderlayAddress: apigen.AddrOf(netip.MustParseAddr("10.0.0.2")), WgPublicKey: "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := nodes.AcceptEnrollmentRequest(store, store.Self(), req.ID, "secondary", req.RequestingMachineID, version); err != nil {
		t.Fatal(err)
	}
	var node *state.Node
	for _, member := range nodes.ListNodes(store.Queries()) {
		if member.Identifier == "secondary-id" {
			node = member
		}
	}
	cfg := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "app", node.ID, testRunningSpec("v1"))
	startScheduler(t, store)
	sweep(t, store)
	if got := statesByID(store, cfg.Deployment.ID); len(got) != 1 {
		t.Fatalf("placements before eviction = %v, want one", got)
	}

	if _, err := nodes.EvictNode(apigen.Context{Ctx: context.Background()}, store, node.Identifier, node.Meta.BlockSeq(), true); err != nil {
		t.Fatalf("EvictNode: %v", err)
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
