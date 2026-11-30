package webuihandler

import (
	"os"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/instances"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func preparedInstance(version uint32, id uint64, inputs apigen.InputsStatus, image apigen.Maybe[apigen.ImageStatus]) apigen.InstanceState {
	return apigen.InstanceState{
		Instance: apigen.Instance{ID: id, Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: version}},
		Status:   apigen.Some(apigen.InstanceStatus{InstanceID: id, Preparer: apigen.Some(apigen.PreparerStatus{Inputs: inputs, Image: image})}),
	}
}

func TestLatestPrepareOutputIsTheVersionOfAnInstance(t *testing.T) {
	ready := apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY)
	building := apigen.Some(apigen.ImageStatus_IMAGE_STATUS_BUILDING)
	done := apigen.InputsStatus_INPUTS_STATUS_READY
	unprepared := apigen.InstanceState{
		Instance: apigen.Instance{ID: 30, Deployment: apigen.DeploymentRef{DeploymentID: 7, Version: 6}},
		Status:   apigen.Some(apigen.InstanceStatus{InstanceID: 30}),
	}
	for _, tt := range []struct {
		name      string
		instances []apigen.InstanceState
		want      uint32
	}{
		{"nothing prepared", nil, 0},
		{"newest prepared instance", []apigen.InstanceState{unprepared, preparedInstance(5, 20, done, ready), preparedInstance(4, 10, done, ready)}, 5},
		{"a prepare in flight wins", []apigen.InstanceState{preparedInstance(5, 20, done, ready), preparedInstance(4, 10, done, building)}, 4},
	} {
		if got := preparerOutputVersion(tt.instances); got != tt.want {
			t.Errorf("%s: latest version = %d, want %d", tt.name, got, tt.want)
		}
	}
	rollover := []apigen.InstanceState{preparedInstance(5, 20, done, building), preparedInstance(4, 10, done, ready)}
	if !preparingVersion(rollover, 5) || preparingVersion(rollover, 4) || preparingVersion(rollover, 6) {
		t.Fatal("only version 5 is being prepared")
	}
}

func TestPrepareOutputIsReadByDeploymentVersion(t *testing.T) {
	previous := ainit.StaticConfig.PrepareOutputDir
	ainit.StaticConfig.PrepareOutputDir = t.TempDir()
	t.Cleanup(func() { ainit.StaticConfig.PrepareOutputDir = previous })
	store := state.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	spec := remoteDeploymentSpec("nginx", hostNetworking())
	spec.Workload.Value.Container.Version = "1.25"
	first := createTestDeployment(store, "primary", 1, "web", &spec)
	prepared := func(record *apigen.DeploymentRecord) {
		t.Helper()
		inst := statetest.CreateInstance(store, record.Deployment.ID, record.Meta.Version, record.Deployment.PlacementNodeID(), 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
		instances.WriteStatus(store, inst.ID, func(s *apigen.InstanceStatus) bool {
			s.BumpUpdatedAt()
			s.Preparer = apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_READY)})
			return true
		})
		path := record.PrepareOutputPath()
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte("prepared "+record.WorkloadVersion()), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	prepared(first)
	next := remoteDeploymentSpec("nginx", hostNetworking())
	next.Workload.Value.Container.Version = "1.27"
	second := statetest.UpdateDeploymentSpec(store, apigen.Context{}, first.Deployment.ID, &next)
	prepared(second)
	h := &Handler{SystemConfig: testConfigService(t, store), Store: store, Queries: store.Queries(), NodeID: first.Deployment.PlacementNodeID()}
	read := func(version uint32) string {
		t.Helper()
		var out []byte
		for chunk, err := range h.PostV1DeploymentsPrepareOutput(apigen.Context{Ctx: t.Context()}, &apigen.PrepareOutputRequest{DeploymentID: first.Deployment.ID, Version: version}) {
			if err != nil {
				t.Fatalf("prepare output of version %d: %v", version, err)
			}
			out = append(out, chunk.Data...)
		}
		return string(out)
	}
	if got := read(first.Meta.Version); got != "prepared 1.25" {
		t.Fatalf("output of version %d = %q", first.Meta.Version, got)
	}
	if got := read(second.Meta.Version); got != "prepared 1.27" {
		t.Fatalf("output of version %d = %q", second.Meta.Version, got)
	}
	if got := read(0); got != "prepared 1.27" {
		t.Fatalf("latest output = %q, want the newest instance's", got)
	}
}
