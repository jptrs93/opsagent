package state_test

import (
	"context"
	"net/netip"
	"testing"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const gib = uint64(1) << 30

func memoryOf(bytes uint64) apigen.ContainerResources {
	return apigen.ContainerResources{MemoryBytes: apigen.Some(bytes)}
}

func reserving(name string, nodeID uint64, running bool, r apigen.ContainerResources) *apigen.Deployment {
	d := stopped(name, nodeID)
	d.Scheduling = apigen.DedicatedScheduling(running, nodeID)
	d.Spec.Container().Version = "v1"
	d.Spec.Container().Runtime.Resources = apigen.Some(r)
	return d
}

func withRollover(d *apigen.Deployment) *apigen.Deployment {
	d.Spec.Container().UpgradeStrategy = apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_ROLLOVER
	return d
}

func setResources(r apigen.ContainerResources) func(*apigen.DeploymentRecord) {
	return func(record *apigen.DeploymentRecord) {
		record.Deployment.Spec.Container().Runtime.Resources = apigen.Some(r)
	}
}

// resourceStore is a cluster whose one node has 4 CPUs and 8 GiB of memory,
// of which 500 MiB is the reserve.
func resourceStore(t *testing.T) (*writes, *state.Engine, uint64) {
	t.Helper()
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), statetest.WGKeyOf("primary"))
	return w, store, node.ID
}

func setCapacity(t *testing.T, store *state.Engine, nodeID uint64, change func(*apigen.NodeCapacity)) {
	t.Helper()
	if _, err := statetest.ReportNode(store, nodeID, func(r *apigen.NodeReported) { change(&r.Capacity.Value) }); err != nil {
		t.Fatal(err)
	}
}

func oneInstance(t *testing.T, store *state.Engine, deploymentID uint64) *apigen.Instance {
	t.Helper()
	live := statetest.NonFinalInstances(store, deploymentID)
	if len(live) != 1 {
		t.Fatalf("deployment %d holds %d instances that are not final, want 1", deploymentID, len(live))
	}
	return live[0]
}

func wantTarget(t *testing.T, store *state.Engine, deploymentID uint64, target apigen.InstanceTarget, pending apigen.PendingResource) *apigen.Instance {
	t.Helper()
	inst := oneInstance(t, store, deploymentID)
	if inst.State != target || inst.PendingResource != pending {
		t.Fatalf("the instance of deployment %d is %v waiting for %v, want %v waiting for %v", deploymentID, inst.State, inst.PendingResource, target, pending)
	}
	return inst
}

func assignedTo(t *testing.T, store *state.Engine, nodeID uint64) map[uint64]bool {
	t.Helper()
	rows, err := projection.Assigned(store.Projection().Tree(), nodeID)
	if err != nil {
		t.Fatal(err)
	}
	out := map[uint64]bool{}
	for _, row := range rows {
		out[row.Instance.ID] = true
	}
	return out
}

const (
	serving = apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING
	pending = apigen.InstanceTarget_INSTANCE_TARGET_PENDING
)

func TestADeploymentStatesNoMoreThanTheTotalCapacityOfItsNode(t *testing.T) {
	w, store, node := resourceStore(t)
	gpu := func(n uint32) apigen.ContainerResources {
		return apigen.ContainerResources{Devices: []apigen.DeviceRequest{{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: n}}}
	}
	law := apigen.LawDeploymentResourcesWithinNodeCapacity
	_, err := w.run(store.Self(), []apigen.Mutation{createDeployment(reserving("memory", node, false, memoryOf(8*gib+1)))})
	wantLaw(t, err, law)
	_, err = w.run(store.Self(), []apigen.Mutation{createDeployment(reserving("cpu", node, false, apigen.ContainerResources{CpuMillis: apigen.Some[uint32](4001)}))})
	wantLaw(t, err, law)
	_, err = w.run(store.Self(), []apigen.Mutation{createDeployment(reserving("gpu", node, false, gpu(1)))})
	wantLaw(t, err, law)

	// The whole of the node is within the law: the reserve is not taken off,
	// and what runs on the node is not read.
	whole := apigen.ContainerResources{MemoryBytes: apigen.Some(8 * gib), CpuMillis: apigen.Some[uint32](4000)}
	first := created(mustRun(t, w, createDeployment(reserving("first", node, false, whole))), 0)
	mustRun(t, w, createDeployment(reserving("second", node, false, whole)))
	// A CPU limit is no reservation.
	mustRun(t, w, createDeployment(reserving("limited", node, false, apigen.ContainerResources{CpuLimitMillis: apigen.Some[uint32](64000)})))

	setCapacity(t, store, node, func(c *apigen.NodeCapacity) {
		c.MemoryBytes = 4 * gib
		c.Devices = []apigen.NodeDevice{{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, ID: "GPU-a", Model: "test"}}
	})
	// A deployment that states more than its node now has is still written
	// while its resources stay as they were.
	mustRun(t, w, updateDeployment(t, w, first, func(r *apigen.DeploymentRecord) { r.Deployment.Spec.Container().Version = "v2" }))
	_, err = w.run(store.Self(), []apigen.Mutation{updateDeployment(t, w, first, setResources(memoryOf(5*gib)))})
	wantLaw(t, err, law)
	mustRun(t, w, updateDeployment(t, w, first, setResources(memoryOf(4*gib))))
	mustRun(t, w, createDeployment(reserving("one gpu", node, false, gpu(1))))
	_, err = w.run(store.Self(), []apigen.Mutation{createDeployment(reserving("two gpus", node, false, gpu(2)))})
	wantLaw(t, err, law)
}

func TestAnInstanceThatDoesNotFitIsPendingUntilItsNodeHasRoom(t *testing.T) {
	w, store, node := resourceStore(t)
	a := created(mustRun(t, w, createDeployment(reserving("a", node, true, memoryOf(4*gib)))), 0)
	running := wantTarget(t, store, a, serving, 0)
	// 8 GiB less the reserve of 500 MiB leaves no room for a second 4 GiB.
	b := created(mustRun(t, w, createDeployment(reserving("b", node, true, memoryOf(4*gib)))), 0)
	waiting := wantTarget(t, store, b, pending, apigen.PendingResource_PENDING_RESOURCE_MEMORY)
	if waiting.NodeID != node {
		t.Fatalf("the pending instance names node %d, want the node of its deployment %d", waiting.NodeID, node)
	}
	// An instance that reserves nothing is placed whatever the node holds.
	free := created(mustRun(t, w, createDeployment(reserving("free", node, true, apigen.ContainerResources{CpuLimitMillis: apigen.Some[uint32](500)}))), 0)
	wantTarget(t, store, free, serving, 0)

	if held := assignedTo(t, store, node); !held[running.ID] || held[waiting.ID] {
		t.Fatalf("the projection of the node holds %v, want the placed instance %d and not the pending one %d", held, running.ID, waiting.ID)
	}
	status := apigen.StatusVersion{Version: 1, Status: apigen.InstanceStatus{InstanceID: waiting.ID}}
	status.Status.BumpUpdatedAt()
	if err := statetest.StateStatuses(store, node, status); err == nil {
		t.Fatal("the node stated a status of an instance it is not given")
	}

	// The instance is placed in the block that finalises the one before it.
	mustRun(t, w, updateDeployment(t, w, a, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling = apigen.DedicatedScheduling(false, node) }))
	wantTarget(t, store, b, pending, apigen.PendingResource_PENDING_RESOURCE_MEMORY)
	before := store.Head().Block.BlockSeq
	markRunning(t, store, running.ID, apigen.RunningStatus_RUNNING_STATUS_STOPPED)
	placed := wantTarget(t, store, b, serving, 0)
	if placed.ID != waiting.ID {
		t.Fatalf("the placed instance is %d, want the one that was pending, %d", placed.ID, waiting.ID)
	}
	if after := store.Head().Block.BlockSeq; after != before+1 {
		t.Fatalf("the instance was placed %d blocks after the status, want in its block", after-before)
	}
	if held := assignedTo(t, store, node); !held[placed.ID] || held[running.ID] {
		t.Fatalf("the projection of the node holds %v, want the placed instance %d alone of the two", held, placed.ID)
	}
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestAPendingInstanceStatesTheFirstResourceItsNodeIsShortOf(t *testing.T) {
	w, store, node := resourceStore(t)
	setCapacity(t, store, node, func(c *apigen.NodeCapacity) {
		c.Devices = []apigen.NodeDevice{{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, ID: "GPU-a", Model: "test"}}
	})
	gpu := apigen.DeviceRequest{Kind: apigen.DeviceKind_DEVICE_KIND_NVIDIA_GPU, Count: 1}
	holder := created(mustRun(t, w, createDeployment(reserving("holder", node, true, apigen.ContainerResources{
		MemoryBytes: apigen.Some(6 * gib), CpuMillis: apigen.Some[uint32](3000), Devices: []apigen.DeviceRequest{gpu},
	}))), 0)
	wantTarget(t, store, holder, serving, 0)

	cpu := created(mustRun(t, w, createDeployment(reserving("cpu", node, true, apigen.ContainerResources{CpuMillis: apigen.Some[uint32](1001)}))), 0)
	wantTarget(t, store, cpu, pending, apigen.PendingResource_PENDING_RESOURCE_CPU)
	device := created(mustRun(t, w, createDeployment(reserving("device", node, true, apigen.ContainerResources{Devices: []apigen.DeviceRequest{gpu}}))), 0)
	wantTarget(t, store, device, pending, apigen.PendingResource_PENDING_RESOURCE_NVIDIA_GPU)
	both := created(mustRun(t, w, createDeployment(reserving("both", node, true, apigen.ContainerResources{
		MemoryBytes: apigen.Some(2 * gib), CpuMillis: apigen.Some[uint32](2000),
	}))), 0)
	wantTarget(t, store, both, pending, apigen.PendingResource_PENDING_RESOURCE_MEMORY)

	// More memory on the node leaves the instance short of CPU, and a report
	// of the node is what has the primary look again.
	setCapacity(t, store, node, func(c *apigen.NodeCapacity) { c.MemoryBytes = 16 * gib })
	wantTarget(t, store, both, pending, apigen.PendingResource_PENDING_RESOURCE_CPU)
	setCapacity(t, store, node, func(c *apigen.NodeCapacity) { c.CpuCount = 8 })
	wantTarget(t, store, both, serving, 0)
	wantTarget(t, store, cpu, serving, 0)
	wantTarget(t, store, device, pending, apigen.PendingResource_PENDING_RESOURCE_NVIDIA_GPU)
}

func TestAPendingInstanceOfADeploymentThatStopsOrChangesIsFinalised(t *testing.T) {
	w, store, node := resourceStore(t)
	mustRun(t, w, createDeployment(reserving("a", node, true, memoryOf(6*gib))))
	b := created(mustRun(t, w, createDeployment(reserving("b", node, true, memoryOf(4*gib)))), 0)
	first := wantTarget(t, store, b, pending, apigen.PendingResource_PENDING_RESOURCE_MEMORY)

	// A version that fits takes the place of the pending one at once: a
	// pending instance holds nothing a node has to stop.
	mustRun(t, w, updateDeployment(t, w, b, setResources(memoryOf(gib))))
	second := wantTarget(t, store, b, serving, 0)
	if second.ID == first.ID {
		t.Fatalf("the instance of the earlier version, %d, was placed", first.ID)
	}

	c := created(mustRun(t, w, createDeployment(reserving("c", node, true, memoryOf(4*gib)))), 0)
	wantTarget(t, store, c, pending, apigen.PendingResource_PENDING_RESOURCE_MEMORY)
	mustRun(t, w, updateDeployment(t, w, c, func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling = apigen.DedicatedScheduling(false, node) }))
	if live := statetest.NonFinalInstances(store, c); len(live) != 0 {
		t.Fatalf("a stopped deployment holds %d instances that are not final", len(live))
	}
	if err := store.CheckProjection(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestTheStandbyOfARolloverReservesBesideTheInstanceItReplaces(t *testing.T) {
	w, store, node := resourceStore(t)
	store.HoldBarrier(true)
	a := created(mustRun(t, w, createDeployment(withRollover(reserving("a", node, true, memoryOf(4*gib))))), 0)
	old := wantTarget(t, store, a, serving, 0)
	markRunning(t, store, old.ID, apigen.RunningStatus_RUNNING_STATUS_RUNNING)

	mustRun(t, w, updateDeployment(t, w, a, func(r *apigen.DeploymentRecord) { r.Deployment.Spec.Container().Version = "v2" }))
	byID := statesByID(store, a)
	if len(byID) != 2 || byID[old.ID] != serving {
		t.Fatalf("instances = %v, want the serving one and a pending one", byID)
	}
	for id, target := range byID {
		if id != old.ID && target != pending {
			t.Fatalf("the replacement is %v, want pending: both would hold 8 GiB of the 7.5 a node places", target)
		}
	}

	setCapacity(t, store, node, func(c *apigen.NodeCapacity) { c.MemoryBytes = 16 * gib })
	for id, target := range statesByID(store, a) {
		if id != old.ID && target != apigen.InstanceTarget_INSTANCE_TARGET_RUN_STANDBY {
			t.Fatalf("the replacement is %v once the node has room, want standby", target)
		}
	}
}

func wantEnding(t *testing.T, store *state.Engine, instanceID uint64, ending apigen.InstanceEnding) {
	t.Helper()
	row, err := store.Queries().GetInstance(context.Background(), instanceID)
	if err != nil {
		t.Fatal(err)
	}
	inst := row.Value
	if !inst.State.IsFinal() || inst.Ending != ending || inst.PendingResource != 0 {
		t.Fatalf("instance %d is %v ended as %v waiting for %v, want it final and ended as %v", instanceID, inst.State, inst.Ending, inst.PendingResource, ending)
	}
}

func TestAFinalInstanceStatesHowItEnded(t *testing.T) {
	w, store, node := resourceStore(t)
	stopped := func(r *apigen.DeploymentRecord) { r.Deployment.Scheduling = apigen.DedicatedScheduling(false, node) }
	a := created(mustRun(t, w, createDeployment(reserving("a", node, true, memoryOf(6*gib)))), 0)
	ran := wantTarget(t, store, a, serving, 0)
	if ran.Ending != 0 {
		t.Fatalf("an instance that is not final states the ending %v", ran.Ending)
	}
	b := created(mustRun(t, w, createDeployment(reserving("b", node, true, memoryOf(4*gib)))), 0)
	waiting := wantTarget(t, store, b, pending, apigen.PendingResource_PENDING_RESOURCE_MEMORY)

	mustRun(t, w, updateDeployment(t, w, b, stopped))
	wantEnding(t, store, waiting.ID, apigen.InstanceEnding_INSTANCE_ENDING_NEVER_PLACED)

	mustRun(t, w, updateDeployment(t, w, a, stopped))
	if terminating := wantTarget(t, store, a, apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE, 0); terminating.Ending != 0 {
		t.Fatalf("an instance that waits for its node states the ending %v", terminating.Ending)
	}
	markRunning(t, store, ran.ID, apigen.RunningStatus_RUNNING_STATUS_STOPPED)
	wantEnding(t, store, ran.ID, apigen.InstanceEnding_INSTANCE_ENDING_CONFIRMED)
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}

func TestAnEvictionEndsTheInstancesOfTheNodeWithNoConfirmation(t *testing.T) {
	w, store, _ := resourceStore(t)
	worker := nodestest.EnsureNode(store, "worker", "worker", netip.MustParseAddr("10.0.0.2"), statetest.WGKeyOf("worker")).ID
	a := created(mustRun(t, w, createDeployment(reserving("a", worker, true, memoryOf(6*gib)))), 0)
	ran := wantTarget(t, store, a, serving, 0)
	b := created(mustRun(t, w, createDeployment(reserving("b", worker, true, memoryOf(4*gib)))), 0)
	waiting := wantTarget(t, store, b, pending, apigen.PendingResource_PENDING_RESOURCE_MEMORY)
	mustRun(t, w, deleteDeployment(w, a), deleteDeployment(w, b))
	wantEnding(t, store, waiting.ID, apigen.InstanceEnding_INSTANCE_ENDING_NEVER_PLACED)
	wantTarget(t, store, a, apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE, 0)

	if _, err := statetest.EvictNode(store, store.Self(), worker); err != nil {
		t.Fatal(err)
	}
	wantEnding(t, store, ran.ID, apigen.InstanceEnding_INSTANCE_ENDING_NODE_EVICTED)
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())
}
