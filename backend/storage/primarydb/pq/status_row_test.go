package pq

import (
	"bytes"
	"path/filepath"
	"reflect"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// requireEveryFieldSet fails for a field left at its zero value, so a field
// added to a status has to be added to the report of the test below.
func requireEveryFieldSet(t *testing.T, v reflect.Value, path string) {
	t.Helper()
	if v.Kind() != reflect.Struct || v.Type() == reflect.TypeOf(time.Time{}) {
		if v.IsZero() {
			t.Fatalf("%s is not set: the report of this test states every field", path)
		}
		return
	}
	for i := range v.NumField() {
		if field := v.Type().Field(i); field.IsExported() {
			requireEveryFieldSet(t, v.Field(i), path+"."+field.Name)
		}
	}
}

// The state trees read a status back from its row, so a field the row does
// not hold never reaches a viewer.
func TestAStatusReadsBackFromItsRowAsItWasReported(t *testing.T) {
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	ctx := t.Context()
	now := time.UnixMilli(time.Now().UnixMilli())
	primary, worker := apigen.NodeAuthor(1), apigen.NodeAuthor(3)
	instance := &apigen.Instance{ID: 5, Deployment: apigen.DeploymentRef{DeploymentID: 42, Version: 1}, NodeID: 3, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING}
	writeBlockForTest(t, q, by(primary, now.UnixMilli(),
		NodeMutation(Create, nodeForTest(3, "node-c")),
		DeploymentMutation(Create, deploymentForTest(42, "app")),
		InstanceMutation(Create, instance)))

	reported := &apigen.InstanceStatus{
		InstanceID: 5,
		UpdatedAt:  apigen.Some(now),
		Preparer: apigen.Some(apigen.PreparerStatus{
			Artifact: "sha256:aa", Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY),
		}),
		Runner: apigen.Some(apigen.RunnerStatus{
			RunningPid: apigen.Some(uint32(77)), RunningArtifact: "sha256:aa", Status: apigen.RunningStatus_RUNNING_STATUS_CRASHED,
			NumberOfRestarts: 3, LastRestartAt: apigen.Some(now), NetworkDiagnostics: []string{"port 80 is taken"},
			ExitCode: apigen.Some(int32(143)), CrashReason: apigen.CrashReason_CRASH_REASON_START_FAILED,
		}),
	}
	requireEveryFieldSet(t, reflect.ValueOf(*reported), "InstanceStatus")
	writeBlockForTest(t, q, by(worker, now.UnixMilli(), InstanceStatusMutation(1, reported)))
	got, err := q.GetLatestInstanceStatus(ctx, 5)
	if err != nil {
		t.Fatal(err)
	}
	if want := CanonicalInstanceStatus(reported); !bytes.Equal(got.Encode(), want.Encode()) {
		t.Fatalf("the row of an instance status reads back as\n%+v\nwant the report\n%+v", got, want)
	}

	node := &apigen.NodeStatus{
		NodeID: 3, UpdatedAt: apigen.Some(now), IsConnected: true, LastConnectedAt: apigen.Some(now),
		RemoteAddress: "192.0.2.7:4411", OpendeployVersion: "v0.0.1", RuntimeVersions: "containerd 2.0.4, runc 1.2.6",
	}
	requireEveryFieldSet(t, reflect.ValueOf(*node), "NodeStatus")
	writeBlockForTest(t, q, by(primary, now.UnixMilli(), NodeStatusMutation(1, node)))
	gotNode, err := q.GetLatestNodeStatus(ctx, 3)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(gotNode.Encode(), node.Encode()) {
		t.Fatalf("the row of a node status reads back as\n%+v\nwant the report\n%+v", gotNode, node)
	}
}
