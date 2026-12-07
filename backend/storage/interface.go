package storage

import "github.com/jptrs93/opsagent/backend/apigen"

type DeploymentPredicate func(apigen.DeploymentRecord) bool

type InstancePredicate func(apigen.InstanceState) bool

func DeploymentKeyMatches(def apigen.Deployment, nodeID, spaceID uint64, name string) bool {
	return def.PlacementNodeID() == nodeID &&
		def.SpaceID == spaceID &&
		def.Name == name
}

// OperatorStore is the instances of a node as its reconciler holds them, read
// by the operator, the preparers and the runners. Status is keyed by
// instance id.
type OperatorStore interface {
	MustWriteInstanceStatus(instanceID uint64, f func(s *apigen.InstanceStatus) bool)
	MustFetchScheduledSnapshotAndSubscribe(predicate InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func())
}
