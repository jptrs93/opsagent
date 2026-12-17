package reconciler

import (
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

func instanceOf(id, deploymentID uint64, version uint32, target apigen.InstanceTarget, spec apigen.DeploymentSpec) apigen.InstanceState {
	return apigen.InstanceState{
		Instance: apigen.Instance{ID: id, Deployment: apigen.DeploymentRef{DeploymentID: deploymentID, Version: version}, NodeID: 3, State: target},
		Config: apigen.DeploymentRecord{
			Deployment: apigen.Deployment{ID: deploymentID, Scheduling: apigen.DedicatedScheduling(false, 3), SpaceID: 1, Name: "app", Spec: spec},
			Metadata:   apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: version}},
		},
	}
}

func containerSpec() apigen.DeploymentSpec {
	return apigen.DeploymentSpec{
		Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
			Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
			UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
		}}},
		Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL},
	}
}

func byID(items []apigen.InstanceState) map[uint64]apigen.InstanceState {
	out := map[uint64]apigen.InstanceState{}
	for _, item := range items {
		out[item.Instance.ID] = item
	}
	return out
}

// Each instance keeps the config of its own deployment version: an update
// of the older instance does not take the config of the newer.
func TestAnUpdateOfAnOlderInstanceKeepsTheConfigOfEachInstance(t *testing.T) {
	s := newInstances(func(apigen.InstanceStatus, *apigen.DeploymentRecord) {})
	v2 := containerSpec()
	v2.Networking.Ingress = []apigen.Ingress{{
		Hostname: "one.ingress.opendeploy.test",
		Config:   apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{TlsPassthrough: &apigen.TlsPassthroughConfig{ContainerPort: 8443}}},
	}}
	s.apply([]apigen.InstanceState{instanceOf(14, 12, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, containerSpec())}, false)
	s.apply([]apigen.InstanceState{instanceOf(17, 12, 2, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, v2)}, false)
	s.apply([]apigen.InstanceState{instanceOf(14, 12, 1, apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE, containerSpec())}, false)

	held := byID(s.FetchScheduledSnapshot())
	if newer := held[17]; newer.Config.Version() != 2 || len(newer.Config.Deployment.Spec.Networking.Ingress) != 1 {
		t.Fatalf("the newer instance holds version %d with %d ingresses, want version 2 with one", newer.Config.Version(), len(newer.Config.Deployment.Spec.Networking.Ingress))
	}
	if older := held[14]; older.Config.Version() != 1 || len(older.Config.Deployment.Spec.Networking.Ingress) != 0 {
		t.Fatalf("the older instance holds version %d with %d ingresses, want version 1 with none", older.Config.Version(), len(older.Config.Deployment.Spec.Networking.Ingress))
	}
}

// The primary's snapshot is its complete set of assignments, and it sends no
// FINALIZED update for an instance it no longer knows. An instance absent
// from a snapshot is published as FINALIZED, so the operator tears its
// workload down, and removed.
func TestASnapshotFinalizesAnInstanceItDoesNotHold(t *testing.T) {
	s := newInstances(func(apigen.InstanceStatus, *apigen.DeploymentRecord) {})
	s.apply([]apigen.InstanceState{
		instanceOf(41, 8, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, containerSpec()),
		instanceOf(42, 9, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, containerSpec()),
	}, false)
	_, updates, unsubscribe := s.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer unsubscribe()

	finalized := s.apply([]apigen.InstanceState{instanceOf(41, 8, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, containerSpec())}, true)
	if len(finalized) != 1 || finalized[0] != 42 {
		t.Fatalf("finalized %v, want [42]", finalized)
	}
	sawFinalized := false
	for !sawFinalized {
		select {
		case batch := <-updates:
			if batch[0].Instance.ID == 42 {
				if batch[0].Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
					t.Fatalf("instance 42 was published as %v, want FINALIZED", batch[0].Instance.State)
				}
				sawFinalized = true
			}
		case <-time.After(2 * time.Second):
			t.Fatal("no update was published for the instance absent from the snapshot")
		}
	}
	if got := s.FetchScheduledSnapshot(); len(got) != 1 || got[0].Instance.ID != 41 {
		t.Fatalf("held after the snapshot: %+v, want instance 41 alone", got)
	}
	if s.FetchInstance(42) != nil {
		t.Fatal("the finalized instance is still held")
	}
}

// A status the reconciler wrote is newer than the one the core hands back
// with the next desired state, so it is kept. Each status written reaches
// the core.
func TestTheReconcilerKeepsItsOwnStatusOfAnInstance(t *testing.T) {
	var reported []apigen.InstanceStatus
	s := newInstances(func(st apigen.InstanceStatus, _ *apigen.DeploymentRecord) { reported = append(reported, st) })
	item := instanceOf(5, 8, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, containerSpec())
	item.Status = apigen.Some(apigen.InstanceStatus{InstanceID: 5, Runner: apigen.Some(apigen.RunnerStatus{NumberOfRestarts: 1})})
	s.apply([]apigen.InstanceState{item}, true)
	if got := s.FetchScheduledSnapshot()[0].Status.Value.Runner.Value.NumberOfRestarts; got != 1 {
		t.Fatalf("an instance with no status here took %d restarts, want the core's 1", got)
	}

	s.MustWriteInstanceStatus(5, func(st *apigen.InstanceStatus) bool {
		st.Runner = apigen.Some(apigen.RunnerStatus{NumberOfRestarts: 2})
		return true
	})
	s.apply([]apigen.InstanceState{item}, false)
	if got := s.FetchScheduledSnapshot()[0].Status.Value.Runner.Value.NumberOfRestarts; got != 2 {
		t.Fatalf("the instance holds %d restarts after an update, want its own 2", got)
	}
	if len(reported) != 1 || reported[0].InstanceID != 5 || reported[0].Runner.Value.NumberOfRestarts != 2 {
		t.Fatalf("reported %+v, want the one status written", reported)
	}
}

func TestAnOverflowedSubscriberIsClosedAndAResubscribeHoldsWhatIsLeft(t *testing.T) {
	s := newInstances(func(apigen.InstanceStatus, *apigen.DeploymentRecord) {})
	s.apply([]apigen.InstanceState{instanceOf(1, 8, 1, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, containerSpec())}, false)
	_, updates, unsubscribe := s.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer unsubscribe()
	s.mu.Lock()
	for i := 0; i <= subscriberBuffer; i++ {
		s.notifyLocked(1)
	}
	s.mu.Unlock()
	s.apply([]apigen.InstanceState{instanceOf(1, 8, 1, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED, containerSpec())}, false)
	drained := 0
	for range updates {
		drained++
	}
	if drained != subscriberBuffer {
		t.Fatalf("drained %d before the close, want %d", drained, subscriberBuffer)
	}
	snapshot, next, unsubscribeNext := s.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer unsubscribeNext()
	if len(snapshot) != 0 {
		t.Fatalf("a resubscribe holds the finalized instance: %+v", snapshot)
	}
	select {
	case _, ok := <-next:
		t.Fatalf("a fresh subscriber delivered or closed (open=%v)", ok)
	default:
	}
}
