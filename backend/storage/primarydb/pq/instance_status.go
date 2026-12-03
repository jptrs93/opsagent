package pq

import (
	"context"
	"database/sql"
	"encoding/json"
	"fmt"
	"log/slog"
	"sort"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
)

const instanceStatusColumnsS = `s.scheduled_instance_id, s.updated_at,
 s.preparer_artifact, s.preparer_inputs_status, s.preparer_image_status,
 s.runner_pid, s.runner_artifact, s.runner_status, s.runner_num_restarts, s.runner_last_restart_at, s.runner_extra_blob, s.runner_exit_code,
 s.runner_crash_reason`

type instanceStatusRow struct {
	instanceID           sql.NullInt64
	updatedAt            sql.NullInt64
	preparerArtifact     sql.NullString
	preparerInputsStatus sql.NullInt64
	preparerImageStatus  sql.NullInt64
	runnerPid            sql.NullInt64
	runnerArtifact       sql.NullString
	runnerStatus         sql.NullInt64
	runnerNumRestarts    sql.NullInt64
	runnerLastRestartAt  sql.NullInt64
	runnerExtraBlob      []byte
	runnerExitCode       sql.NullInt64
	runnerCrashReason    sql.NullInt64
}

func (r *instanceStatusRow) fields() []any {
	return []any{&r.instanceID, &r.updatedAt,
		&r.preparerArtifact, &r.preparerInputsStatus, &r.preparerImageStatus,
		&r.runnerPid, &r.runnerArtifact, &r.runnerStatus, &r.runnerNumRestarts, &r.runnerLastRestartAt, &r.runnerExtraBlob, &r.runnerExitCode,
		&r.runnerCrashReason}
}

func (r *instanceStatusRow) toStatus() *apigen.InstanceStatus {
	if !r.instanceID.Valid {
		return nil
	}
	st := &apigen.InstanceStatus{
		UpdatedAt:  nanosToClock(r.updatedAt.Int64),
		InstanceID: uint64(r.instanceID.Int64),
	}
	// preparer_artifact is the presence guard: it is written, empty or not, for
	// every recorded preparer status, and unlike the stage columns it is nullable.
	if r.preparerArtifact.Valid {
		p := apigen.PreparerStatus{
			Artifact: r.preparerArtifact.String,
			Inputs:   apigen.InputsStatus(r.preparerInputsStatus.Int64),
		}
		if r.preparerImageStatus.Int64 != 0 {
			p.Image = apigen.Some(apigen.ImageStatus(r.preparerImageStatus.Int64))
		}
		st.Preparer = apigen.Some(p)
	}
	if r.runnerStatus.Valid {
		run := apigen.RunnerStatus{
			RunningArtifact:  r.runnerArtifact.String,
			Status:           apigen.RunningStatus(r.runnerStatus.Int64),
			NumberOfRestarts: uint32(r.runnerNumRestarts.Int64),
			CrashReason:      apigen.CrashReason(r.runnerCrashReason.Int64),
		}
		if r.runnerPid.Valid {
			run.RunningPid = apigen.Some(uint32(r.runnerPid.Int64))
		}
		if r.runnerLastRestartAt.Valid {
			run.LastRestartAt = apigen.Some(time.UnixMilli(r.runnerLastRestartAt.Int64))
		}
		if r.runnerExitCode.Valid {
			run.ExitCode = apigen.Some(int32(r.runnerExitCode.Int64))
		}
		if len(r.runnerExtraBlob) > 0 {
			var diagnostics []string
			if err := json.Unmarshal(r.runnerExtraBlob, &diagnostics); err != nil {
				slog.WarnContext(logu.AddTag(context.Background(), "Store"), "decoding runner status extra blob",
					"instance_id", st.InstanceID, "err", err)
			} else {
				run.NetworkDiagnostics = diagnostics
			}
		}
		st.Runner = apigen.Some(run)
	}
	return st
}

type instanceStatusEnvelope struct {
	Meta   apigen.WriteMetadata
	Status *apigen.InstanceStatus
}

func (q *Queries) listInstanceStatusRows(ctx context.Context) ([]instanceStatusEnvelope, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+instanceStatusColumnsS+`, s.metadata FROM scheduled_instance_status s ORDER BY s.scheduled_instance_id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []instanceStatusEnvelope
	for rows.Next() {
		var r instanceStatusRow
		var md apigen.WriteMetadata
		if err := rows.Scan(append(r.fields(), metadataInto(&md))...); err != nil {
			return nil, err
		}
		out = append(out, instanceStatusEnvelope{Meta: md, Status: r.toStatus()})
	}
	return out, rows.Err()
}

func (q *Queries) GetLatestInstanceStatus(ctx context.Context, id uint64) (*apigen.InstanceStatus, error) {
	var r instanceStatusRow
	if err := q.db.QueryRowContext(ctx, `SELECT `+instanceStatusColumnsS+` FROM scheduled_instance_status s WHERE s.scheduled_instance_id = ?`, id).Scan(r.fields()...); err != nil {
		return nil, err
	}
	return r.toStatus(), nil
}

func (q *Queries) ListLatestInstanceStatuses(ctx context.Context) ([]*apigen.InstanceStatus, error) {
	rows, err := q.listInstanceStatusRows(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]*apigen.InstanceStatus, 0, len(rows))
	for _, r := range rows {
		out = append(out, r.Status)
	}
	return out, nil
}

// ListInstanceStatusHistorySince is an instance's observed history
// after since, oldest first, read from the write log.
func (q *Queries) ListInstanceStatusHistorySince(ctx context.Context, id uint64, since time.Time) ([]*apigen.InstanceStatus, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT payload FROM reported_write_event_mutations WHERE entity_type = ? AND entity_id = ? AND kind != ? ORDER BY write_seq, idx`,
		int64(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS), id, int64(Delete))
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*apigen.InstanceStatus
	for rows.Next() {
		var payload []byte
		if err := rows.Scan(&payload); err != nil {
			return nil, err
		}
		entity, err := apigen.DecodeCoreEntity(payload)
		if err != nil || entity.Value.InstanceStatus == nil {
			return nil, fmt.Errorf("instance %d status: %v", id, err)
		}
		if st := entity.Value.InstanceStatus; st.UpdatedAt.Value.After(since) {
			st.InstanceID = id
			out = append(out, st)
		}
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	sort.SliceStable(out, func(i, j int) bool { return out[i].UpdatedAt.Value.Before(out[j].UpdatedAt.Value) })
	return out, nil
}

// ListInstanceStatusHistoryForDeployment is the observed history of
// every instance a deployment ever had, oldest first, read from the write
// log: the instance ids come from the instance creates, the statuses from
// each instance's own log entries.
func (q *Queries) ListInstanceStatusHistoryForDeployment(ctx context.Context, deploymentID uint64) ([]*apigen.InstanceStatus, error) {
	instances, err := q.ListLoggedInstancesForDeployment(ctx, deploymentID)
	if err != nil {
		return nil, err
	}
	return q.ListInstanceStatusHistoryForInstances(ctx, instances)
}

func (q *Queries) ListInstanceStatusHistoryForInstances(ctx context.Context, instances []apigen.Instance) ([]*apigen.InstanceStatus, error) {
	var out []*apigen.InstanceStatus
	for i := range instances {
		history, err := q.ListInstanceStatusHistorySince(ctx, instances[i].ID, time.Time{})
		if err != nil {
			return nil, err
		}
		out = append(out, history...)
	}
	sort.SliceStable(out, func(i, j int) bool { return out[i].UpdatedAt.Value.Before(out[j].UpdatedAt.Value) })
	return out, nil
}

func runnerStatusExtraBlob(r apigen.RunnerStatus) []byte {
	if len(r.NetworkDiagnostics) == 0 {
		return []byte{}
	}
	b, _ := json.Marshal(r.NetworkDiagnostics)
	return b
}

func nullInt(v int64, valid bool) sql.NullInt64 {
	return sql.NullInt64{Int64: v, Valid: valid}
}

// reduceInstanceStatus keeps the report with the greater clock: a
// report older than the row's is the stale half of a merge and is dropped,
// and its meta is the row's.
func (q *Queries) reduceInstanceStatus(ctx context.Context, md *apigen.WriteMetadata, id uint64, st *apigen.InstanceStatus) error {
	if st == nil {
		return fmt.Errorf("payload has no status")
	}
	var runnerPid, runnerStatus, runnerNumRestarts, runnerLastRestartAt, runnerExitCode sql.NullInt64
	var preparerArtifact, runnerArtifact sql.NullString
	var preparerInputs, preparerImage, runnerCrashReason int64
	extra := []byte{}
	if st.Preparer.Present {
		p := st.Preparer.Value
		preparerArtifact = sql.NullString{String: p.Artifact, Valid: true}
		preparerInputs = int64(p.Inputs)
		preparerImage = int64(p.Image.Value)
	}
	if st.Runner.Present {
		r := st.Runner.Value
		runnerPid = nullInt(int64(r.RunningPid.Value), r.RunningPid.Present)
		runnerArtifact = sql.NullString{String: r.RunningArtifact, Valid: true}
		runnerStatus = nullInt(int64(r.Status), true)
		runnerNumRestarts = nullInt(int64(r.NumberOfRestarts), true)
		runnerLastRestartAt = nullInt(timeToMillis(r.LastRestartAt), r.LastRestartAt.Present)
		runnerExitCode = nullInt(int64(r.ExitCode.Value), r.ExitCode.Present)
		runnerCrashReason = int64(r.CrashReason)
		extra = runnerStatusExtraBlob(r)
	}
	return q.reduceStatus(ctx, md, apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, id, `INSERT INTO scheduled_instance_status (
 scheduled_instance_id, updated_at,
 preparer_artifact, preparer_inputs_status, preparer_image_status,
 runner_pid, runner_artifact, runner_status, runner_num_restarts, runner_last_restart_at, runner_extra_blob, runner_exit_code,
 runner_crash_reason, metadata
 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
 ON CONFLICT (scheduled_instance_id) DO UPDATE SET
 updated_at = excluded.updated_at,
 preparer_artifact = excluded.preparer_artifact,
 preparer_inputs_status = excluded.preparer_inputs_status, preparer_image_status = excluded.preparer_image_status,
 runner_pid = excluded.runner_pid, runner_artifact = excluded.runner_artifact,
 runner_status = excluded.runner_status, runner_num_restarts = excluded.runner_num_restarts, runner_last_restart_at = excluded.runner_last_restart_at,
 runner_extra_blob = excluded.runner_extra_blob, runner_exit_code = excluded.runner_exit_code,
 runner_crash_reason = excluded.runner_crash_reason,
 metadata = excluded.metadata
 WHERE excluded.updated_at >= scheduled_instance_status.updated_at`,
		id, clockToNanos(st.UpdatedAt),
		preparerArtifact, preparerInputs, preparerImage,
		runnerPid, runnerArtifact, runnerStatus, runnerNumRestarts, runnerLastRestartAt, extra, runnerExitCode,
		runnerCrashReason, metadataBlob(md))
}

func (q *Queries) deleteInstanceStatusRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM scheduled_instance_status WHERE scheduled_instance_id = ?`, id)
	return err
}

// CanonicalInstanceStatus is the status as its row reads back:
// restart times at millisecond precision and an empty diagnostics list as
// nil. A published report equals its materialised row.
func CanonicalInstanceStatus(st *apigen.InstanceStatus) *apigen.InstanceStatus {
	out := *st
	if out.Runner.Present {
		r := out.Runner.Value
		if r.LastRestartAt.Present {
			r.LastRestartAt = apigen.Some(time.UnixMilli(r.LastRestartAt.Value.UnixMilli()))
		}
		if len(r.NetworkDiagnostics) == 0 {
			r.NetworkDiagnostics = nil
		}
		out.Runner = apigen.Some(r)
	} else {
		out.Runner = apigen.Maybe[apigen.RunnerStatus]{}
	}
	if !out.Preparer.Present {
		out.Preparer = apigen.Maybe[apigen.PreparerStatus]{}
	}
	return &out
}

// ListInstanceStatusesOfDeployment returns the latest status of each
// retained instance of a deployment, in instance order.
func (q *Queries) ListInstanceStatusesOfDeployment(ctx context.Context, deploymentID uint64) ([]*apigen.InstanceStatus, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+instanceStatusColumnsS+` FROM scheduled_instance_status s
JOIN scheduled_instances e ON e.id = s.scheduled_instance_id WHERE e.deployment_id = ? ORDER BY s.scheduled_instance_id`, deploymentID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*apigen.InstanceStatus
	for rows.Next() {
		var r instanceStatusRow
		if err := rows.Scan(r.fields()...); err != nil {
			return nil, err
		}
		out = append(out, r.toStatus())
	}
	return out, rows.Err()
}
