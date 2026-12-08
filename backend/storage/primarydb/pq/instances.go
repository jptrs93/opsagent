package pq

import (
	"context"
	"database/sql"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const instanceColumns = `e.id, e.deployment_id, e.deployment_version, e.node_id, e.instance_ordinal, e.state, e.pending_resource, e.metadata`

const latestInstanceStatusJoin = ` LEFT JOIN scheduled_instance_status s ON s.scheduled_instance_id = e.id`

func scanInstanceEventInto(event *InstanceEvent, extra []any, row scanner) error {
	var state, pending int64
	dest := []any{&event.InstanceID, &event.Value.Deployment.DeploymentID, &event.Value.Deployment.Version,
		&event.Value.NodeID, &event.Value.InstanceOrdinal, &state, &pending, metadataInto(&event.Meta)}
	if err := row.Scan(append(dest, extra...)...); err != nil {
		return err
	}
	event.Value.ID = event.InstanceID
	event.Value.State = apigen.InstanceTarget(state)
	event.Value.PendingResource = apigen.PendingResource(pending)
	return nil
}

func scanInstanceEvent(row scanner) (*InstanceEvent, error) {
	var event InstanceEvent
	if err := scanInstanceEventInto(&event, nil, row); err != nil {
		return nil, err
	}
	return &event, nil
}

func (q *Queries) queryInstanceEvents(ctx context.Context, where string, args ...any) ([]*InstanceEvent, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+instanceColumns+` FROM scheduled_instances e `+where+` ORDER BY e.id`, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var events []*InstanceEvent
	for rows.Next() {
		event, err := scanInstanceEvent(rows)
		if err != nil {
			return nil, err
		}
		events = append(events, event)
	}
	return events, rows.Err()
}

func (q *Queries) NextInstanceID(ctx context.Context) (uint64, error) {
	return q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_INSTANCE)
}

// GetInstance returns an instance, final or not, or sql.ErrNoRows for an id
// no instance has.
func (q *Queries) GetInstance(ctx context.Context, id uint64) (*InstanceEvent, error) {
	return scanInstanceEvent(q.db.QueryRowContext(ctx, `SELECT `+instanceColumns+` FROM scheduled_instances e WHERE e.id = ?`, id))
}

// ListAllInstances returns every instance.
func (q *Queries) ListAllInstances(ctx context.Context) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, ``)
}

// ListViewInstances returns the instances of the view state: the non-final
// ones plus the newest final per ordinal of a live deployment.
func (q *Queries) ListViewInstances(ctx context.Context) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.in_view = 1`)
}

// ListViewInstancesOf returns the instances of one deployment that are in
// the view state.
func (q *Queries) ListViewInstancesOf(ctx context.Context, deploymentID uint64) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.deployment_id = ? AND e.in_view = 1`, deploymentID)
}

// ListInstancesOfDeployment returns every instance a deployment ever had.
func (q *Queries) ListInstancesOfDeployment(ctx context.Context, deploymentID uint64) ([]apigen.Instance, error) {
	events, err := q.queryInstanceEvents(ctx, `WHERE e.deployment_id = ?`, deploymentID)
	if err != nil {
		return nil, err
	}
	out := make([]apigen.Instance, 0, len(events))
	for _, e := range events {
		out = append(out, e.Value)
	}
	return out, nil
}

func (q *Queries) ListNonFinalInstances(ctx context.Context) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.state != ?`, int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED))
}

func (q *Queries) ListNonFinalInstancesForDeployment(ctx context.Context, deploymentID uint64) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.deployment_id = ? AND e.state != ?`, deploymentID, int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED))
}

// ListInstancesForNode returns every instance a node ever ran.
func (q *Queries) ListInstancesForNode(ctx context.Context, nodeID uint64) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.node_id = ?`, nodeID)
}

// ListViewInstancesForNode returns the instances of a node that are in the
// view state.
func (q *Queries) ListViewInstancesForNode(ctx context.Context, nodeID uint64) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.node_id = ? AND e.in_view = 1`, nodeID)
}

// ListPlacedInstancesForNode returns the instances of a node that hold what
// they reserve: every instance that is not pending and not final.
func (q *Queries) ListPlacedInstancesForNode(ctx context.Context, nodeID uint64) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.node_id = ? AND e.state != 2 AND e.state != ?`, nodeID,
		int64(apigen.InstanceTarget_INSTANCE_TARGET_PENDING))
}

// ListPendingDeploymentIDsForNode returns the deployments that hold a pending
// instance on a node.
func (q *Queries) ListPendingDeploymentIDsForNode(ctx context.Context, nodeID uint64) ([]uint64, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT DISTINCT deployment_id FROM scheduled_instances WHERE node_id = ? AND state != 2 AND state = ? ORDER BY deployment_id`,
		nodeID, int64(apigen.InstanceTarget_INSTANCE_TARGET_PENDING))
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var ids []uint64
	for rows.Next() {
		var id uint64
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		ids = append(ids, id)
	}
	return ids, rows.Err()
}

func (q *Queries) ListDrainingDeploymentIDs(ctx context.Context) ([]uint64, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT DISTINCT deployment_id FROM scheduled_instances WHERE state = ? ORDER BY deployment_id`,
		int64(apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING))
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var ids []uint64
	for rows.Next() {
		var id uint64
		if err := rows.Scan(&id); err != nil {
			return nil, err
		}
		ids = append(ids, id)
	}
	return ids, rows.Err()
}

const pinnedDeploymentVersionJoin = ` JOIN deployment_versions v ON v.deployment_id = e.deployment_id AND v.version = e.deployment_version`

func scanInstanceState(row scanner) (*apigen.InstanceState, error) {
	var event InstanceEvent
	var status instanceStatusRow
	var version deploymentVersionScan
	if err := scanInstanceEventInto(&event, append(status.fields(), version.fields()...), row); err != nil {
		return nil, err
	}
	cfg, err := version.record()
	if err != nil {
		return nil, err
	}
	state := &apigen.InstanceState{Instance: event.Value, Config: *cfg}
	if st := status.toStatus(); st != nil {
		state.Status = apigen.Some(*st)
	}
	return state, nil
}

func (q *Queries) queryInstanceStates(ctx context.Context, where string, args ...any) ([]apigen.InstanceState, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+instanceColumns+`, `+instanceStatusColumnsS+`, `+deploymentVersionColumns+` FROM scheduled_instances e`+
		pinnedDeploymentVersionJoin+latestInstanceStatusJoin+` `+where+` ORDER BY e.id`, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var states []apigen.InstanceState
	for rows.Next() {
		state, err := scanInstanceState(rows)
		if err != nil {
			return nil, err
		}
		states = append(states, *state)
	}
	return states, rows.Err()
}

func (q *Queries) GetInstanceState(ctx context.Context, id uint64) (*apigen.InstanceState, error) {
	states, err := q.queryInstanceStates(ctx, `WHERE e.id = ?`, id)
	if err != nil {
		return nil, err
	}
	if len(states) == 0 {
		return nil, sql.ErrNoRows
	}
	return &states[0], nil
}

func (q *Queries) ListLiveInstanceStates(ctx context.Context) ([]apigen.InstanceState, error) {
	return q.queryInstanceStates(ctx, `WHERE e.state != ?`, int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED))
}

func (q *Queries) reduceInstance(ctx context.Context, md *apigen.WriteMetadata, id uint64, inst *apigen.Instance) error {
	if inst == nil {
		return fmt.Errorf("payload has no instance")
	}
	return q.exec(ctx, `INSERT INTO scheduled_instances (id, deployment_id, deployment_version, node_id, instance_ordinal, state, pending_resource, metadata)
VALUES (?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET deployment_id = excluded.deployment_id, deployment_version = excluded.deployment_version,
  node_id = excluded.node_id, instance_ordinal = excluded.instance_ordinal, state = excluded.state,
  pending_resource = excluded.pending_resource, metadata = excluded.metadata`,
		id, inst.Deployment.DeploymentID, inst.Deployment.Version, inst.NodeID, int64(inst.InstanceOrdinal), int64(inst.State),
		int64(inst.PendingResource), metadataBlob(md))
}

func (q *Queries) deleteInstanceRow(ctx context.Context, id uint64) error {
	return q.exec(ctx, `DELETE FROM scheduled_instances WHERE id = ?`, id)
}

func (q *Queries) instanceDeploymentID(ctx context.Context, id uint64) (uint64, bool, error) {
	var deployment uint64
	err := q.db.QueryRowContext(ctx, `SELECT deployment_id FROM scheduled_instances WHERE id = ?`, id).Scan(&deployment)
	if err == sql.ErrNoRows {
		return 0, false, nil
	}
	return deployment, err == nil, err
}
