package state

import (
	"context"
	"path/filepath"
	"slices"
	"testing"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func seedDeployment(t *testing.T, store *Engine, name string) *apigen.DeploymentRecord {
	t.Helper()
	node := testNode(store, "primary")
	return mustCreateDeploymentForNode(store, apigen.Context{}, defaultSpaceID, name, node.ID, testSpecWithVersion("v1"))
}

func writeRunnerStatus(t *testing.T, store *Engine, instanceID uint64, status apigen.RunningStatus) {
	t.Helper()
	writeInstanceStatusForTest(store, instanceID, func(st *apigen.InstanceStatus) {
		st.BumpUpdatedAt()
		st.Runner = runnerStatus(status, 4242)
	})
}

func viewInstances(store *Engine) (instances, statuses []uint64) {
	for _, e := range erru.Must(store.q.ViewSnapshot(context.Background())) {
		switch {
		case e.Entity.Value.Instance != nil:
			instances = append(instances, e.ID)
		case e.Entity.Value.InstanceStatus != nil:
			statuses = append(statuses, e.ID)
		}
	}
	return instances, statuses
}

func assertFinalInstanceIsHistory(t *testing.T, store *Engine, id uint64) {
	t.Helper()
	if instances, statuses := viewInstances(store); len(instances) != 0 || len(statuses) != 0 {
		t.Fatalf("the view state holds the instances %v and the statuses of %v, want none", instances, statuses)
	}
	store.View(func() {
		if _, held := store.Trees().instances[id]; held {
			t.Fatalf("the trees hold the final instance %d", id)
		}
	})
	kept := erru.Must(store.q.GetInstance(context.Background(), id))
	if !kept.Value.State.IsFinal() || kept.Value.Ending != apigen.InstanceEnding_INSTANCE_ENDING_CONFIRMED {
		t.Fatalf("the tables hold the instance as %+v, want it final and confirmed", kept.Value)
	}
	last := erru.Must(store.q.GetLatestInstanceStatus(context.Background(), id))
	if last.Runner.Value.Status != apigen.RunningStatus_RUNNING_STATUS_STOPPED {
		t.Fatalf("the last status of the instance = %v, want the STOPPED it ended on", last.Runner.Value.Status)
	}
}

func TestAFinalInstanceLeavesTheViewStateAndStaysInTheTables(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := openForTest(dbPath)
	store.HoldScheduler(true)
	cfg := seedDeployment(t, store, "app")

	inst := createInstanceForTest(store, cfg.Deployment.ID, cfg.Version(), cfg.Deployment.PlacementNodeID(), 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	writeRunnerStatus(t, store, inst.ID, apigen.RunningStatus_RUNNING_STATUS_STOPPED)
	if instances, statuses := viewInstances(store); !slices.Equal(instances, []uint64{inst.ID}) || !slices.Equal(statuses, []uint64{inst.ID}) {
		t.Fatalf("before it is final the view state holds the instances %v and the statuses of %v", instances, statuses)
	}
	setInstanceState(store, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)

	if live := store.FetchScheduledSnapshot(nil); len(live) != 0 {
		t.Fatalf("the reconciliation snapshot holds %d instances, want none", len(live))
	}
	assertFinalInstanceIsHistory(t, store, inst.ID)
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}

	store = openForTest(dbPath)
	store.HoldScheduler(true)
	t.Cleanup(func() { _ = store.Close() })
	assertFinalInstanceIsHistory(t, store, inst.ID)
}

func TestTheViewStateHoldsTheInstancesThatAreNotFinal(t *testing.T) {
	store := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	store.HoldScheduler(true)
	t.Cleanup(func() { _ = store.Close() })
	cfg := seedDeployment(t, store, "app")
	node := cfg.Deployment.PlacementNodeID()

	older := createInstanceForTest(store, cfg.Deployment.ID, cfg.Version(), node, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	other := createInstanceForTest(store, cfg.Deployment.ID, cfg.Version(), node, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	setInstanceState(store, older.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	if instances, _ := viewInstances(store); !slices.Equal(instances, []uint64{other.ID}) {
		t.Fatalf("the view state holds the instances %v, want %d alone", instances, other.ID)
	}
	newer := createInstanceForTest(store, cfg.Deployment.ID, cfg.Version(), node, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	setInstanceState(store, other.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	if instances, _ := viewInstances(store); !slices.Equal(instances, []uint64{newer.ID}) {
		t.Fatalf("the view state holds the instances %v, want %d alone", instances, newer.ID)
	}
}
