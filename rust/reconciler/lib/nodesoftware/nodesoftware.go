// Package nodesoftware defines the local network proxy placement.
package nodesoftware

const (
	NetproxyName  = "opendeploy-net"
	NetproxyImage = "opendeploy-net"

	// The node stores the log of its agent as deployment 0, and runs its
	// proxy as deployment 1 and instance 1 on every node. Neither is an
	// entity: the ids of deployments and of instances start at 2.
	AgentLogDeploymentID uint64 = 0
	NetproxyDeploymentID uint64 = 1
	NetproxyInstanceID   uint64 = 1
)
