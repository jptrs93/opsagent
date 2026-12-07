package state_test

import (
	"context"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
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

// A node states its backlog as one write. The write is one block, and the
// scheduler reads the statuses once, as the last of each instance: a
// standby that ran and then stopped is not promoted.
func TestAStatusWriteIsOneBlockAndTheSchedulerReadsItsEnd(t *testing.T) {
	store, nodeID, older, standby := rolloverForTest(t)
	ctx := context.Background()
	beforeSeq := lastBlockSeq(t, store)
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	running, stopped := apigen.RunningStatus_RUNNING_STATUS_RUNNING, apigen.RunningStatus_RUNNING_STATUS_STOPPED
	if err := statetest.StateStatuses(store, nodeID,
		reportOf(standby, 1, running), reportOf(older, 2, running), reportOf(standby, 2, stopped), reportOf(older, 3, running),
	); err != nil {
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
	assertStatusWrite(t, block, nodeID, 4)
	if got := erru.Must(store.Queries().ListInstanceStatusHistorySince(ctx, standby, time.Time{})); len(got) != 2 || got[1].Runner.Value.Status != stopped {
		t.Fatalf("the history of the standby = %+v, want both statuses with the stopped one last", got)
	}
	if got := latestStatus(store, standby); got.Runner.Value.Status != stopped || got.Runner.Value.NumberOfRestarts != 2 {
		t.Fatalf("the latest status of the standby = %+v", got)
	}
	if got := erru.Must(store.Queries().StatusVersion(ctx, instanceStatusType, older)); got != 3 {
		t.Fatalf("the older instance is at status version %d, want 3", got)
	}

	if err := statetest.StateStatuses(store, nodeID, reportOf(standby, 3, running)); err != nil {
		t.Fatal(err)
	}
	promoted := <-sub
	if promoted.BlockSeq != beforeSeq+2 || len(mutationsOf(promoted, instanceType)) != 2 || len(mutationsOf(promoted, instanceStatusType)) != 1 {
		t.Fatalf("a standby that runs at the end of its batch is promoted in the block of the batch: %+v", promoted)
	}
}

// A write that states a version the primary holds is refused as stale and
// writes nothing: a node states the versions above the one the primary
// holds.
func TestAStatusWriteOfAVersionThePrimaryHoldsIsStale(t *testing.T) {
	store, nodeID, older, standby := rolloverForTest(t)
	running := apigen.RunningStatus_RUNNING_STATUS_RUNNING
	first := []apigen.StatusVersion{reportOf(standby, 1, apigen.RunningStatus_RUNNING_STATUS_STARTING), reportOf(older, 2, running)}
	if err := statetest.StateStatuses(store, nodeID, first...); err != nil {
		t.Fatal(err)
	}
	beforeSeq := lastBlockSeq(t, store)
	before := fingerprint(t, store)
	for name, write := range map[string][]apigen.StatusVersion{
		"the versions the primary holds":      first,
		"a held version and the one after it": {reportOf(older, 2, running), reportOf(older, 3, running)},
		"a version skipped":                   {reportOf(standby, 2, running), reportOf(older, 4, running)},
	} {
		err := statetest.StateStatuses(store, nodeID, write...)
		var refused *state.OperationError
		if !errors.As(err, &refused) || !errors.Is(err, state.ErrVersion) {
			t.Fatalf("%s: the write was answered with %v, want a stale refusal", name, err)
		}
		if rejection, ok := refused.Rejection(); !ok || rejection.Rejection.Value.Stale == nil {
			t.Fatalf("%s: the refusal is of the class %+v, want stale", name, rejection)
		}
		if lastBlockSeq(t, store) != beforeSeq || string(before) != string(fingerprint(t, store)) {
			t.Fatalf("%s: a refused write wrote something", name)
		}
	}
	if err := statetest.StateStatuses(store, nodeID, reportOf(standby, 2, running), reportOf(older, 3, running)); err != nil {
		t.Fatal(err)
	}
}

// A write whose versions of one instance do not follow each other, or that
// states no version, is refused by what it states alone.
func TestAStatusWriteStatesTheVersionsOfAnInstanceInOrder(t *testing.T) {
	store, nodeID, older, standby := rolloverForTest(t)
	running := apigen.RunningStatus_RUNNING_STATUS_RUNNING
	beforeSeq := lastBlockSeq(t, store)
	for name, c := range map[string]struct {
		write []apigen.StatusVersion
		group bool
	}{
		"a version skipped inside": {[]apigen.StatusVersion{reportOf(older, 2, running), reportOf(older, 4, running)}, true},
		"a version stated twice":   {[]apigen.StatusVersion{reportOf(older, 2, running), reportOf(older, 2, running)}, true},
		"no version":               {[]apigen.StatusVersion{reportOf(standby, 1, running), reportOf(older, 0, running)}, false},
		"no status":                {nil, false},
	} {
		err := statetest.StateStatuses(store, nodeID, c.write...)
		var refused *state.OperationError
		if !errors.As(err, &refused) {
			t.Fatalf("%s: the write was answered with %v, want a refusal", name, err)
		}
		rejection, _ := refused.Rejection()
		if got := rejection.Rejection.Value; c.group && (got.Group == nil || got.Group.Rule != apigen.GroupRule_GROUP_RULE_STATUS_VERSIONS_NOT_IN_ORDER) || !c.group && got.Malformed == nil {
			t.Fatalf("%s: the refusal is %+v", name, got)
		}
		if lastBlockSeq(t, store) != beforeSeq {
			t.Fatalf("%s: a refused write wrote something", name)
		}
	}
}

// A node states the status of an instance it runs. A write that names an
// instance of another node, an instance that is finalised or no instance is
// refused whole for access, and names the mutations. An author that is not
// a node writes no status.
func TestANodeStatesTheStatusOfAnInstanceItRuns(t *testing.T) {
	store, nodeID, older, standby := rolloverForTest(t)
	running := apigen.RunningStatus_RUNNING_STATUS_RUNNING
	other := nodestest.EnsureNode(store, "m2", "m2", testUnderlay, "")
	beforeSeq := lastBlockSeq(t, store)
	access := func(err error) *apigen.AccessRejection {
		t.Helper()
		var refused *state.OperationError
		if !errors.As(err, &refused) || !errors.Is(err, state.ErrDenied) {
			t.Fatalf("the write was answered with %v, want an access refusal", err)
		}
		rejection, _ := refused.Rejection()
		if rejection.Rejection.Value.Access == nil || lastBlockSeq(t, store) != beforeSeq {
			t.Fatalf("the refusal is %+v, and the log ends at %d", rejection.Rejection.Value, lastBlockSeq(t, store))
		}
		return rejection.Rejection.Value.Access
	}
	if got := access(statetest.StateStatuses(store, other.ID, reportOf(older, 2, running))); len(got.Items) != 1 || got.Items[0].Mutation != 0 {
		t.Fatalf("another node stating the status: %+v", got)
	}
	got := access(statetest.StateStatuses(store, nodeID, reportOf(older, 2, running), reportOf(999, 1, running), reportOf(standby, 1, running)))
	if len(got.Items) != 1 || got.Items[0].Mutation != 1 {
		t.Fatalf("a write that names no instance among its own: %+v", got)
	}
	_, err := store.Submit(context.Background(), state.Operation{
		Author: apigen.UserAuthor(1), Group: apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES,
		Mutations: []apigen.Mutation{apigen.InstanceStatusMutationOf(2, reportOf(older, 2, running).Status)},
	}).Wait(context.Background())
	if got := access(err); len(got.Items) != 0 {
		t.Fatalf("a user stating a status: %+v", got)
	}
	statetest.SetInstanceState(store, standby, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	beforeSeq = lastBlockSeq(t, store)
	if got := access(statetest.StateStatuses(store, nodeID, reportOf(standby, 1, running))); len(got.Items) != 1 {
		t.Fatalf("a status of a finalised instance: %+v", got)
	}
	if err := statetest.StateStatuses(store, nodeID, reportOf(older, 2, running)); err != nil {
		t.Fatal(err)
	}
}
