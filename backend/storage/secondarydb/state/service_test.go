package state

import (
	"bytes"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/sq"
)

// TestSecondaryFreshBootAndRoundTrip initialises a secondary store from scratch,
// writes an instance assignment + status, reopens it, and verifies
// everything reads back.
func TestSecondaryFreshBootAndRoundTrip(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	store := Open(dbPath)

	cfg := apigen.DeploymentRecord{
		Deployment: apigen.Deployment{ID: 7, Scheduling: apigen.DedicatedScheduling(true, 23), SpaceID: 1, Name: "api", Spec: *testSpecWithVersion("v3")},
		Metadata:   apigen.WriteMetadata{Acceptance: apigen.WriteAcceptance{Time: 1000}, Authorship: apigen.WriteAuthorship{Version: 3}},
	}
	const instanceID uint64 = 11
	store.MustApplyAssignments([]apigen.InstanceState{{
		Instance: apigen.Instance{
			ID:         instanceID,
			NodeID:     23,
			Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: 3},
			State:      apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING,
		},
		Config: cfg,
	}}, nil, nil, nil)
	store.MustWriteInstanceStatus(instanceID, func(s *apigen.InstanceStatus) bool {
		s.BumpUpdatedAt()
		s.Preparer = apigen.Some(apigen.PreparerStatus{
			Artifact: "art",
			Inputs:   apigen.InputsStatus_INPUTS_STATUS_READY,
			Image:    apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY),
		})
		s.Runner = apigen.Some(apigen.RunnerStatus{
			Status:             apigen.RunningStatus_RUNNING_STATUS_RUNNING,
			NetworkDiagnostics: []string{"listener is IPv4-only"},
		})
		return true
	})

	// Reopen: loadCache must read everything back from disk.
	store2 := Open(dbPath)
	got, _, unsub := store2.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer unsub()
	if len(got) != 1 {
		t.Fatalf("expected 1 instance, got %d", len(got))
	}
	rc := got[0].Config
	if rc.Deployment.PlacementNodeID() != 23 || rc.Version() != 3 || rc.Deployment.SpaceID != 1 || rc.Deployment.Name != "api" {
		t.Fatalf("config not round-tripped: %+v", rc)
	}
	if !got[0].Status.Present {
		t.Fatalf("status not round-tripped: %+v", got[0])
	}
	rs := got[0].Status.Value
	preparer, runner := rs.Preparer.Value, rs.Runner.Value
	if !rs.Preparer.Present || preparer.Rollup() != apigen.PreparationStatus_PREPARATION_STATUS_READY || preparer.Artifact != "art" {
		t.Fatalf("status not round-tripped: %+v", rs)
	}
	if preparer.Inputs != apigen.InputsStatus_INPUTS_STATUS_READY || preparer.Image.Value != apigen.ImageStatus_IMAGE_STATUS_READY {
		t.Fatalf("preparer stages not round-tripped: %+v", preparer)
	}
	if !rs.Runner.Present || len(runner.NetworkDiagnostics) != 1 || runner.NetworkDiagnostics[0] != "listener is IPv4-only" {
		t.Fatalf("runner diagnostics not round-tripped: %+v", runner.NetworkDiagnostics)
	}
	if !rs.UpdatedAt.Present || rs.UpdatedAt.Value.IsZero() {
		t.Fatalf("expected a non-zero time on the status, got zero")
	}
}

// A node sends a status from the row it stored, so the row holds every field
// of the status.
func TestAStoredStatusIsTheStatusThatWasWritten(t *testing.T) {
	store := Open(filepath.Join(t.TempDir(), "secondary.db"))
	const instanceID uint64 = 11
	store.MustApplyAssignments([]apigen.InstanceState{{
		Instance: apigen.Instance{ID: instanceID, NodeID: 23, Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: 3}, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING},
		Config: apigen.DeploymentRecord{
			Deployment: apigen.Deployment{ID: 7, Scheduling: apigen.DedicatedScheduling(true, 23), SpaceID: 1, Name: "api", Spec: *testSpecWithVersion("v3")},
			Metadata:   apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 3}},
		},
	}}, nil, nil, nil)
	var written apigen.InstanceStatus
	store.MustWriteInstanceStatus(instanceID, func(s *apigen.InstanceStatus) bool {
		s.BumpUpdatedAt()
		s.Preparer = apigen.Some(apigen.PreparerStatus{Artifact: "art", Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY)})
		s.Runner = apigen.Some(apigen.RunnerStatus{
			RunningPid:         apigen.Some(uint32(4242)),
			RunningArtifact:    "art",
			Status:             apigen.RunningStatus_RUNNING_STATUS_CRASHED,
			NumberOfRestarts:   3,
			LastRestartAt:      apigen.Some(time.UnixMilli(1_700_000_000_000)),
			NetworkDiagnostics: []string{"listener is IPv4-only"},
			ExitCode:           apigen.Some(int32(2)),
			CrashReason:        apigen.CrashReason_CRASH_REASON_START_FAILED,
		})
		written = *s
		return true
	})
	stored := store.StatusesAbove(instanceID, 0)
	if len(stored) != 1 {
		t.Fatalf("the store holds %d statuses, want 1", len(stored))
	}
	if got, want := stored[0].Status.Encode(), written.Encode(); !bytes.Equal(got, want) {
		t.Fatalf("the stored status is %+v, the status written is %+v", stored[0].Status, written)
	}
}

// TestSecondaryOlderAssignmentDoesNotStompPinnedConfig ensures a TERMINATE
// assignment for an older version cannot replace the pinned config of a
// newer instance for the same deployment.
func TestSecondaryOlderAssignmentDoesNotStompPinnedConfig(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	store := Open(dbPath)

	v1Spec := *nonEmptySpec()
	v1Spec.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL
	v1 := apigen.DeploymentRecord{
		Deployment: apigen.Deployment{ID: 12, Scheduling: apigen.DedicatedScheduling(false, 3), SpaceID: 1, Name: "tls-ingress-one", Spec: v1Spec},
		Metadata:   apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 1}},
	}
	v2 := v1
	v2.Metadata.Authorship.Version = 2
	v2.Deployment.Spec.Networking.Ingress = []apigen.Ingress{{
		Hostname: "one.ingress.opendeploy.test",
		Config:   apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{TlsPassthrough: &apigen.TlsPassthroughConfig{ContainerPort: 8443}}},
	}}

	store.MustApplyAssignments([]apigen.InstanceState{{
		Instance: apigen.Instance{
			ID: 14, Deployment: apigen.DeploymentRef{DeploymentID: 12, Version: 1}, NodeID: 3,
			State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING,
		},
		Config: v1,
	}}, nil, nil, nil)
	store.MustApplyAssignments([]apigen.InstanceState{{
		Instance: apigen.Instance{
			ID: 17, Deployment: apigen.DeploymentRef{DeploymentID: 12, Version: 2}, NodeID: 3,
			State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING,
		},
		Config: v2,
	}}, nil, nil, nil)
	store.MustApplyAssignments([]apigen.InstanceState{{
		Instance: apigen.Instance{
			ID: 14, Deployment: apigen.DeploymentRef{DeploymentID: 12, Version: 1}, NodeID: 3,
			State: apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE,
		},
		Config: v1,
	}}, nil, nil, nil)

	assertPinnedAssignmentConfigs(t, store.FetchScheduledSnapshot(nil))
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}
	store = Open(dbPath)
	t.Cleanup(func() { _ = store.Close() })
	assertPinnedAssignmentConfigs(t, store.FetchScheduledSnapshot(nil))
}

func assertPinnedAssignmentConfigs(t *testing.T, snapshot []apigen.InstanceState) {
	t.Helper()
	byID := map[uint64]apigen.InstanceState{}
	for _, item := range snapshot {
		byID[item.Instance.ID] = item
	}
	newer := byID[17]
	if newer.Config.Version() != 2 {
		t.Fatalf("newer instance version = %d, want 2", newer.Config.Version())
	}
	if got := len(newer.Config.Deployment.Spec.Networking.Ingress); got != 1 {
		t.Fatalf("newer instance ingress count = %d, want 1 (older TERMINATE stomped pinned config)", got)
	}
	older := byID[14]
	if older.Config.Version() != 1 || len(older.Config.Deployment.Spec.Networking.Ingress) != 0 {
		t.Fatalf("older terminate instance config = ver %d ingress %d, want v1 with no ingress",
			older.Config.Version(), len(older.Config.Deployment.Spec.Networking.Ingress))
	}
}

// TestSecondaryFinalizeAbsentDropsInstanceDurably checks that an instance missing
// from the primary's snapshot is torn down rather than kept forever. The primary
// can never re-send a FINALIZED update for an instance it has already forgotten,
// so reconciling only on receipt would strand the assignment across restarts.
func TestSecondaryFinalizeAbsentDropsInstanceDurably(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	store := Open(dbPath)

	write := func(id, deploymentID uint64) {
		store.MustApplyAssignments([]apigen.InstanceState{{
			Instance: apigen.Instance{
				ID: id, Deployment: apigen.DeploymentRef{DeploymentID: deploymentID, Version: 1}, NodeID: 5,
				State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING,
			},
			Config: apigen.DeploymentRecord{
				Deployment: apigen.Deployment{ID: deploymentID, Name: "app", Scheduling: apigen.DedicatedScheduling(false, 5), Spec: *nonEmptySpec()},
				Metadata:   apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 1}},
			},
		}}, nil, nil, nil)
	}
	write(41, 8)
	write(42, 9)

	_, updates, unsub := store.MustFetchScheduledSnapshotAndSubscribe(nil)
	defer unsub()

	// The primary knows about 41 only.
	pruned := store.MustFinalizeInstancesAbsent(map[uint64]struct{}{41: {}})
	if len(pruned) != 1 || pruned[0] != 42 {
		t.Fatalf("pruned = %v, want [42]", pruned)
	}

	// The operator reacts only to Instance.State, so a FINALIZED update must be
	// published for the workload to actually be stopped.
	select {
	case batch := <-updates:
		if len(batch) != 1 || batch[0].Instance.ID != 42 {
			t.Fatalf("notified batch = %+v, want instance 42", batch)
		}
		if batch[0].Instance.State != apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			t.Fatalf("notified state = %v, want FINALIZED", batch[0].Instance.State)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("no update published for the pruned instance")
	}

	if got := store.FetchScheduledSnapshot(nil); len(got) != 1 || got[0].Instance.ID != 41 {
		t.Fatalf("snapshot after prune = %+v, want only instance 41", got)
	}

	// Reopen: the durable row must be gone, not merely dropped from memory.
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}
	store = Open(dbPath)
	t.Cleanup(func() { _ = store.Close() })
	if got := store.FetchScheduledSnapshot(nil); len(got) != 1 || got[0].Instance.ID != 41 {
		t.Fatalf("snapshot after reopen = %+v, want only instance 41", got)
	}
}

// nonEmptySpec returns a valid spec that encodes to non-empty bytes.
func nonEmptySpec() *apigen.DeploymentSpec {
	return &apigen.DeploymentSpec{
		Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
			Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
			Runtime:         apigen.ContainerRuntime{User: "1000"},
			UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
		}}},
		Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST},
	}
}

func testSpecWithVersion(version string) *apigen.DeploymentSpec {
	spec := nonEmptySpec()
	if err := spec.SetWorkloadVersion(version); err != nil {
		panic(err)
	}
	return spec
}

func TestSecondaryLoadsACachedInstanceThatStillCarriesItsSpace(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "secondary.db")
	store := Open(dbPath)
	held := apigen.InstanceState{
		Instance: apigen.Instance{ID: 11, NodeID: 23, Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: 3}, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING},
		Config: apigen.DeploymentRecord{
			Deployment: apigen.Deployment{ID: 7, Scheduling: apigen.DedicatedScheduling(true, 23), SpaceID: 4, Name: "api", Spec: *testSpecWithVersion("v3")},
			Metadata:   apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: 3}},
		},
	}
	const removedSpaceField = 5
	legacyInstance := apigen.AppendUint64Field(held.Instance.Encode(), 4, removedSpaceField)
	blob := apigen.AppendBytes(apigen.AppendTag(nil, 1, apigen.BytesType), legacyInstance)
	blob = apigen.AppendBytes(apigen.AppendTag(blob, 2, apigen.BytesType), held.Config.Encode())
	if err := store.q.UpsertLocalInstanceCache(t.Context(), sq.UpsertLocalInstanceCacheParams{InstanceID: 11, Blob: blob}); err != nil {
		t.Fatal(err)
	}
	if err := store.Close(); err != nil {
		t.Fatal(err)
	}

	store = Open(dbPath)
	defer store.Close()
	got := store.FetchScheduledSnapshot(nil)
	if len(got) != 1 {
		t.Fatalf("instances loaded from the cache: %d", len(got))
	}
	inst := got[0].Instance
	if inst.ID != 11 || inst.NodeID != 23 || inst.Deployment.DeploymentID != 7 || inst.Deployment.Version != 3 || inst.State != held.Instance.State {
		t.Fatalf("the cached instance reads as %+v", inst)
	}
	if len(inst.UnknownFields()) == 0 {
		t.Fatal("the cached blob did not carry the removed field")
	}
	if got[0].Config.Deployment.SpaceID != 4 {
		t.Fatalf("the space of the pinned version: %d", got[0].Config.Deployment.SpaceID)
	}
	store.MustApplyAssignments([]apigen.InstanceState{held}, nil, nil, nil)
	if again := store.FetchScheduledSnapshot(nil); len(again) != 1 || len(again[0].Instance.UnknownFields()) != 0 {
		t.Fatalf("the instance after the primary sent it again: %+v", again)
	}
}
