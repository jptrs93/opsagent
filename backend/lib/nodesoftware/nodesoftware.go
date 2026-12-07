// Package nodesoftware holds what a node runs of OpenDeploy itself: its
// agent, which upgrades itself, and its proxy, opendeploy-net, which runs as
// a container. Neither is a deployment. The node states the release of each
// (Node.software).
package nodesoftware

import (
	"runtime"
)

const (
	Repo          = "github.com/jptrs93/opsagent"
	SelfUnit      = "opendeploy.service"
	ReleaseAsset  = "opendeploy-linux-" + runtime.GOARCH
	NetproxyName  = "opendeploy-net"
	NetproxyImage = "opendeploy-net"

	// The node stores the log of its agent as deployment 0, and runs its
	// proxy as deployment 1 and instance 1 on every node. Neither is an
	// entity: the ids of deployments and of instances start at 2.
	AgentLogDeploymentID uint64 = 0
	NetproxyDeploymentID uint64 = 1
	NetproxyInstanceID   uint64 = 1
)
