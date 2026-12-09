package state

import (
	"context"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
)

// The trees hold the view state, and a descriptor for each list the tables
// hold more of: the versions and the instances of a deployment, and the
// statuses an instance or a node had.
func TestTheTreesHoldTheViewStateAndADescriptorOfEachList(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	ctx := context.Background()
	scenario := seedEquivalenceScenario(t, s)
	id := scenario.pinned.Deployment.ID
	all, view := erru.Must(s.q.ListInstancesOfDeployment(ctx, id)), erru.Must(s.q.ListNonFinalInstancesForDeployment(ctx, id))
	versions := erru.Must(s.q.ListDeploymentVersions(ctx, id))
	if len(view) == 0 || len(view) >= len(all) {
		t.Fatalf("the scenario holds %d instances of which %d are in the view state", len(all), len(view))
	}
	inView := map[uint64]bool{}
	for _, row := range view {
		inView[row.InstanceID] = true
	}
	s.View(func() {
		forest := s.Trees().Forest
		count := func(r statetree.Ref) uint64 {
			raw, ok := forest.Leaf(r)
			if !ok {
				t.Fatalf("no descriptor at %v", r.Path)
			}
			leaf := erru.Must(apigen.DecodeStateLeaf(raw))
			if leaf.Value.List == nil {
				t.Fatalf("the leaf at %v is not a descriptor: %+v", r.Path, leaf.Value)
			}
			return leaf.Value.List.Count
		}
		if got := count(statetree.DeploymentVersionsDescriptor(1, id)); got != uint64(len(versions)) {
			t.Fatalf("the descriptor of the versions counts %d, the tables hold %d", got, len(versions))
		}
		if got := count(statetree.DeploymentInstancesDescriptor(1, id)); got != uint64(len(all)) {
			t.Fatalf("the descriptor of the instances counts %d, the tables hold %d", got, len(all))
		}
		statuses := 0
		for _, inst := range all {
			if forest.Has(statetree.Instance(1, id, inst.ID)) != inView[inst.ID] {
				t.Fatalf("instance %d: in the tree %v, in the view state %v", inst.ID, !inView[inst.ID], inView[inst.ID])
			}
			had := erru.Must(s.q.CountInstanceStatusHistory(ctx, inst.ID))
			if !inView[inst.ID] {
				if had == 0 || forest.Has(statetree.InstanceStatus(1, id, inst.ID)) {
					t.Fatalf("instance %d left the view state: it had %d statuses, and the tree must hold none of them", inst.ID, had)
				}
				continue
			}
			element := statetree.InstanceStatus(1, id, inst.ID)
			if got := count(statetree.StatusVersionsDescriptor(element)); got != had {
				t.Fatalf("the descriptor of the statuses of instance %d counts %d, the tables hold %d", inst.ID, got, had)
			}
			if held := forest.Children(element.Then(3)); len(held) != 1 || held[0] != had {
				t.Fatalf("the tree holds the versions %v of the statuses of instance %d, and the latest is %d", held, inst.ID, had)
			}
			statuses += int(had)
		}
		if statuses <= len(view) {
			t.Fatalf("the scenario holds %d statuses for %d instances, so no history beyond the latest", statuses, len(view))
		}
		for _, gone := range []uint64{scenario.released.Deployment.ID, scenario.empty.Deployment.ID} {
			if forest.Has(statetree.Deployment(1, gone)) || len(erru.Must(s.q.ListDeploymentVersions(ctx, gone))) < 2 {
				t.Fatalf("deleted deployment %d is in the tree, or its versions are not in the tables", gone)
			}
		}
		nodes := 0
		for node := range s.Trees().Nodes {
			had := erru.Must(s.q.CountNodeObservedStatusHistory(ctx, node))
			if had == 0 {
				continue
			}
			nodes++
			if got := count(statetree.StatusVersionsDescriptor(statetree.NodeObservedStatus(node))); got != had {
				t.Fatalf("the descriptor of the statuses of node %d counts %d, the tables hold %d", node, got, had)
			}
			if !forest.Has(statetree.StatusVersion(statetree.NodeObservedStatus(node), uint32(had))) {
				t.Fatalf("the tree does not hold version %d, the latest status of node %d", had, node)
			}
		}
		if nodes == 0 {
			t.Fatal("the scenario holds no node status")
		}
		fresh := newTrees()
		if err := fresh.seed(ctx, s.q); err != nil {
			t.Fatal(err)
		}
		if held, seeded := forest.Dump(), fresh.Forest.Dump(); !reflect.DeepEqual(held, seeded) {
			t.Fatalf("the trees the writes left hold %d leaves and a start builds %d, or a leaf differs", len(held), len(seeded))
		}
	})
}
