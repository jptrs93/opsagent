package secondary

import (
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

// A worker answers a prepare output request by deployment version. Version 0
// is the version of an instance on the node: one that is preparing, or else
// the newest that has prepared.
func TestWorkerFindsPrepareOutputByDeploymentVersion(t *testing.T) {
	previous := ainit.StaticConfig.PrepareOutputDir
	ainit.StaticConfig.PrepareOutputDir = "/prepare"
	t.Cleanup(func() { ainit.StaticConfig.PrepareOutputDir = previous })
	store := state.Open(filepath.Join(t.TempDir(), "secondary.db"))
	t.Cleanup(func() { _ = store.Close() })
	write := func(instanceID uint64, version uint32, image apigen.ImageStatus) {
		cfg := referencingConfig(version)
		store.MustApplyAssignments([]apigen.InstanceState{{
			Instance: apigen.Instance{ID: instanceID, NodeID: 23, Deployment: apigen.DeploymentRef{DeploymentID: cfg.Deployment.ID, Version: version}, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING},
			Config:   cfg,
		}}, nil, nil, nil)
		store.MustWriteInstanceStatus(instanceID, func(s *apigen.InstanceStatus) bool {
			s.BumpUpdatedAt()
			s.Preparer = apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(image)})
			return true
		})
	}
	deploymentID := referencingConfig(1).Deployment.ID
	if got := preparerOutputVersion(deploymentInstances(store, deploymentID)); got != 0 {
		t.Fatalf("latest version with no instance = %d, want 0", got)
	}
	write(11, 8, apigen.ImageStatus_IMAGE_STATUS_READY)
	write(12, 9, apigen.ImageStatus_IMAGE_STATUS_READY)
	if got := preparerOutputVersion(deploymentInstances(store, deploymentID)); got != 9 {
		t.Fatalf("latest version = %d, want the newest instance's 9", got)
	}
	write(11, 8, apigen.ImageStatus_IMAGE_STATUS_PULLING)
	instances := deploymentInstances(store, deploymentID)
	if got := preparerOutputVersion(instances); got != 8 {
		t.Fatalf("latest version = %d, want the preparing instance's 8", got)
	}
	if !preparingVersion(instances, 8) || preparingVersion(instances, 9) {
		t.Fatal("only version 8 is being prepared")
	}
	req := apigen.PrepareOutputRequest{DeploymentID: deploymentID, Version: 8}
	if want := filepath.Join("/prepare", "7", "v8.log"); req.OutputPath() != want || referencingConfigPath(8) != want {
		t.Fatalf("request path %s, preparer path %s, want both %s", req.OutputPath(), referencingConfigPath(8), want)
	}
}

func referencingConfigPath(version uint32) string {
	cfg := referencingConfig(version)
	return cfg.PrepareOutputPath()
}
