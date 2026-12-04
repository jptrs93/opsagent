package nodes

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/goutil/ptru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const DefaultSpaceID uint64 = 1

func NormalizedUserSpaceID(spaceID uint64) uint64 {
	if spaceID == 0 {
		return DefaultSpaceID
	}
	return spaceID
}

func InvalidateNodeRuntimeState(store *state.Engine, nodeID uint64) (int64, error) {
	if nodeID == 0 {
		return 0, fmt.Errorf("deployment node ID must be positive")
	}
	ctx := context.Background()
	var invalidated int64
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		if _, err := q.GetNodeRowByID(ctx, nodeID); err != nil {
			return err
		}
		var ms []pq.Mutation
		instances, err := q.ListViewInstancesForNode(ctx, nodeID)
		if err != nil {
			return err
		}
		for _, event := range instances {
			inst := event.Value
			cfg, err := q.GetDeploymentVersion(ctx, inst.Deployment.DeploymentID, inst.Deployment.Version)
			if err != nil {
				return err
			}
			if internaldeploy.IsSelfConfig(cfg) {
				continue
			}
			previous, err := q.GetLatestInstanceStatus(ctx, inst.ID)
			if errors.Is(err, sql.ErrNoRows) {
				continue
			}
			if err != nil {
				return err
			}
			tombstone := &apigen.InstanceStatus{InstanceID: inst.ID, UpdatedAt: previous.UpdatedAt}
			tombstone.BumpUpdatedAt()
			write, err := q.NextInstanceStatus(ctx, tombstone)
			if err != nil {
				return err
			}
			ms = append(ms, write)
			invalidated++
		}
		previous, err := q.GetLatestNodeStatus(ctx, nodeID)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return err
		}
		tombstone := &apigen.NodeStatus{NodeID: nodeID}
		if previous != nil {
			tombstone.UpdatedAt = previous.UpdatedAt
		}
		tombstone.BumpUpdatedAt()
		statusWrite, err := q.NextNodeStatus(ctx, tombstone)
		if err != nil {
			return err
		}
		ms = append(ms, statusWrite)
		b.Apply(ctx, ms...)
		return nil
	})
	if err != nil {
		return 0, fmt.Errorf("invalidate runtime state for node %d: %w", nodeID, err)
	}
	return invalidated, nil
}

func ListSpaces(q *pq.Queries) []*apigen.Space {
	rows := erru.Must(q.ListSpaces(context.Background()))
	out := make([]*apigen.Space, 0, len(rows))
	for _, row := range rows {
		out = append(out, ptru.To(row))
	}
	return out
}

func CreateSpace(store *state.Engine, name string, author apigen.Author) (*apigen.Space, error) {
	ctx := context.Background()
	var space *apigen.Space
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SPACE)
		if err != nil {
			return err
		}
		space = &apigen.Space{ID: id, Name: name}
		b.Apply(ctx, pq.SpaceMutation(pq.Create, *space))
		return nil
	})
	return space, err
}
