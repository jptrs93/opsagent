package apigen_test

import (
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
