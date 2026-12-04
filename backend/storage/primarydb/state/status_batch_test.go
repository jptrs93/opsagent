package state_test

import (
	"context"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/instances"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func reportOf(instanceID uint64, version uint32, status apigen.RunningStatus) apigen.StatusVersion {
	return apigen.StatusVersion{Version: version, Status: apigen.InstanceStatus{
		InstanceID: instanceID, UpdatedAt: apigen.Some(time.Now()), Runner: apigen.Some(apigen.RunnerStatus{Status: status, NumberOfRestarts: version}),
	}}
}

// rolloverForTest is a deployment in a rollover: an older instance that
// runs, and a standby the scheduler promotes once it reports that it runs.
func rolloverForTest(t *testing.T) (store *state.Engine, nodeID, older, standby uint64) {
	t.Helper()
	store = statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	store.HoldScheduler(true)
	t.Cleanup(func() { store.Close() })
	node := nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	store.HoldBarrier(true)
	startScheduler(t, store)
	cfg := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "app", node.ID, rolloverSpec("v1"))
	older = statetest.NonFinalInstances(store, cfg.Deployment.ID)[0].ID
	markRunning(t, store, older, apigen.RunningStatus_RUNNING_STATUS_RUNNING)
	statetest.UpdateDeploymentSpec(store, apigen.Context{}, cfg.Deployment.ID, rolloverSpec("v2"))
	for _, inst := range statetest.NonFinalInstances(store, cfg.Deployment.ID) {
		if inst.ID != older {
			standby = inst.ID
		}
	}
	return store, node.ID, older, standby
}

// A node reports its backlog as one batch. The batch is one block, and the
// scheduler reads the statuses once, as the last of each instance: a
// standby that ran and then stopped is not promoted.
func TestAStatusBatchIsOneBlockAndTheSchedulerReadsItsEnd(t *testing.T) {
	store, nodeID, older, standby := rolloverForTest(t)
	ctx := context.Background()
	beforeSeq := lastBlockSeq(t, store)
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	running, stopped := apigen.RunningStatus_RUNNING_STATUS_RUNNING, apigen.RunningStatus_RUNNING_STATUS_STOPPED
	if err := instances.WriteReportedStatuses(store, nodeID, []apigen.StatusVersion{
		reportOf(standby, 1, running), reportOf(older, 2, running), reportOf(standby, 2, stopped), reportOf(older, 3, running),
	}); err != nil {
		t.Fatal(err)
	}
	block := <-sub
	statetest.AssertBlockMatchesLog(t, store, block)
	if block.BlockSeq != beforeSeq+1 || lastBlockSeq(t, store) != beforeSeq+1 {
		t.Fatalf("the batch made block %d and the log ends at %d, want one block after %d", block.BlockSeq, lastBlockSeq(t, store), beforeSeq)
	}
	if got := mutationsOf(block, instanceStatusType); len(got) != 4 || len(mutationsOf(block, instanceType)) != 0 {
		t.Fatalf("the block of the batch holds %d statuses and %d instances, want the four statuses and no promotion", len(got), len(mutationsOf(block, instanceType)))
	}
	assertEvents(t, block, nil, []eventOf{{apigen.NodeAuthor(nodeID), []apigen.CoreEntityType{instanceStatusType, instanceStatusType, instanceStatusType, instanceStatusType}}})
	if got := erru.Must(store.Queries().ListInstanceStatusHistorySince(ctx, standby, time.Time{})); len(got) != 2 || got[1].Runner.Value.Status != stopped {
		t.Fatalf("the history of the standby = %+v, want both statuses with the stopped one last", got)
	}
	if got := latestStatus(store, standby); got.Runner.Value.Status != stopped || got.Runner.Value.NumberOfRestarts != 2 {
		t.Fatalf("the latest status of the standby = %+v", got)
	}
	if got := erru.Must(store.Queries().StatusVersion(ctx, instanceStatusType, older)); got != 3 {
		t.Fatalf("the older instance is at status version %d, want 3", got)
	}

	if err := instances.WriteReportedStatuses(store, nodeID, []apigen.StatusVersion{reportOf(standby, 3, running)}); err != nil {
		t.Fatal(err)
	}
	promoted := <-sub
	if promoted.BlockSeq != beforeSeq+2 || len(mutationsOf(promoted, instanceType)) != 2 || len(mutationsOf(promoted, instanceStatusType)) != 1 {
		t.Fatalf("a standby that runs at the end of its batch is promoted in the block of the batch: %+v", promoted)
	}
}

// A batch may repeat versions the primary holds: a node sends again what it
// could not confirm. They are skipped, and the versions after them are
// written.
func TestAStatusBatchSkipsTheVersionsThePrimaryHolds(t *testing.T) {
	store, nodeID, older, standby := rolloverForTest(t)
	ctx := context.Background()
	running := apigen.RunningStatus_RUNNING_STATUS_RUNNING
	first := []apigen.StatusVersion{reportOf(standby, 1, apigen.RunningStatus_RUNNING_STATUS_STARTING), reportOf(older, 2, running)}
	if err := instances.WriteReportedStatuses(store, nodeID, first); err != nil {
		t.Fatal(err)
	}
	held := *latestStatus(store, older)
	beforeSeq := lastBlockSeq(t, store)
	before := fingerprint(t, store)
	if err := instances.WriteReportedStatuses(store, nodeID, first); err != nil {
		t.Fatal(err)
	}
	if lastBlockSeq(t, store) != beforeSeq || string(before) != string(fingerprint(t, store)) {
		t.Fatal("a batch of versions the primary holds made a block")
	}
	again := reportOf(older, 2, apigen.RunningStatus_RUNNING_STATUS_CRASHED)
	if err := instances.WriteReportedStatuses(store, nodeID, []apigen.StatusVersion{again, reportOf(older, 3, running)}); err != nil {
		t.Fatal(err)
	}
	history := erru.Must(store.Queries().ListInstanceStatusHistorySince(ctx, older, time.Time{}))
	if len(history) != 3 || history[1].Runner.Value.Status != held.Runner.Value.Status || history[2].Runner.Value.NumberOfRestarts != 3 {
		t.Fatalf("the history of the instance = %+v, want version 2 as it was first reported and version 3 after it", history)
	}
	if lastBlockSeq(t, store) != beforeSeq+1 {
		t.Fatalf("the log ends at block %d, want one block for the new version", lastBlockSeq(t, store))
	}
}

// A batch that does not state the version after the one the primary holds
// is refused whole: no status of it is written, of any instance.
func TestAStatusBatchWithAGapIsRefusedWhole(t *testing.T) {
	store, nodeID, older, standby := rolloverForTest(t)
	running := apigen.RunningStatus_RUNNING_STATUS_RUNNING
	beforeSeq := lastBlockSeq(t, store)
	before := fingerprint(t, store)
	for name, batch := range map[string][]apigen.StatusVersion{
		"a version skipped at the start": {reportOf(standby, 1, running), reportOf(older, 3, running)},
		"a version skipped inside":       {reportOf(older, 2, running), reportOf(older, 4, running)},
		"no version":                     {reportOf(standby, 1, running), reportOf(older, 0, running), reportOf(standby, 3, running)},
	} {
		err := instances.WriteReportedStatuses(store, nodeID, batch)
		var gap *instances.StatusGapError
		if !errors.As(err, &gap) {
			t.Fatalf("%s: the batch was answered with %v, want a refusal that names the gap", name, err)
		}
		if lastBlockSeq(t, store) != beforeSeq || string(before) != string(fingerprint(t, store)) {
			t.Fatalf("%s: a refused batch wrote something", name)
		}
	}
	if err := instances.WriteReportedStatuses(store, nodeID, []apigen.StatusVersion{reportOf(standby, 1, running), reportOf(older, 2, running)}); err != nil {
		t.Fatal(err)
	}
}
