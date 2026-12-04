package pq

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const nodeStatusColumns = `node_id, updated_at, is_connected, last_connected_at, opendeploy_version, remote_address, runtime_versions`

type nodeStatusEnvelope struct {
	Meta   apigen.WriteMetadata
	Status *apigen.NodeStatus
}

func scanNodeStatusInto(st *apigen.NodeStatus, extra []any, row scanner) error {
	var updatedAt, connected, connectedAt int64
	dest := []any{&st.NodeID, &updatedAt, &connected, &connectedAt, &st.OpendeployVersion, &st.RemoteAddress, &st.RuntimeVersions}
	if err := row.Scan(append(dest, extra...)...); err != nil {
		return err
	}
	st.UpdatedAt = nanosToClock(updatedAt)
	st.IsConnected = connected != 0
	st.LastConnectedAt = millisToTime(connectedAt)
	return nil
}

func (q *Queries) GetLatestNodeStatus(ctx context.Context, nodeID uint64) (*apigen.NodeStatus, error) {
	var st apigen.NodeStatus
	if err := scanNodeStatusInto(&st, nil, q.db.QueryRowContext(ctx, `SELECT `+nodeStatusColumns+` FROM node_status WHERE node_id = ?`, nodeID)); err != nil {
		return nil, err
	}
	return &st, nil
}

func (q *Queries) listNodeStatusRows(ctx context.Context) ([]nodeStatusEnvelope, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+nodeStatusColumns+`, metadata FROM node_status ORDER BY node_id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []nodeStatusEnvelope
	for rows.Next() {
		var st apigen.NodeStatus
		var md apigen.WriteMetadata
		if err := scanNodeStatusInto(&st, []any{metadataInto(&md)}, rows); err != nil {
			return nil, err
		}
		out = append(out, nodeStatusEnvelope{Meta: md, Status: &st})
	}
	return out, rows.Err()
}

func (q *Queries) ListLatestNodeStatuses(ctx context.Context) ([]*apigen.NodeStatus, error) {
	rows, err := q.listNodeStatusRows(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]*apigen.NodeStatus, 0, len(rows))
	for _, r := range rows {
		out = append(out, r.Status)
	}
	return out, nil
}

const nodeStatusHistoryFields = `updated_at, is_connected, last_connected_at, opendeploy_version, remote_address, runtime_versions, metadata`

const appendNodeStatusHistory = `INSERT INTO node_status_history (node_id, n, ` + nodeStatusHistoryFields + `)
SELECT node_id, ?,
 ` + nodeStatusHistoryFields + ` FROM node_status WHERE node_id = ?`

// CountNodeStatusHistory is the number of statuses a node had.
func (q *Queries) CountNodeStatusHistory(ctx context.Context, nodeID uint64) (uint64, error) {
	var n uint64
	err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM node_status_history WHERE node_id = ?`, nodeID).Scan(&n)
	return n, err
}

// ListNodeStatusHistorySince is every status a node had after since, oldest
// first.
func (q *Queries) ListNodeStatusHistorySince(ctx context.Context, nodeID uint64, since time.Time) ([]*apigen.NodeStatus, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+nodeStatusColumns+` FROM node_status_history WHERE node_id = ? AND updated_at > ? ORDER BY n`, nodeID, clockToNanos(apigen.TimeOf(since)))
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*apigen.NodeStatus
	for rows.Next() {
		var st apigen.NodeStatus
		if err := scanNodeStatusInto(&st, nil, rows); err != nil {
			return nil, err
		}
		out = append(out, &st)
	}
	return out, rows.Err()
}

func (q *Queries) latestNodeStatusOrEmpty(ctx context.Context, nodeID uint64) (*apigen.NodeStatus, error) {
	st, err := q.GetLatestNodeStatus(ctx, nodeID)
	if errors.Is(err, sql.ErrNoRows) {
		return &apigen.NodeStatus{NodeID: nodeID}, nil
	}
	return st, err
}

// NodeConnectionStatus is the node's status after a connect or disconnect,
// its clock advanced past the stored one. Nothing is written.
func (q *Queries) NodeConnectionStatus(ctx context.Context, identifier string, connected bool, connectedAt time.Time) (*apigen.NodeStatus, error) {
	nodeID, err := q.GetNodeIDByIdentifier(ctx, identifier)
	if err != nil {
		return nil, err
	}
	st, err := q.latestNodeStatusOrEmpty(ctx, nodeID)
	if err != nil {
		return nil, err
	}
	st.BumpUpdatedAt()
	st.IsConnected = connected
	if connected {
		st.LastConnectedAt = apigen.TimeOf(connectedAt)
	}
	return st, nil
}

// NodeObservedMetaStatus is the node's status after a hello: connected now,
// with the version and address it reported. Nothing is written.
func (q *Queries) NodeObservedMetaStatus(ctx context.Context, nodeID uint64, connectedAt time.Time, opendeployVersion, remoteAddress string) (*apigen.NodeStatus, error) {
	previous, err := q.latestNodeStatusOrEmpty(ctx, nodeID)
	if err != nil {
		return nil, err
	}
	st := &apigen.NodeStatus{NodeID: nodeID, UpdatedAt: previous.UpdatedAt, LastConnectedAt: apigen.TimeOf(connectedAt), IsConnected: true, OpendeployVersion: opendeployVersion, RemoteAddress: remoteAddress, RuntimeVersions: previous.RuntimeVersions}
	st.BumpUpdatedAt()
	return st, nil
}

// reduceNodeStatus makes a status the latest of its node and the next entry
// of its history.
func (q *Queries) reduceNodeStatus(ctx context.Context, md *apigen.WriteMetadata, id uint64, st *apigen.NodeStatus) error {
	if st == nil {
		return fmt.Errorf("payload has no status")
	}
	return q.reduceStatus(ctx, md, id, appendNodeStatusHistory, `INSERT INTO node_status (node_id, updated_at, is_connected, last_connected_at, opendeploy_version, remote_address, runtime_versions, metadata)
VALUES (?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT (node_id) DO UPDATE SET updated_at = excluded.updated_at, is_connected = excluded.is_connected, last_connected_at = excluded.last_connected_at,
  opendeploy_version = excluded.opendeploy_version, remote_address = excluded.remote_address, runtime_versions = excluded.runtime_versions,
  metadata = excluded.metadata`,
		id, clockToNanos(st.UpdatedAt), boolToInt(st.IsConnected), timeToMillis(st.LastConnectedAt), st.OpendeployVersion, st.RemoteAddress, st.RuntimeVersions,
		metadataBlob(md))
}

func (q *Queries) deleteNodeStatusRow(ctx context.Context, id uint64) error {
	if err := q.exec(ctx, `DELETE FROM node_status_history WHERE node_id = ?`, id); err != nil {
		return err
	}
	return q.exec(ctx, `DELETE FROM node_status WHERE node_id = ?`, id)
}
