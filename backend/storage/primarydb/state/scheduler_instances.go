package state

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func must0(err error) {
	if err != nil {
		panic(err)
	}
}

func must[T any](v T, err error) T {
	must0(err)
	return v
}

func found[T any](v *T, err error) *T {
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	must0(err)
	return v
}

type schedulingInstance struct {
	Event  pq.InstanceEvent
	Config apigen.DeploymentRecord
	Status apigen.InstanceStatus
}

func readSchedulingState(ctx context.Context, q *pq.Queries, deploymentID uint64) (*apigen.DeploymentRecord, []schedulingInstance) {
	cfg := found(q.GetLatestDeployment(ctx, deploymentID))
	events := must(q.ListNonFinalInstancesForDeployment(ctx, deploymentID))
	out := make([]schedulingInstance, 0, len(events))
	for _, event := range events {
		pinned := must(q.GetDeploymentVersion(ctx, event.Value.Deployment.DeploymentID, event.Value.Deployment.Version))
		entry := schedulingInstance{Event: *event, Config: *pinned}
		if status := found(q.GetLatestInstanceStatus(ctx, event.InstanceID)); status != nil {
			entry.Status = *status
		}
		out = append(out, entry)
	}
	return cfg, out
}

func newInstance(ctx context.Context, q *pq.Queries, cfg *apigen.DeploymentRecord, ordinal uint32, target apigen.InstanceTarget) *apigen.Instance {
	return &apigen.Instance{
		ID:              must(q.NextInstanceID(ctx)),
		Deployment:      apigen.DeploymentRef{DeploymentID: cfg.Deployment.ID, Version: cfg.Version()},
		NodeID:          cfg.Deployment.PlacementNodeID(),
		InstanceOrdinal: ordinal,
		State:           target,
	}
}
