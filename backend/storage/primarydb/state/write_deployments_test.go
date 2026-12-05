package state_test

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/netip"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func remoteSpec(image string) apigen.DeploymentSpec {
	return apigen.DeploymentSpec{
		Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
			Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: image}}},
			UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
		}}},
		Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL},
	}
}

func specOf(image string) *apigen.DeploymentSpec {
	spec := remoteSpec(image)
	return &spec
}

func stopped(name string, nodeID uint64) *apigen.Deployment {
	return &apigen.Deployment{Name: name, SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, nodeID), Spec: remoteSpec("nginx")}
}

func deploymentOf(t *testing.T, store *state.Engine, id uint64) *apigen.DeploymentRecord {
	t.Helper()
	record, err := store.Queries().GetLatestDeployment(context.Background(), id)
	if err != nil {
		t.Fatal(err)
	}
	return record
}

func createDeployment(d *apigen.Deployment) apigen.Mutation {
	return mutation(pq.Create, deploymentT, 0, 1, apigen.CoreEntityValueOneof{Deployment: d})
}

// updateDeployment states the deployment as change leaves it, at the
// version after the one the tables hold.
func updateDeployment(t *testing.T, w *writes, id uint64, change func(*apigen.DeploymentRecord)) apigen.Mutation {
	t.Helper()
	stored := deploymentOf(t, w.Engine, id)
	next, err := apigen.DecodeDeploymentRecord(stored.Encode())
	if err != nil {
		t.Fatal(err)
	}
	change(next)
	return mutation(pq.Update, deploymentT, id, stored.Version()+1, apigen.CoreEntityValueOneof{Deployment: &next.Deployment})
}

func deleteDeployment(w *writes, id uint64) apigen.Mutation {
	return mutation(pq.Delete, deploymentT, id, w.Version(deploymentT, id), apigen.CoreEntityValueOneof{})
}

func created(applied []apigen.Applied, i int) uint64 { return applied[i].Mutation.EntityID() }

func refusedWith(t *testing.T, w *writes, text string, ms ...apigen.Mutation) {
	t.Helper()
	before := lastBlock(t, w.Engine)
	_, err := w.run(w.Engine.Self(), ms)
	var refusal *state.OperationError
	var api apigen.ApiErr
	said := fmt.Sprint(err)
	if errors.As(err, &api) {
		said += " " + api.DisplayErr
	}
	if !errors.As(err, &refusal) || !strings.Contains(said, text) {
		t.Fatalf("write error = %v, want a refusal that says %q", err, text)
	}
	if after := lastBlock(t, w.Engine); after != before {
		t.Fatalf("a refused write moved the last block from %d to %d", before, after)
	}
}

func TestAWriteCreatesUpdatesAndDeletesADeployment(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")

	withVolume := stopped("web", node.ID)
	withVolume.VolumeID = apigen.Some[uint64](7)
	refused(t, w, deployrules.VolumeIDNotAllowedErr, 0, createDeployment(withVolume))
	inSystemSpace := stopped("web", node.ID)
	inSystemSpace.SpaceID = internaldeploy.SpaceID
	refusedWith(t, w, "spaceId must be between 1", createDeployment(inSystemSpace))
	refusedWith(t, w, "node is not registered", createDeployment(stopped("web", 999)))
	unclean := stopped("web", node.ID)
	unclean.Spec.Container().Runtime.OverrideCommand = []string{" nginx "}
	refused(t, w, deployrules.NotNormalErr, 0, createDeployment(unclean))

	id := created(mustRun(t, w, createDeployment(stopped("web", node.ID))), 0)
	web := deploymentOf(t, store, id)
	if web.Version() != 1 || web.Deployment.VolumeID.Present || web.Deployment.ResolvedVolumeID() != id {
		t.Fatalf("the created deployment = version %d on volume %+v, want version 1 on the volume of its own id", web.Version(), web.Deployment.VolumeID)
	}
	refused(t, w, deployrules.DuplicateErr, 0, createDeployment(stopped("web", node.ID)))

	second := created(mustRun(t, w, space(pq.Create, 0, 1, "second")), 0)
	refused(t, w, deployrules.SpaceFixedErr, 0, updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) { r.Deployment.SpaceID = second }))
	refused(t, w, deployrules.VolumeIDFixedErr, 0, updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) { r.Deployment.VolumeID = apigen.Some[uint64](9) }))
	refusedWith(t, w, "the name cannot be changed", updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) { r.Deployment.Name = "other" }))
	refusedWith(t, w, "the node cannot be changed", updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) {
		r.Deployment.Scheduling = apigen.DedicatedScheduling(false, node.ID+1)
	}))
	refusedWith(t, w, "not running", updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling.RestartGeneration++ }))
	refusedWith(t, w, "no version to start", updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling.Running = true }))
	refused(t, w, state.ErrUnchanged, 0, updateDeployment(t, w, id, func(*apigen.DeploymentRecord) {}))

	start := updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) {
		if err := r.SetWorkloadState("1.29", true); err != nil {
			t.Fatal(err)
		}
	})
	mustRun(t, w, start)
	refused(t, w, state.ErrVersion, 0, start)
	refusedWith(t, w, "moves the generation by one", updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling.RestartGeneration += 2 }))
	mustRun(t, w, updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling.RestartGeneration++ }))
	restarted := deploymentOf(t, store, id)
	if restarted.Version() != 3 || restarted.Deployment.Scheduling.RestartGeneration != 1 || restarted.WorkloadVersion() != "1.29" {
		t.Fatalf("the restarted deployment = version %d, generation %d, workload %q", restarted.Version(), restarted.Deployment.Scheduling.RestartGeneration, restarted.WorkloadVersion())
	}

	// A stopped deployment whose image changes states no version.
	refused(t, w, deployrules.NotNormalErr, 0, updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) {
		r.Deployment.Scheduling.Running = false
		r.Deployment.Spec.Container().Source.Value.RemoteImage.Image = "caddy"
	}))
	refusedWith(t, w, "must be stopped before deletion", deleteDeployment(w, id))
	mustRun(t, w, updateDeployment(t, w, id, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling.Running = false }))
	// The node of the primary runs the deployment, so its delete waits for
	// the instance to report that it stopped.
	refusedWith(t, w, "must be stopped before deletion", deleteDeployment(w, id))
	for _, inst := range statetest.NonFinalInstances(store, id) {
		markRunning(t, store, inst.ID, apigen.RunningStatus_RUNNING_STATUS_STOPPED)
	}
	mustRun(t, w, deleteDeployment(w, id))
	if _, err := store.Queries().GetLatestDeployment(context.Background(), id); !errors.Is(err, sql.ErrNoRows) {
		t.Fatalf("the deployment after its delete: %v, want no row", err)
	}
	refused(t, w, deployrules.NotFoundErr, 0, mutation(pq.Delete, deploymentT, id, 6, apigen.CoreEntityValueOneof{}))
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestADeploymentWriteIsJudgedByTheStateItLeaves(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	applied := mustRun(t, w, createDeployment(stopped("db", node.ID)), createDeployment(stopped("web", node.ID)))
	db, web := created(applied, 0), created(applied, 1)
	if db == web {
		t.Fatalf("two creates of one write took the id %d", db)
	}

	refused(t, w, deployrules.DuplicateErr, 0, createDeployment(stopped("api", node.ID)), createDeployment(stopped("api", node.ID)))
	// The name of a deleted deployment is free in the write that deletes it.
	replaced := created(mustRun(t, w, createDeployment(stopped("web", node.ID)), deleteDeployment(w, web)), 0)

	refer := func(r *apigen.DeploymentRecord) {
		r.Deployment.Spec.Container().Runtime.EnvVars = map[string]apigen.EnvVar{
			"DB": {Value: apigen.EnvVarValueOneof{Address: &apigen.AddressEnv{DeploymentID: db, SpaceID: nodes.DefaultSpaceID}}},
		}
	}
	mustRun(t, w, updateDeployment(t, w, replaced, refer))
	refusedWith(t, w, "Deployment address", deleteDeployment(w, db))
	// The delete of a deployment and the update that drops the last
	// reference to it are one write.
	mustRun(t, w, deleteDeployment(w, db), updateDeployment(t, w, replaced, func(r *apigen.DeploymentRecord) {
		r.Deployment.Spec.Container().Runtime.EnvVars = nil
	}))
	// A reference to a deployment the same write creates is refused: the
	// write states no id for it.
	refusedWith(t, w, "unknown address deployment", updateDeployment(t, w, replaced, refer))
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestNoTwoDeploymentsHoldOneVolume(t *testing.T) {
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	first := created(mustRun(t, w, createDeployment(stopped("first", node.ID))), 0)
	squatter := statetest.MustCreateStoppedDeploymentHoldingVolume(store, apigen.Context{Ctx: context.Background()}, nodes.DefaultSpaceID, "squatter", node.ID, first+2, specOf("nginx"))
	refused(t, w, deployrules.VolumeHeldErr, 0, createDeployment(stopped("collides", node.ID)))
	// The create takes the id once the holder of the volume is deleted in
	// the same write.
	mustRun(t, w, createDeployment(stopped("collides", node.ID)), deleteDeployment(w, squatter.Deployment.ID))
}

func TestTheSelfDeploymentIsNotRestartedOrStopped(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { store.Close() })
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	deployments.EnsureSystem(store, node.ID, "v0.0.1")
	w := &writes{Engine: store}
	var self uint64
	for _, cfg := range deployments.Active(store.Queries(), nil) {
		if internaldeploy.IsSelfConfig(&cfg) {
			self = cfg.Deployment.ID
		}
	}
	if self == 0 {
		t.Fatal("the self deployment was not created")
	}
	refusedWith(t, w, "cannot be restarted", updateDeployment(t, w, self, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling.RestartGeneration++ }))
	refusedWith(t, w, "cannot be stopped", updateDeployment(t, w, self, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling.Running = false }))
	refusedWith(t, w, "internal-only", updateDeployment(t, w, self, func(r *apigen.DeploymentRecord) {
		r.Deployment.Spec.Container().Runtime.User = "1000"
	}))
	mustRun(t, w, updateDeployment(t, w, self, func(r *apigen.DeploymentRecord) {
		if err := r.SetWorkloadState("v0.0.2", true); err != nil {
			t.Fatal(err)
		}
	}))
}
