package pq

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const instanceColumns = `e.id, e.deployment_id, e.deployment_version, e.node_id, e.instance_ordinal, e.state, e.created_time, e.seq, e.event_time, e.author`

const latestInstanceStatusJoin = ` LEFT JOIN scheduled_instance_status s ON s.scheduled_instance_id = e.id`

func scanInstanceEventInto(event *InstanceEvent, extra []any, row scanner) error {
	var state int64
	dest := []any{&event.InstanceID, &event.Value.Deployment.DeploymentID, &event.Value.Deployment.Version,
		&event.Value.NodeID, &event.Value.InstanceOrdinal, &state, &event.CreatedTime, &event.Seq, &event.EventTime, &event.Author}
	if err := row.Scan(append(dest, extra...)...); err != nil {
		return err
	}
	event.Value.ID = event.InstanceID
	event.Value.State = apigen.InstanceTarget(state)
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

// GetInstance returns a retained instance, or sql.ErrNoRows once
// retention pruned it.
func (q *Queries) GetInstance(ctx context.Context, id uint64) (*InstanceEvent, error) {
	return scanInstanceEvent(q.db.QueryRowContext(ctx, `SELECT `+instanceColumns+` FROM scheduled_instances e WHERE e.id = ?`, id))
}

// ListRetainedInstances returns every retained instance: the
// non-final ones plus the newest final per ordinal of a live deployment.
func (q *Queries) ListRetainedInstances(ctx context.Context) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, ``)
}

func (q *Queries) ListNonFinalInstances(ctx context.Context) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.state != ?`, int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED))
}

func (q *Queries) ListNonFinalInstancesForDeployment(ctx context.Context, deploymentID uint64) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.deployment_id = ? AND e.state != ?`, deploymentID, int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED))
}

func (q *Queries) ListRetainedInstancesForNode(ctx context.Context, nodeID uint64) ([]*InstanceEvent, error) {
	return q.queryInstanceEvents(ctx, `WHERE e.node_id = ?`, nodeID)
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
	var version deploymentVersionRow
	if err := scanInstanceEventInto(&event, append(status.fields(), version.fields()...), row); err != nil {
		return nil, err
	}
	cfg, err := version.toRecord()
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

// PrunedInstanceState is the state of an instance that the commit
// u finalized and retention pruned in the same commit, so its rows are gone
// by the time subscribers read it: the instance comes from u's own payload,
// the pinned version from the tables while another instance still pins it
// and from the write log otherwise, and the status from u or the log. It
// returns nil when u carries no instance payload for id, which is a late
// status report for an instance pruned earlier.
func (q *Queries) PrunedInstanceState(ctx context.Context, u *apigen.CoreWriteUpdate, id uint64) (*apigen.InstanceState, error) {
	var inst *apigen.Instance
	var status *apigen.InstanceStatus
	for i := range u.Mutations {
		m := &u.Mutations[i]
		if m.EntityID() != id || m.Entity() == nil {
			continue
		}
		switch m.Type() {
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE:
			inst = m.Entity().Value.Instance
		case apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS:
			status = m.Entity().Value.InstanceStatus
		}
	}
	if inst == nil {
		return nil, nil
	}
	cfg, err := q.GetDeploymentVersion(ctx, inst.Deployment.DeploymentID, inst.Deployment.Version)
	if errors.Is(err, sql.ErrNoRows) {
		cfg, err = q.GetLoggedDeploymentVersion(ctx, inst.Deployment.DeploymentID, inst.Deployment.Version)
	}
	if err != nil {
		return nil, err
	}
	if status == nil {
		latest, err := q.LatestMutation(ctx, apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, id)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return nil, err
		}
		if latest != nil && latest.Entity() != nil {
			status = latest.Entity().Value.InstanceStatus
		}
	}
	value := *inst
	value.ID = id
	state := &apigen.InstanceState{Instance: value, Config: *cfg}
	if status != nil {
		state.Status = apigen.Some(*status)
	}
	return state, nil
}

func (q *Queries) GetLoggedInstance(ctx context.Context, id uint64) (*apigen.Instance, error) {
	var payload []byte
	if err := q.db.QueryRowContext(ctx, `SELECT payload FROM write_event_mutations WHERE entity_type = ? AND entity_id = ? AND op != ? ORDER BY seq DESC, idx DESC LIMIT 1`,
		int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE), id, int64(apigen.AuthzVerb_AUTHZ_VERB_DELETE)).Scan(&payload); err != nil {
		return nil, err
	}
	entity, err := apigen.DecodeCoreEntity(payload)
	if err != nil || entity.Value.Instance == nil {
		return nil, fmt.Errorf("instance %d: %v", id, err)
	}
	inst := entity.Value.Instance
	inst.ID = id
	return inst, nil
}

func (q *Queries) ListLoggedInstancesForDeployment(ctx context.Context, deploymentID uint64) ([]apigen.Instance, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT entity_id, payload FROM write_event_mutations WHERE entity_type = ? AND op = ? ORDER BY entity_id`,
		int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE), int64(apigen.AuthzVerb_AUTHZ_VERB_CREATE))
	if err != nil {
		return nil, err
	}
	var ids []uint64
	for rows.Next() {
		var id uint64
		var payload []byte
		if err := rows.Scan(&id, &payload); err != nil {
			rows.Close()
			return nil, err
		}
		entity, err := apigen.DecodeCoreEntity(payload)
		if err != nil {
			rows.Close()
			return nil, err
		}
		if inst := entity.Value.Instance; inst != nil && inst.Deployment.DeploymentID == deploymentID {
			ids = append(ids, id)
		}
	}
	rows.Close()
	if err := rows.Err(); err != nil {
		return nil, err
	}
	out := make([]apigen.Instance, 0, len(ids))
	for _, id := range ids {
		inst, err := q.GetLoggedInstance(ctx, id)
		if err != nil {
			return nil, err
		}
		out = append(out, *inst)
	}
	return out, nil
}

func (q *Queries) ListLiveInstanceStates(ctx context.Context) ([]apigen.InstanceState, error) {
	return q.queryInstanceStates(ctx, `WHERE e.state != ?`, int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED))
}

// NewInstanceEvent is the create of an instance whose id the caller
// allocated; its created time is the commit's. Nothing is written.
func NewInstanceEvent(seq int64, inst *apigen.Instance, state apigen.InstanceTarget, at time.Time) *InstanceEvent {
	eventTime := at.UnixMilli()
	value := *inst
	value.State = state
	return &InstanceEvent{InstanceID: inst.ID, Seq: seq, CreatedTime: eventTime, EventTime: eventTime, Value: value}
}

// InstanceTransition is the instance after a state change, under
// the commit's seq and time. Nothing is written.
func InstanceTransition(seq int64, current *InstanceEvent, state apigen.InstanceTarget, at time.Time) *InstanceEvent {
	next := *current
	next.Seq, next.EventTime, next.Author = seq, at.UnixMilli(), 0
	next.Value.State = state
	return &next
}

func (q *Queries) reduceInstance(ctx context.Context, env rowEnvelope, meta *apigen.EntityMeta, id uint64, inst *apigen.Instance) error {
	if inst == nil {
		return fmt.Errorf("payload has no instance")
	}
	return q.upsert(ctx, meta, `INSERT INTO scheduled_instances (id, deployment_id, deployment_version, node_id, instance_ordinal, state, created_time, seq, event_time, author)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET deployment_id = excluded.deployment_id, deployment_version = excluded.deployment_version,
  node_id = excluded.node_id, instance_ordinal = excluded.instance_ordinal, state = excluded.state,
  seq = excluded.seq, event_time = excluded.event_time, author = excluded.author
RETURNING created_time`,
		id, inst.Deployment.DeploymentID, inst.Deployment.Version, inst.NodeID, int64(inst.InstanceOrdinal), int64(inst.State),
		env.EventTime, env.Seq, env.EventTime, env.Author)
}

func (q *Queries) deleteInstanceRows(ctx context.Context, id uint64) error {
	if err := q.deleteInstanceStatusRow(ctx, id); err != nil {
		return err
	}
	_, err := q.db.ExecContext(ctx, `DELETE FROM scheduled_instances WHERE id = ?`, id)
	return err
}

func (q *Queries) instanceDeploymentID(ctx context.Context, id uint64) (uint64, bool, error) {
	var deployment uint64
	err := q.db.QueryRowContext(ctx, `SELECT deployment_id FROM scheduled_instances WHERE id = ?`, id).Scan(&deployment)
	if err == sql.ErrNoRows {
		return 0, false, nil
	}
	return deployment, err == nil, err
}
