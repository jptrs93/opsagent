package state_test

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"reflect"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func assertInstanceMutationsMatchRows(t *testing.T, store *state.Engine, block *apigen.Block) {
	t.Helper()
	for _, m := range mutationsOf(block, instanceType) {
		persisted, err := store.Queries().GetInstance(context.Background(), m.EntityID())
		if errors.Is(err, sql.ErrNoRows) && m.Entity().Value.Instance.State.IsFinal() {
			continue
		}
		if err != nil {
			t.Fatal(err)
		}
		if persisted.Meta.BlockSeq() != block.BlockSeq || !bytes.Equal(persisted.Value.Encode(), m.Entity().Value.Instance.Encode()) {
			t.Fatal("published instance differs from written row")
		}
	}
}

func TestDesiredAndStatusChangesIncludeImmediateSchedule(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	store.HoldScheduler(true)
	defer store.Close()
	node := nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	startScheduler(t, store)
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	before := lastBlockSeq(t, store)
	user, primary := apigen.Context{}.Author(), store.Self()
	cfg := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "app", node.ID, testRunningSpec("v1"))
	created := <-sub
	statetest.AssertBlockMatchesLog(t, store, created)
	if created.BlockSeq != before+1 || len(mutationsOf(created, deploymentType)) != 1 || len(mutationsOf(created, instanceType)) != 1 {
		t.Fatalf("create did not include scheduling: %+v", created)
	}
	assertEvents(t, created, []eventOf{{user, []apigen.CoreEntityType{deploymentType}}, {primary, []apigen.CoreEntityType{instanceType}}}, nil)
	inst := *mutationsOf(created, instanceType)[0].Entity().Value.Instance
	markRunning(t, store, inst.ID, apigen.RunningStatus_RUNNING_STATUS_RUNNING)
	running := <-sub
	statetest.AssertBlockMatchesLog(t, store, running)
	if hasCore(running) || !running.Has(instanceStatusType) || running.BlockSeq != created.BlockSeq+1 {
		t.Fatalf("status with no target changes published core: %+v", running)
	}
	assertEvents(t, running, nil, []eventOf{{primary, []apigen.CoreEntityType{instanceStatusType}}})
	if lastBlockSeq(t, store) != running.BlockSeq {
		t.Fatal("observed block and database disagree on the last block")
	}
	updated := statetest.UpdateDeploymentSpec(store, apigen.Context{}, cfg.Deployment.ID, testRunningSpec("v2"))
	stopping := <-sub
	statetest.AssertBlockMatchesLog(t, store, stopping)
	stopped := mutationsOf(stopping, instanceType)
	if stopping.BlockSeq != running.BlockSeq+1 || len(mutationsOf(stopping, deploymentType)) != 1 || len(stopped) != 1 || stopped[0].Entity().Value.Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE {
		t.Fatalf("RECREATE did not atomically stop previous placement: %+v", stopping)
	}
	assertEvents(t, stopping, []eventOf{{user, []apigen.CoreEntityType{deploymentType}}, {primary, []apigen.CoreEntityType{instanceType}}}, nil)
	markRunning(t, store, inst.ID, apigen.RunningStatus_RUNNING_STATUS_STOPPED)
	finalized := <-sub
	statetest.AssertBlockMatchesLog(t, store, finalized)
	if finalized.BlockSeq != stopping.BlockSeq+1 || len(mutationsOf(finalized, instanceType)) != 2 || len(mutationsOf(finalized, instanceStatusType)) != 1 {
		t.Fatalf("finalization and replacement not one block: %+v", finalized)
	}
	assertEvents(t, finalized, []eventOf{{primary, []apigen.CoreEntityType{instanceType, instanceType}}}, []eventOf{{primary, []apigen.CoreEntityType{instanceStatusType}}})
	assertInstanceMutationsMatchRows(t, store, finalized)
	active := statetest.NonFinalInstances(store, cfg.Deployment.ID)
	if len(active) != 1 || active[0].ID == inst.ID || active[0].Deployment.Version != updated.Version() {
		t.Fatalf("cache not final: %+v", active)
	}
	// The terminal observation and final target are visible to a later
	// subscriber, and both HLC history and authored history retain the retired
	// placement.
	if lastBlockSeq(t, store) != finalized.BlockSeq || len(erru.Must(store.Queries().ListInstanceStatusHistorySince(context.Background(), inst.ID, time.Time{}))) != 2 {
		t.Fatal("database or retained history disagrees with the block")
	}
	if liveEntity(t, store, instanceType, active[0].ID).Value.Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING {
		t.Fatal("bootstrap does not carry the replacement")
	}
}

func TestAReportOfAHeldVersionIsSkippedAndCannotDriveScheduler(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	store.HoldScheduler(true)
	defer store.Close()
	node := nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	store.HoldBarrier(true)
	startScheduler(t, store)
	cfg := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "app", node.ID, rolloverSpec("v1"))
	older := statetest.NonFinalInstances(store, cfg.Deployment.ID)[0]
	markRunning(t, store, older.ID, apigen.RunningStatus_RUNNING_STATUS_RUNNING)
	current := *latestStatus(store, older.ID)
	statetest.UpdateDeploymentSpec(store, apigen.Context{}, cfg.Deployment.ID, rolloverSpec("v2"))
	var standby uint64
	for _, inst := range statetest.NonFinalInstances(store, cfg.Deployment.ID) {
		if inst.ID != older.ID {
			standby = inst.ID
		}
	}
	before := fingerprint(t, store)
	beforeSeq := lastBlockSeq(t, store)
	sub, unsub := state.SubscribeBlocks(store)
	defer unsub()
	stale := current
	stale.Runner.Value.Status = apigen.RunningStatus_RUNNING_STATUS_STOPPED
	if err := statetest.StateStatuses(store, node.ID, apigen.StatusVersion{Version: 1, Status: stale}); !errors.Is(err, state.ErrVersion) {
		t.Fatalf("a status of a version the primary holds was answered with %v, want a stale refusal", err)
	}
	if !bytes.Equal(before, fingerprint(t, store)) {
		t.Fatal("delayed STOPPED report changed the bootstrap or the last block")
	}
	if len(erru.Must(store.Queries().ListInstanceStatusHistorySince(context.Background(), older.ID, time.Time{}))) != 1 {
		t.Fatal("delayed report entered history")
	}
	select {
	case <-sub:
		t.Fatal("stale report published")
	default:
	}
	markRunning(t, store, standby, apigen.RunningStatus_RUNNING_STATUS_RUNNING)
	promoted := <-sub
	statetest.AssertBlockMatchesLog(t, store, promoted)
	if len(mutationsOf(promoted, instanceType)) != 2 || !promoted.Has(instanceStatusType) || promoted.BlockSeq != beforeSeq+1 {
		t.Fatalf("promotion is not atomic: %+v", promoted)
	}
	primary := store.Self()
	assertEvents(t, promoted, []eventOf{{primary, []apigen.CoreEntityType{instanceType, instanceType}}}, []eventOf{{primary, []apigen.CoreEntityType{instanceStatusType}}})
	assertInstanceMutationsMatchRows(t, store, promoted)
}

func TestDrainDeadlineSurvivesRepeatedSweeps(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	store.HoldScheduler(true)
	defer store.Close()
	node := nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	store.HoldBarrier(true)
	now := time.Now().Truncate(time.Millisecond)
	store.SetClock(func() time.Time { return now })
	startScheduler(t, store)
	cfg := statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, "app", node.ID, rolloverSpec("v1"))
	older := statetest.NonFinalInstances(store, cfg.Deployment.ID)[0]
	statetest.UpdateDeploymentSpec(store, apigen.Context{}, cfg.Deployment.ID, rolloverSpec("v2"))
	var newer uint64
	for _, inst := range statetest.NonFinalInstances(store, cfg.Deployment.ID) {
		if inst.ID != older.ID {
			newer = inst.ID
		}
	}
	markRunning(t, store, newer, apigen.RunningStatus_RUNNING_STATUS_RUNNING)
	drain := erru.Must(store.Queries().GetInstance(context.Background(), older.ID))
	if drain.Value.State != apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING {
		t.Fatalf("older placement = %v, want draining", drain.Value.State)
	}
	// The deadline is measured from the persisted time of the block that
	// promoted the replacement, which is the clock reading of its operation.
	drainedAt := time.UnixMilli(drain.Meta.Acceptance.Time)
	before := lastBlockSeq(t, store)
	now = drainedAt.Add(state.DrainTimeout - time.Millisecond)
	sweep(t, store)
	sweep(t, store)
	if lastBlockSeq(t, store) != before || !reflect.DeepEqual(drain, erru.Must(store.Queries().GetInstance(context.Background(), older.ID))) {
		t.Fatal("reconcile reset persisted wait or made a block")
	}
	now = drainedAt.Add(state.DrainTimeout + time.Millisecond)
	sweep(t, store)
	if erru.Must(store.Queries().GetInstance(context.Background(), older.ID)).Value.State != apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE {
		t.Fatal("persisted deadline did not retire drain")
	}
}
