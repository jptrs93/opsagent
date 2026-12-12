package state_test

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func latestStatus(s *state.Engine, instanceID uint64) *apigen.InstanceStatus {
	st, err := s.Queries().GetLatestInstanceStatus(context.Background(), instanceID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	return erru.Must(st, err)
}

func TestInvalidateNodeRuntimeStatePreservesConfigAndHistory(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	store := statetest.Open(dbPath)
	store.HoldScheduler(true)
	defer func() { _ = store.Close() }()

	primaryNode := nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	secondaryNode := nodestest.EnsureNode(store, "secondary", "secondary", testUnderlay, "")
	create := func(nodeID uint64, name string, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
		return statetest.MustCreateDeploymentForNode(store, apigen.Context{}, nodes.DefaultSpaceID, name, nodeID, spec)
	}
	containerSpec := statetest.SpecWithVersion("v1")
	primary := create(primaryNode.ID, "app", containerSpec)
	secondary := create(secondaryNode.ID, "secondary-app", containerSpec)

	seedStatus := func(cfg *apigen.DeploymentRecord, artifact string) *apigen.Instance {
		inst := statetest.CreateInstance(store, cfg.Deployment.ID, cfg.Version(), cfg.Deployment.PlacementNodeID(), 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
		statetest.WriteStatus(store, inst.ID, func(status *apigen.InstanceStatus) bool {
			status.BumpUpdatedAt()
			status.Preparer = apigen.Some(apigen.PreparerStatus{Artifact: artifact, Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY)})
			status.Runner = apigen.Some(apigen.RunnerStatus{RunningArtifact: artifact, Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})
			return true
		})
		return inst
	}
	primaryInst := seedStatus(primary, "example/app:v1")
	seedStatus(secondary, "example/app:v1")

	primaryConfigHistoryCount := len(erru.Must(store.Queries().ListDeploymentVersions(context.Background(), primary.Deployment.ID)))
	primaryConfigVersion := primary.Version()

	count, err := nodes.InvalidateNodeRuntimeState(store, primaryNode.ID)
	if err != nil {
		t.Fatal(err)
	}
	if count != 1 {
		t.Fatalf("invalidated count = %d, want 1", count)
	}
	got := latestStatus(store, primaryInst.ID)
	if got != nil && (got.Preparer.Present || got.Runner.Present) {
		t.Fatalf("primary runtime status was not cleared: %+v", got)
	}
	if len(erru.Must(store.Queries().ListDeploymentVersions(context.Background(), primary.Deployment.ID))) != primaryConfigHistoryCount {
		t.Fatal("runtime invalidation changed config history")
	}
	secondaryInst := statetest.NonFinalInstances(store, secondary.Deployment.ID)[0]
	if latestStatus(store, secondaryInst.ID).Runner.Value.Status != apigen.RunningStatus_RUNNING_STATUS_RUNNING {
		t.Fatal("secondary runtime status was cleared")
	}
	for _, cfg := range erru.Must(store.Queries().ListActiveDeployments(context.Background())) {
		if cfg.Deployment.ID == primary.Deployment.ID && cfg.Version() != primaryConfigVersion {
			t.Fatalf("primary version = %d, want %d", cfg.Version(), primaryConfigVersion)
		}
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}
	store = statetest.Open(dbPath)
	store.HoldScheduler(true)
	got = latestStatus(store, primaryInst.ID)
	if got != nil && (got.Preparer.Present || got.Runner.Present) {
		t.Fatalf("persisted primary runtime status was not cleared correctly: %+v", got)
	}
}

func TestInvalidationPublishesTombstonesAndRetainsAllHistory(t *testing.T) {
	s := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	ctx := context.Background()
	node := nodestest.EnsureNode(s, "primary", "primary", testUnderlay, "")
	dep := statetest.MustCreateDeploymentForNode(s, apigen.Context{}, nodes.DefaultSpaceID, "app", node.ID, statetest.SpecWithVersion("v1"))
	inst := statetest.CreateInstance(s, dep.Deployment.ID, dep.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	nodes.Connected(s, node.ID, "", time.Now())
	statetest.WriteStatus(s, inst.ID, func(st *apigen.InstanceStatus) bool {
		st.BumpUpdatedAt()
		st.Runner = apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})
		return true
	})
	beforeSeq := lastBlockSeq(t, s)
	beforeNode := erru.Must(s.Queries().LatestNodeObservedStatus(ctx, node.ID))
	beforeInst := erru.Must(s.Queries().GetLatestInstanceStatus(ctx, inst.ID))
	sub, unsub := state.SubscribeBlocks(s)
	defer unsub()
	if count, err := nodes.InvalidateNodeRuntimeState(s, node.ID); err != nil || count != 1 {
		t.Fatalf("invalidation = %d, %v", count, err)
	}
	var block *apigen.Block
	select {
	case published := <-sub:
		if hasCore(published) || !hasObserved(published) || published.BlockSeq != beforeSeq+1 {
			t.Fatalf("tombstone publication: %+v", published)
		}
		statetest.AssertBlockMatchesLog(t, s, published)
		block = published
	case <-time.After(time.Second):
		t.Fatal("no tombstone published")
	}
	nodeObservedStatuses, instanceStatuses := mutationsOf(block, nodeObservedStatusType), mutationsOf(block, instanceStatusType)
	if len(nodeObservedStatuses) != 1 || len(instanceStatuses) != 1 {
		t.Fatalf("tombstones = %+v", block)
	}
	n, i := nodeObservedStatuses[0].Entity().Value.NodeObservedStatus, instanceStatuses[0].Entity().Value.InstanceStatus
	if n.IsConnected || n.LastConnectedAt.Present || n.RemoteAddress != "" || !n.UpdatedAtTime().After(beforeNode.UpdatedAtTime()) {
		t.Fatalf("node tombstone = %+v", n)
	}
	if i.Preparer.Present || i.Runner.Present || !i.UpdatedAtTime().After(beforeInst.UpdatedAtTime()) {
		t.Fatalf("instance tombstone = %+v", i)
	}
	if lastBlockSeq(t, s) != beforeSeq+1 || !bytes.Equal(liveEntity(t, s, nodeObservedStatusType, node.ID).Value.NodeObservedStatus.Encode(), n.Encode()) || !bytes.Equal(liveEntity(t, s, instanceStatusType, inst.ID).Value.InstanceStatus.Encode(), i.Encode()) {
		t.Fatal("reconnect bootstrap disagrees with live tombstones")
	}
	// A delayed worker status of a version the primary holds is refused, and
	// the tombstone stays in both the live view and a reconnect bootstrap.
	if err := statetest.StateStatuses(s, node.ID, apigen.StatusVersion{Version: 1, Status: *beforeInst}); !errors.Is(err, state.ErrVersion) {
		t.Fatalf("a delayed status was answered with %v, want a stale refusal", err)
	}
	if !bytes.Equal(liveEntity(t, s, instanceStatusType, inst.ID).Value.InstanceStatus.Encode(), i.Encode()) || !bytes.Equal(latestStatus(s, inst.ID).Encode(), i.Encode()) {
		t.Fatal("late observation resurrected cleared status")
	}
	if len(erru.Must(s.Queries().ListInstanceStatusHistorySince(ctx, inst.ID, time.Time{}))) != 2 || len(erru.Must(s.Queries().ListNodeObservedStatusHistorySince(ctx, node.ID, time.Time{}))) != 2 {
		t.Fatal("invalidation deleted history")
	}
	statetest.WriteStatus(s, inst.ID, func(st *apigen.InstanceStatus) bool {
		st.BumpUpdatedAt()
		st.Preparer = apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_RESOLVING})
		return true
	})
	if !latestStatus(s, inst.ID).UpdatedAtTime().After(i.UpdatedAtTime()) {
		t.Fatal("local writer did not advance past tombstone")
	}
}
