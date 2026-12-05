package state_test

import (
	"context"
	"errors"
	"net/netip"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func createHoldingVolume(t *testing.T, store *state.Engine, name string, nodeID, volumeID uint64) *apigen.DeploymentRecord {
	t.Helper()
	ctx := apigen.Context{Ctx: context.Background()}
	var record *apigen.DeploymentRecord
	if err := state.Write(store, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		id, err := q.NextDeploymentID(ctx)
		if err != nil {
			return err
		}
		record = b.Apply(ctx, pq.DeploymentMutation(pq.Create, &apigen.Deployment{
			ID: id, Name: name, SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, nodeID),
			Spec: *statetest.NonEmptySpec(), VolumeID: apigen.Some(volumeID),
		}))[0].DeploymentRecord()
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return record
}

func holdsVolumeErr(err error) bool {
	var e apigen.ApiErr
	return errors.As(err, &e) && e.InternalErr == deployrules.VolumeHeldErr.InternalErr && e.Code == deployrules.VolumeHeldErr.Code
}

func TestTheVolumeOfADeploymentHasOneHolder(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	ctx := apigen.Context{Ctx: context.Background()}
	first := createHoldingVolume(t, store, "first", node.ID, 900)
	live, err := state.ReadLiveState(ctx, store.Queries())
	if err != nil {
		t.Fatal(err)
	}
	if err := state.ValidateVolumeHolder(live, 99, 900); !holdsVolumeErr(err) {
		t.Fatalf("a second holder of the volume of deployment %d: %v, want %v", first.Deployment.ID, err, deployrules.VolumeHeldErr)
	}
	if err := state.ValidateVolumeHolder(live, first.Deployment.ID, 900); err != nil {
		t.Fatalf("a deployment was refused its own volume: %v", err)
	}
	delete(live.Deployments, first.Deployment.ID)
	if err := state.ValidateVolumeHolder(live, 99, 900); err != nil {
		t.Fatalf("a volume whose holder is left out of the live state was refused: %v", err)
	}
}
