package pq

import (
	"context"
	"database/sql"
	"encoding/json"
	"fmt"
	"log/slog"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
)

const instanceStatusColumnsS = `s.scheduled_instance_id, s.updated_at,
 s.preparer_artifact, s.preparer_inputs_status, s.preparer_image_status,
 s.runner_pid, s.runner_artifact, s.runner_status, s.runner_num_restarts, s.runner_last_restart_at, s.runner_extra_blob, s.runner_exit_code,
 s.runner_crash_reason, s.runner_devices`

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
	runnerDevices        sql.NullString
}

func (r *instanceStatusRow) fields() []any {
	return []any{&r.instanceID, &r.updatedAt,
		&r.preparerArtifact, &r.preparerInputsStatus, &r.preparerImageStatus,
		&r.runnerPid, &r.runnerArtifact, &r.runnerStatus, &r.runnerNumRestarts, &r.runnerLastRestartAt, &r.runnerExtraBlob, &r.runnerExitCode,
		&r.runnerCrashReason, &r.runnerDevices}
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
		if r.runnerDevices.String != "" {
			if err := json.Unmarshal([]byte(r.runnerDevices.String), &run.Devices); err != nil {
				slog.WarnContext(logu.AddTag(context.Background(), "Store"), "decoding runner status devices",
					"instance_id", st.InstanceID, "err", err)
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

func (q *Queries) listInstanceStatusRows(ctx context.Context, view bool) ([]instanceStatusEnvelope, error) {
	where := ``
	if view {
		where = ` WHERE s.scheduled_instance_id IN (SELECT id FROM scheduled_instances WHERE in_view = 1)`
	}
	rows, err := q.db.QueryContext(ctx, `SELECT `+instanceStatusColumnsS+`, s.metadata FROM scheduled_instance_status s`+where+` ORDER BY s.scheduled_instance_id`)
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

// LiveInstanceStatusVersions is the version of the latest status of each
// instance that is not final and has a status.
func (q *Queries) LiveInstanceStatusVersions(ctx context.Context) (map[uint64]uint32, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT s.scheduled_instance_id, s.metadata FROM scheduled_instance_status s
JOIN scheduled_instances e ON e.id = s.scheduled_instance_id WHERE e.state != ?`, int64(apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED))
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[uint64]uint32{}
	for rows.Next() {
		var id uint64
		var md apigen.WriteMetadata
		if err := rows.Scan(&id, metadataInto(&md)); err != nil {
			return nil, err
		}
		out[id] = md.Authorship.Version
	}
	return out, rows.Err()
}

func (q *Queries) ListLatestInstanceStatuses(ctx context.Context) ([]*apigen.InstanceStatus, error) {
	rows, err := q.listInstanceStatusRows(ctx, false)
	if err != nil {
		return nil, err
	}
	out := make([]*apigen.InstanceStatus, 0, len(rows))
	for _, r := range rows {
		out = append(out, r.Status)
	}
	return out, nil
}

const instanceStatusHistoryFields = `updated_at,
 preparer_artifact, preparer_inputs_status, preparer_image_status,
 runner_pid, runner_artifact, runner_status, runner_num_restarts, runner_last_restart_at, runner_extra_blob, runner_exit_code,
 runner_crash_reason, runner_devices, metadata`

const appendInstanceStatusHistory = `INSERT INTO scheduled_instance_status_history (scheduled_instance_id, n, ` + instanceStatusHistoryFields + `)
SELECT scheduled_instance_id, ?,
 ` + instanceStatusHistoryFields + ` FROM scheduled_instance_status WHERE scheduled_instance_id = ?`

func (q *Queries) queryInstanceStatusHistory(ctx context.Context, where string, args ...any) ([]*apigen.InstanceStatus, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+instanceStatusColumnsS+` FROM scheduled_instance_status_history s `+where, args...)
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

// ListInstanceStatusHistorySince is every status an instance had after
// since, oldest first.
func (q *Queries) ListInstanceStatusHistorySince(ctx context.Context, id uint64, since time.Time) ([]*apigen.InstanceStatus, error) {
	return q.queryInstanceStatusHistory(ctx, `WHERE s.scheduled_instance_id = ? AND s.updated_at > ? ORDER BY s.n`, id, clockToNanos(apigen.TimeOf(since)))
}

// ListInstanceStatusHistoryOfDeployment is every status of every instance a
// deployment ever had, oldest first.
func (q *Queries) ListInstanceStatusHistoryOfDeployment(ctx context.Context, deploymentID uint64) ([]*apigen.InstanceStatus, error) {
	return q.queryInstanceStatusHistory(ctx, `JOIN scheduled_instances e ON e.id = s.scheduled_instance_id WHERE e.deployment_id = ? ORDER BY s.updated_at, s.scheduled_instance_id, s.n`, deploymentID)
}

// CountInstanceStatusHistory is the number of statuses an instance had.
func (q *Queries) CountInstanceStatusHistory(ctx context.Context, id uint64) (uint64, error) {
	var n uint64
	err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM scheduled_instance_status_history WHERE scheduled_instance_id = ?`, id).Scan(&n)
	return n, err
}

func runnerStatusExtraBlob(r apigen.RunnerStatus) []byte {
	if len(r.NetworkDiagnostics) == 0 {
		return []byte{}
	}
	b, _ := json.Marshal(r.NetworkDiagnostics)
	return b
}

func runnerStatusDevices(r apigen.RunnerStatus) string {
	if len(r.Devices) == 0 {
		return ""
	}
	b, _ := json.Marshal(r.Devices)
	return string(b)
}

func nullInt(v int64, valid bool) sql.NullInt64 {
	return sql.NullInt64{Int64: v, Valid: valid}
}

// reduceInstanceStatus makes a status the latest of its instance and the
// next entry of its history.
func (q *Queries) reduceInstanceStatus(ctx context.Context, md *apigen.WriteMetadata, id uint64, st *apigen.InstanceStatus) error {
	if st == nil {
		return fmt.Errorf("payload has no status")
	}
	var runnerPid, runnerStatus, runnerNumRestarts, runnerLastRestartAt, runnerExitCode sql.NullInt64
	var preparerArtifact, runnerArtifact sql.NullString
	var preparerInputs, preparerImage, runnerCrashReason int64
	extra := []byte{}
	devices := ""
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
		devices = runnerStatusDevices(r)
	}
	return q.reduceStatus(ctx, md, id, appendInstanceStatusHistory, `INSERT INTO scheduled_instance_status (
 scheduled_instance_id, updated_at,
 preparer_artifact, preparer_inputs_status, preparer_image_status,
 runner_pid, runner_artifact, runner_status, runner_num_restarts, runner_last_restart_at, runner_extra_blob, runner_exit_code,
 runner_crash_reason, runner_devices, metadata
 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
 ON CONFLICT (scheduled_instance_id) DO UPDATE SET
 updated_at = excluded.updated_at,
 preparer_artifact = excluded.preparer_artifact,
 preparer_inputs_status = excluded.preparer_inputs_status, preparer_image_status = excluded.preparer_image_status,
 runner_pid = excluded.runner_pid, runner_artifact = excluded.runner_artifact,
 runner_status = excluded.runner_status, runner_num_restarts = excluded.runner_num_restarts, runner_last_restart_at = excluded.runner_last_restart_at,
 runner_extra_blob = excluded.runner_extra_blob, runner_exit_code = excluded.runner_exit_code,
 runner_crash_reason = excluded.runner_crash_reason, runner_devices = excluded.runner_devices,
 metadata = excluded.metadata`,
		id, clockToNanos(st.UpdatedAt),
		preparerArtifact, preparerInputs, preparerImage,
		runnerPid, runnerArtifact, runnerStatus, runnerNumRestarts, runnerLastRestartAt, extra, runnerExitCode,
		runnerCrashReason, devices, metadataBlob(md))
}

func (q *Queries) deleteInstanceStatusRow(ctx context.Context, id uint64) error {
	if err := q.exec(ctx, `DELETE FROM scheduled_instance_status_history WHERE scheduled_instance_id = ?`, id); err != nil {
		return err
	}
	return q.exec(ctx, `DELETE FROM scheduled_instance_status WHERE scheduled_instance_id = ?`, id)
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
		if len(r.Devices) == 0 {
			r.Devices = nil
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

// listViewInstanceStatusRowsOf returns the latest status of each instance of
// a deployment that is in the view state, in instance order.
func (q *Queries) listViewInstanceStatusRowsOf(ctx context.Context, deploymentID uint64) ([]instanceStatusEnvelope, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+instanceStatusColumnsS+`, s.metadata FROM scheduled_instance_status s
JOIN scheduled_instances e ON e.id = s.scheduled_instance_id WHERE e.deployment_id = ? AND e.in_view = 1 ORDER BY s.scheduled_instance_id`, deploymentID)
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
