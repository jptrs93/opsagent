package apigen_test

import (
	"reflect"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/apigen/apigentest"
)

func statusWithoutSpecVersion() apigen.InstanceStatus {
	return apigen.InstanceStatus{
		InstanceID: 42,
		UpdatedAt:  apigen.Some(time.UnixMilli(1764460800000)),
		Preparer: apigen.Some(apigen.PreparerStatus{
			Artifact: "example/app:v1",
			Inputs:   apigen.InputsStatus_INPUTS_STATUS_READY,
			Image:    apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY),
		}),
		Runner: apigen.Some(apigen.RunnerStatus{
			RunningPid:       apigen.Some[uint32](812),
			RunningArtifact:  "example/app:v1",
			Status:           apigen.RunningStatus_RUNNING_STATUS_RUNNING,
			NumberOfRestarts: 3,
		}),
	}
}

func assertStatus(t *testing.T, got *apigen.InstanceStatus) {
	t.Helper()
	want := statusWithoutSpecVersion()
	if err := got.Validate(); err != nil {
		t.Fatalf("decoded status is not valid: %v", err)
	}
	p, r := got.Preparer.Value, got.Runner.Value
	if got.InstanceID != want.InstanceID || !got.UpdatedAt.Value.Equal(want.UpdatedAt.Value) || !got.Preparer.Present || !got.Runner.Present ||
		p.Artifact != "example/app:v1" || p.Inputs != apigen.InputsStatus_INPUTS_STATUS_READY || p.Image != want.Preparer.Value.Image ||
		r.RunningPid != want.Runner.Value.RunningPid || r.RunningArtifact != "example/app:v1" || r.Status != apigen.RunningStatus_RUNNING_STATUS_RUNNING || r.NumberOfRestarts != 3 {
		t.Fatalf("decoded status = %+v, want every field of %+v", got, want)
	}
}

// The write log of a release up to v0.0.635 holds statuses with
// deployment_spec_version as field 1 of the preparer and of the runner.
func TestALoggedInstanceStatusWithASpecVersionDecodes(t *testing.T) {
	status := statusWithoutSpecVersion()
	entity := apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{InstanceStatus: &status}}
	current := entity.Encode()
	logged := apigentest.WithVarint(current, 1, 4, 16, 3)
	logged = apigentest.WithVarint(logged, 1, 4, 16, 4)
	if len(logged) != len(current)+4 {
		t.Fatalf("the old payload is %d bytes, want the current %d and two fields", len(logged), len(current))
	}
	decoded, err := apigen.DecodeCoreEntity(logged)
	if err != nil {
		t.Fatal(err)
	}
	if decoded.Value.InstanceStatus == nil {
		t.Fatal("the payload did not decode as an instance status")
	}
	assertStatus(t, decoded.Value.InstanceStatus)
	again, err := apigen.DecodeCoreEntity(decoded.Encode())
	if err != nil {
		t.Fatal(err)
	}
	assertStatus(t, again.Value.InstanceStatus)
}

// A worker caches the InstanceState of each assignment. One cached by a
// release up to v0.0.638 holds the config's meta in field 2 of the record,
// and one cached up to v0.0.635 has spec_version as field 6 of that meta and
// the status fields above. The record decodes, and AdoptFormerMeta gives it
// the version it stated.
func TestAWorkerCachedDeploymentRecordWithTheFormerMetaConverts(t *testing.T) {
	record := apigen.DeploymentRecord{
		Deployment: apigen.Deployment{
			ID: 7, SpaceID: 2, Name: "api",
			Scheduling: apigen.DedicatedScheduling(true, 23),
			Spec: apigen.DeploymentSpec{
				Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
					Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
					Version:         "v1",
					UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
				}}},
				Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST},
			},
		},
	}
	var former []byte
	for _, f := range []struct {
		field apigen.Number
		value uint64
	}{{1, 1000}, {2, 2000}, {3, 31}, {4, 3}, {5, 9}, {6, 4}} {
		former = apigen.AppendVarint(apigen.AppendTag(former, f.field, apigen.VarintType), f.value)
	}
	old, err := apigen.DecodeDeploymentRecord(apigentest.WithBytes(record.Encode(), 2, former))
	if err != nil {
		t.Fatal(err)
	}
	if found, err := old.AdoptFormerMeta(); err != nil || !found {
		t.Fatalf("AdoptFormerMeta = %v, %v", found, err)
	}
	if old.Version() != 9 || old.Metadata.CreatedTime != 1000 || old.Metadata.Acceptance.Time != 2000 || old.Deleted {
		t.Fatalf("converted metadata = %+v, want version 9", old.Metadata)
	}
	if !reflect.DeepEqual(old.Deployment, record.Deployment) {
		t.Fatalf("decoded deployment = %+v, want %+v", old.Deployment, record.Deployment)
	}
	again, err := apigen.DecodeDeploymentRecord(old.Encode())
	if err != nil {
		t.Fatal(err)
	}
	if found, err := again.AdoptFormerMeta(); err != nil || found || again.Version() != 9 {
		t.Fatalf("a converted record read back: former meta found=%v err=%v version=%d", found, err, again.Version())
	}
	deleted, err := apigen.DecodeDeploymentRecord(apigentest.WithBytes(record.Encode(), 2, apigen.AppendVarint(apigen.AppendTag(former, 8, apigen.VarintType), 1)))
	if err != nil {
		t.Fatal(err)
	}
	if _, err := deleted.AdoptFormerMeta(); err != nil || !deleted.Deleted {
		t.Fatalf("the delete mark of the former meta was not carried: %v", err)
	}

	state := apigen.InstanceState{
		Instance: apigen.Instance{ID: 42, NodeID: 23, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING, Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: 9}},
		Config:   record,
		Status:   apigen.Some(statusWithoutSpecVersion()),
	}
	cached := apigentest.WithBytes(state.Encode(), 2, former, 2)
	cached = apigentest.WithVarint(cached, 1, 4, 3, 3)
	cached = apigentest.WithVarint(cached, 1, 4, 3, 4)
	decoded, err := apigen.DecodeInstanceState(cached)
	if err != nil {
		t.Fatal(err)
	}
	if found, err := decoded.Config.AdoptFormerMeta(); err != nil || !found {
		t.Fatalf("AdoptFormerMeta on the cached assignment = %v, %v", found, err)
	}
	if decoded.Config.Version() != 9 || decoded.Instance.Deployment.Version != 9 || !reflect.DeepEqual(decoded.Config.Deployment, record.Deployment) {
		t.Fatalf("decoded assignment = %+v, want the config of version 9", decoded)
	}
	if !decoded.Status.Present {
		t.Fatal("the cached status was lost")
	}
	assertStatus(t, &decoded.Status.Value)
}
