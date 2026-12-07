package nodesoftware

import (
	"hash/fnv"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const (
	SelfBinPath                 = "/var/lib/opendeploy/bin/opendeploy"
	NetproxyStateDir            = "/var/lib/opendeploy/netproxy"
	netproxyFileDescriptorLimit = 65_536
)

// NetproxySpec is the spec of the proxy of a node at a release.
func NetproxySpec(version string) *apigen.DeploymentSpec {
	return &apigen.DeploymentSpec{
		Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
			Source: apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{
				RemoteImage: &apigen.RemoteImage{Image: NetproxyImage},
			}},
			Runtime: apigen.ContainerRuntime{
				OverrideCommand:     []string{"/opendeploy", "dataplane"},
				DefaultVolume:       apigen.DefaultVolumeMount{Disabled: true},
				FileDescriptorLimit: apigen.Some[uint32](netproxyFileDescriptorLimit),
				Mounts: []apigen.HostMount{{
					HostPath:      NetproxyStateDir,
					ContainerPath: NetproxyStateDir,
					Permission:    apigen.FilePermission_FILE_PERMISSION_READ_ONLY,
				}},
			},
			Version:         version,
			UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
		}}},
		Networking: apigen.NetworkingConfig{
			Mode: apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL,
		},
	}
}

// NetproxyInstance is the proxy of a node at a release: instance 1 of
// deployment 1 in space 0, which is no entity of the state. Its config
// version follows the release, so a new release starts it again.
func NetproxyInstance(nodeID uint64, version string) apigen.NodeInstance {
	configVersion := netproxyConfigVersion(version)
	return apigen.NodeInstance{
		Instance: apigen.Instance{
			ID:         NetproxyInstanceID,
			NodeID:     nodeID,
			State:      apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING,
			Deployment: apigen.DeploymentRef{DeploymentID: NetproxyDeploymentID, Version: configVersion},
		},
		Config: apigen.DeploymentRecord{
			Deployment: apigen.Deployment{
				ID:         NetproxyDeploymentID,
				Name:       NetproxyName,
				Scheduling: apigen.DedicatedScheduling(true, nodeID),
				Spec:       *NetproxySpec(version),
			},
			Metadata: apigen.WriteMetadata{Authorship: apigen.WriteAuthorship{Version: configVersion}},
		},
	}
}

func netproxyConfigVersion(version string) uint32 {
	h := fnv.New32a()
	h.Write([]byte(version))
	return max(h.Sum32()&0x7fffffff, 1)
}
