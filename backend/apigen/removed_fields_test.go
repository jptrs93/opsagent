package apigen_test

import (
	"net/netip"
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

// The write log of a release up to v0.0.643 holds nodes with the time of an
// open request for enrolment as field 3 and the time of the last request as
// field 6.
func TestALoggedNodeWithTheTimesOfItsEnrollmentRequestDecodes(t *testing.T) {
	node := apigen.Node{
		ID:       7,
		Status:   apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
		Operator: apigen.NodeOperator{Name: "worker", Roles: []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_SECONDARY}, EnrolledTime: apigen.TimeOf(time.UnixMilli(1764460800000))},
		Reported: apigen.NodeReported{Identifier: "machine", UnderlayAddress: apigen.AddrOf(netip.MustParseAddr("192.0.2.2")), HostAddresses: []apigen.IpAddress{}},
	}
	entity := apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &node}}
	current := entity.Encode()
	stamp := apigen.AppendVarint(apigen.AppendTag(nil, 1, apigen.VarintType), 1764460800)
	logged := apigentest.WithBytes(current, 3, stamp, 3)
	logged = apigentest.WithBytes(logged, 6, stamp, 3)
	if len(logged) <= len(current) {
		t.Fatal("the old payload holds no field more than the current one")
	}
	decoded, err := apigen.DecodeCoreEntity(logged)
	if err != nil {
		t.Fatal(err)
	}
	got := decoded.Value.Node
	if got == nil || got.ID != 7 || got.Status != node.Status || got.Operator.Name != "worker" || got.Reported.Identifier != "machine" || got.Invite.Present {
		t.Fatalf("decoded node = %+v, want every field of %+v and no invite", got, node)
	}
	if err := got.Validate(); err != nil {
		t.Fatalf("decoded node is not valid: %v", err)
	}
}
