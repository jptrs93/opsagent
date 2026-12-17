package reconciler

import (
	"context"
	"maps"
	"os"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/rust/reconciler/ainit"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/runtimeinputs"
)

// memInputs is a runtimeinputs.Persistence in memory.
type memInputs struct {
	secrets, plain map[apigen.ValueRef]string
}

func newMemInputs() *memInputs {
	return &memInputs{secrets: map[apigen.ValueRef]string{}, plain: map[apigen.ValueRef]string{}}
}

func (m *memInputs) LoadRuntimeInputs() (map[apigen.ValueRef]string, map[apigen.ValueRef]string, error) {
	return maps.Clone(m.secrets), maps.Clone(m.plain), nil
}

func (m *memInputs) StoreRuntimeInputs(secrets, plain map[apigen.ValueRef]string) error {
	maps.Copy(m.secrets, secrets)
	maps.Copy(m.plain, plain)
	return nil
}

func (m *memInputs) RetainRuntimeInputs(secrets, plain map[apigen.ValueRef]struct{}) (int, error) {
	dropped := 0
	for ref := range m.secrets {
		if _, ok := secrets[ref]; !ok {
			delete(m.secrets, ref)
			dropped++
		}
	}
	for ref := range m.plain {
		if _, ok := plain[ref]; !ok {
			delete(m.plain, ref)
			dropped++
		}
	}
	return dropped, nil
}

func retentionTestStore(t *testing.T) (*instances, *runtimeinputs.RuntimeInputs) {
	t.Helper()
	persistence := newMemInputs()
	if err := persistence.StoreRuntimeInputs(map[apigen.ValueRef]string{vr(1): "kept", vr(2): "dropped"}, map[apigen.ValueRef]string{vr(3): "dropped"}); err != nil {
		t.Fatalf("StoreRuntimeInputs: %v", err)
	}
	inputs, err := runtimeinputs.NewPersistent(nil, nil, nil, persistence)
	if err != nil {
		t.Fatalf("NewPersistent: %v", err)
	}
	return newInstances(func(apigen.InstanceStatus, *apigen.DeploymentRecord) {}), inputs
}

func withRetentionAssetDir(t *testing.T, names ...string) string {
	t.Helper()
	dir := t.TempDir()
	previous := ainit.StaticConfig.AssetCacheDir
	ainit.StaticConfig.AssetCacheDir = dir
	t.Cleanup(func() { ainit.StaticConfig.AssetCacheDir = previous })
	for _, name := range names {
		if err := os.WriteFile(filepath.Join(dir, name), []byte("x"), 0o644); err != nil {
			t.Fatalf("seeding %s: %v", name, err)
		}
	}
	return dir
}

// referencing builds a config that references secret 1 and asset 4, matching the
// values seeded by retentionTestStore and withRetentionAssetDir.
func referencingConfig(version uint32) apigen.DeploymentRecord {
	return apigen.DeploymentRecord{
		Deployment: apigen.Deployment{
			ID:         7,
			Scheduling: apigen.DedicatedScheduling(false, 23),
			SpaceID:    1,
			Name:       "api",
			Spec: apigen.DeploymentSpec{Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
				Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
				UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
				Runtime: apigen.ContainerRuntime{
					AssetMounts: []apigen.AssetMount{{Asset: vr(4).Asset(), ContainerPath: "/srv/asset", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY}},
					EnvVars:     map[string]apigen.EnvVar{"TOKEN": {Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: apigen.SecretRef{SecretID: 1, Version: 1}}}}},
				},
			}}}, Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST}},
		},
		Metadata: apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: version}},
	}
}

func writeInstance(t *testing.T, store *instances, instanceID uint64, cfg apigen.DeploymentRecord, target apigen.InstanceTarget, started bool) {
	t.Helper()
	store.apply([]apigen.InstanceState{{
		Instance: apigen.Instance{
			ID:         instanceID,
			NodeID:     23,
			Deployment: apigen.DeploymentRef{DeploymentID: cfg.Deployment.ID, Version: cfg.Version()},
			State:      target,
		},
		Config: cfg,
	}}, false)
	store.MustWriteInstanceStatus(instanceID, func(s *apigen.InstanceStatus) bool {
		s.BumpUpdatedAt()
		s.Preparer = apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY)})
		if started {
			s.Runner = apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})
		}
		return true
	})
}

func TestSweepDropsOnlyUnreferencedInputsAndAssets(t *testing.T) {
	store, inputs := retentionTestStore(t)
	assetDir := withRetentionAssetDir(t, "4@1", "9@1")
	writeInstance(t, store, 11, referencingConfig(3), apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, true)

	sweepRuntimeInputs(context.Background(), store, inputs, nil, nil)

	if _, ok := inputs.ResolveSecret(vr(1)); !ok {
		t.Fatal("referenced secret 1 was dropped")
	}
	if _, ok := inputs.ResolveSecret(vr(2)); ok {
		t.Fatal("unreferenced secret 2 survived")
	}
	if _, ok := inputs.ResolvePlainValue(vr(3)); ok {
		t.Fatal("unreferenced config 3 survived")
	}
	if _, err := os.Stat(filepath.Join(assetDir, "4@1")); err != nil {
		t.Fatalf("referenced asset 4 was removed: %v", err)
	}
	if _, err := os.Stat(filepath.Join(assetDir, "9@1")); !os.IsNotExist(err) {
		t.Fatal("unreferenced asset 9 survived")
	}
}

// An instance that is prepared and has no runner yet is about to start a
// container, so the sweep must wait — and because ids are shared between
// deployments, it has to wait for all of them, not just the one that is
// mid-transition.
func TestSweepSkipsEntirelyWhileAnyInstanceIsMidRollout(t *testing.T) {
	store, inputs := retentionTestStore(t)
	assetDir := withRetentionAssetDir(t, "4@1", "9@1")
	writeInstance(t, store, 11, referencingConfig(3), apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, true)
	other := referencingConfig(4)
	other.Deployment.ID = 8
	other.Deployment.Name = "secondary"
	writeInstance(t, store, 12, other, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, false)

	sweepRuntimeInputs(context.Background(), store, inputs, nil, nil)

	if _, ok := inputs.ResolveSecret(vr(2)); !ok {
		t.Fatal("swept while an instance was mid-rollout")
	}
	if _, err := os.Stat(filepath.Join(assetDir, "9@1")); err != nil {
		t.Fatalf("swept cached assets while an instance was mid-rollout: %v", err)
	}
}

// An instance being torn down is not going to start a new container, so it
// must not block the sweep for as long as it lingers.
func TestSweepTreatsTerminatingInstancesAsSettled(t *testing.T) {
	store, inputs := retentionTestStore(t)
	withRetentionAssetDir(t)
	// Deliberately without a runner: for a terminating instance that says nothing.
	writeInstance(t, store, 11, referencingConfig(3), apigen.InstanceTarget_INSTANCE_TARGET_TERMINATE, false)

	sweepRuntimeInputs(context.Background(), store, inputs, nil, nil)

	if _, ok := inputs.ResolveSecret(vr(2)); ok {
		t.Fatal("stopped instance blocked the sweep")
	}
	if _, ok := inputs.ResolveSecret(vr(1)); !ok {
		t.Fatal("a stopped instance stopped contributing its own refs")
	}
}

func vr(id uint64) apigen.ValueRef { return apigen.ValueRef{ID: id, Version: 1} }
