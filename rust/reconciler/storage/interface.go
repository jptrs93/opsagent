package storage

import "github.com/jptrs93/opsagent/rust/reconciler/apigen"

type InstancePredicate func(apigen.InstanceState) bool

// OperatorStore is the instances of a node as its reconciler holds them, read
// by the operator, the preparers and the runners. Status is keyed by
// instance id.
type OperatorStore interface {
	MustWriteInstanceStatus(instanceID uint64, f func(s *apigen.InstanceStatus) bool)
	MustFetchScheduledSnapshotAndSubscribe(predicate InstancePredicate) ([]apigen.InstanceState, chan []apigen.InstanceState, func())
}
