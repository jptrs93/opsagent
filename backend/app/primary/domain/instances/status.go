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
		write, err := q.NextInstanceStatus(ctx, pq.CanonicalInstanceStatus(current))
		if err != nil {
			return err
		}
		b.Apply(ctx, write)
		return nil
	}); err != nil {
		panic(fmt.Sprintf("write instance status: %v", err))
	}
}

// StatusGapError refuses a batch of statuses: the batch does not state the
// version after the one the primary holds of an instance.
type StatusGapError struct {
	InstanceID    uint64
	Held, Version uint32
}

func (e *StatusGapError) Error() string {
	return fmt.Sprintf("instance %d is at status version %d and the batch states version %d next", e.InstanceID, e.Held, e.Version)
}

// WriteReportedStatuses writes the statuses a node reported as one write of
// that node, so one block holds them and the scheduler runs once after the
// last. A version the primary holds is skipped. The version after the one it
// holds must come next: a batch that states another is refused whole.
func WriteReportedStatuses(store *state.Engine, nodeID uint64, reports []apigen.StatusVersion) error {
	ctx := context.Background()
	return state.Write(store, apigen.NodeAuthor(nodeID), func(q *pq.Queries, b *state.Block) error {
		held := map[uint64]uint32{}
		var writes []pq.Mutation
		for i := range reports {
			report := &reports[i]
			id := report.Status.InstanceID
			current, read := held[id]
			if !read {
				var err error
				if current, err = q.StatusVersion(ctx, apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, id); err != nil {
					return err
				}
				held[id] = current
			}
			if report.Version <= current {
				continue
			}
			if report.Version != current+1 {
				return &StatusGapError{InstanceID: id, Held: current, Version: report.Version}
			}
			held[id] = report.Version
			writes = append(writes, pq.InstanceStatusMutation(report.Version, pq.CanonicalInstanceStatus(&report.Status)))
		}
		for _, write := range writes {
			b.Apply(ctx, write)
		}
		return nil
	})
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
