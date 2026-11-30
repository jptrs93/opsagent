package scheduler

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

type schedulingInstance struct {
	Event  pq.InstanceEvent
	Config apigen.DeploymentRecord
	Status apigen.InstanceStatus
}

func readSchedulingState(ctx context.Context, q *pq.Queries, deploymentID uint64) (*apigen.DeploymentRecord, []schedulingInstance, error) {
	cfg, err := q.GetLatestDeployment(ctx, deploymentID)
	if errors.Is(err, sql.ErrNoRows) {
		cfg = nil
	} else if err != nil {
		return nil, nil, err
	}
	events, err := q.ListNonFinalInstancesForDeployment(ctx, deploymentID)
	if err != nil {
		return nil, nil, err
	}
	out := make([]schedulingInstance, 0, len(events))
	for _, event := range events {
		pinned, err := q.GetDeploymentVersion(ctx, event.Value.Deployment.DeploymentID, event.Value.Deployment.Version)
		if err != nil {
			return nil, nil, err
		}
		entry := schedulingInstance{Event: *event, Config: *pinned}
		status, err := q.GetLatestInstanceStatus(ctx, event.InstanceID)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return nil, nil, err
		}
		if status != nil {
			entry.Status = *status
		}
		out = append(out, entry)
	}
	return cfg, out, nil
}

func newInstance(ctx context.Context, q *pq.Queries, seq int64, cfg *apigen.DeploymentRecord, ordinal uint32, target apigen.InstanceTarget, at time.Time) (*pq.InstanceEvent, error) {
	id, err := q.NextInstanceID(ctx)
	if err != nil {
		return nil, err
	}
	inst := &apigen.Instance{
		ID:              id,
		Deployment:      apigen.DeploymentRef{DeploymentID: cfg.Deployment.ID, Version: cfg.Meta.Version},
		NodeID:          cfg.Deployment.PlacementNodeID(),
		InstanceOrdinal: ordinal,
		SpaceID:         cfg.Deployment.SpaceID,
	}
	return pq.NewInstanceEvent(seq, inst, target, at), nil
}

func EnsureRunInstance(store *state.Service, deploymentID uint64, deploymentVersion uint32, nodeID uint64, instanceOrdinal uint32, initial apigen.InstanceTarget) (*apigen.Instance, bool) {
	ctx := context.Background()
	if !initial.WantsRunning() {
		panic(fmt.Sprintf("EnsureRunInstance: initial state %v is not runnable", initial))
	}
	var existing *apigen.Instance
	now := time.Now()
	inst := &apigen.Instance{
		Deployment:      apigen.DeploymentRef{DeploymentID: deploymentID, Version: deploymentVersion},
		NodeID:          nodeID,
		InstanceOrdinal: instanceOrdinal,
		State:           initial,
	}
	if err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		cfg, err := q.GetDeploymentVersion(ctx, deploymentID, deploymentVersion)
		if err != nil {
			return err
		}
		inst.SpaceID = cfg.Deployment.SpaceID
		inst.ID = erru.Must(q.NextInstanceID(ctx))
		event := pq.NewInstanceEvent(u.Seq, inst, initial, now)
		return q.Apply(ctx, u, pq.InstanceMutation(apigen.AuthzVerb_AUTHZ_VERB_CREATE, event))
	}); err != nil {
		panic(fmt.Sprintf("EnsureRunInstance: %v", err))
	}
	if existing != nil {
		return existing, false
	}
	return inst, true
}
