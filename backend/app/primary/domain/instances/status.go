package instances

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type Store struct {
	*state.Engine
}

func (s Store) MustWriteInstanceStatus(instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	WriteStatus(s.Engine, instanceID, f)
}

func (s Store) FetchInstance(instanceID uint64) *apigen.Instance {
	inst, err := Live(context.Background(), s.Queries(), instanceID)
	if err != nil {
		return nil
	}
	return inst
}

func Live(ctx context.Context, q *pq.Queries, instanceID uint64) (*apigen.Instance, error) {
	event, err := q.GetInstance(ctx, instanceID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	if event.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		return nil, nil
	}
	inst := event.Value
	return &inst, nil
}

func WriteStatus(store *state.Engine, instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	ctx := context.Background()
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		inst, err := Live(ctx, q, instanceID)
		if err != nil || inst == nil {
			return err
		}
		current, err := q.GetLatestInstanceStatus(ctx, instanceID)
		if errors.Is(err, sql.ErrNoRows) {
			current = &apigen.InstanceStatus{}
		} else if err != nil {
			return err
		}
		current.InstanceID = instanceID
		if !f(current) {
			return nil
		}
		current.InstanceID = instanceID
		return writeStatus(ctx, q, b, current)
	}); err != nil {
		panic(fmt.Sprintf("write instance status: %v", err))
	}
}

// WriteReplicatedStatus writes the status a node reported, as a write of
// that node.
func WriteReplicatedStatus(store *state.Engine, nodeID uint64, st *apigen.InstanceStatus) {
	if st == nil || st.InstanceID == 0 || !st.UpdatedAt.Present {
		return
	}
	ctx := context.Background()
	current := *st
	if err := state.Write(store, apigen.NodeAuthor(nodeID), func(q *pq.Queries, b *state.Block) error {
		return writeStatus(ctx, q, b, &current)
	}); err != nil && !errors.Is(err, sql.ErrNoRows) {
		panic(fmt.Sprintf("write replicated instance status: %v", err))
	}
}

func writeStatus(ctx context.Context, q *pq.Queries, b *state.Block, st *apigen.InstanceStatus) error {
	event, err := q.GetInstance(ctx, st.InstanceID)
	if err != nil {
		return err
	}
	previous, err := q.GetLatestInstanceStatus(ctx, event.Value.ID)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	if previous != nil && st.UpdatedAt.Value.Before(previous.UpdatedAt.Value) {
		return nil
	}
	b.Apply(ctx, pq.InstanceStatusMutation(pq.CanonicalInstanceStatus(st)))
	return nil
}

func EnsureRunInstance(store *state.Engine, deploymentID uint64, deploymentVersion uint32, nodeID uint64, instanceOrdinal uint32, initial apigen.InstanceTarget) (*apigen.Instance, bool) {
	ctx := context.Background()
	if !initial.WantsRunning() {
		panic(fmt.Sprintf("EnsureRunInstance: initial state %v is not runnable", initial))
	}
	var existing *apigen.Instance
	inst := &apigen.Instance{
		Deployment:      apigen.DeploymentRef{DeploymentID: deploymentID, Version: deploymentVersion},
		NodeID:          nodeID,
		InstanceOrdinal: instanceOrdinal,
		State:           initial,
	}
	if err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		events, err := q.ListNonFinalInstancesForDeployment(ctx, deploymentID)
		if err != nil {
			return err
		}
		for _, event := range events {
			current := event.Value
			if current.Deployment.Version == deploymentVersion && current.NodeID == nodeID && current.InstanceOrdinal == instanceOrdinal && current.State.WantsRunning() {
				existing = &current
				return nil
			}
		}
		if _, err := q.GetDeploymentVersion(ctx, deploymentID, deploymentVersion); err != nil {
			return err
		}
		inst.ID = erru.Must(q.NextInstanceID(ctx))
		b.Apply(ctx, pq.InstanceMutation(pq.Create, inst))
		return nil
	}); err != nil {
		panic(fmt.Sprintf("EnsureRunInstance: %v", err))
	}
	if existing != nil {
		return existing, false
	}
	return inst, true
}
