package pq

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const nodeObservedStatusColumns = `node_id, updated_at, is_connected, last_connected_at, remote_address`

type nodeObservedStatusEnvelope struct {
	Meta   apigen.WriteMetadata
	Status *apigen.NodeObservedStatus
}

func scanNodeObservedStatusInto(st *apigen.NodeObservedStatus, extra []any, row scanner) error {
	var updatedAt, connected, connectedAt int64
	dest := []any{&st.NodeID, &updatedAt, &connected, &connectedAt, &st.RemoteAddress}
	if err := row.Scan(append(dest, extra...)...); err != nil {
		return err
	}
	st.UpdatedAt = nanosToClock(updatedAt)
	st.IsConnected = connected != 0
	st.LastConnectedAt = millisToTime(connectedAt)
	return nil
}

// LatestNodeObservedStatus is the latest status the primary observed of a
// node, and a status that states nothing when it observed none.
func (q *Queries) LatestNodeObservedStatus(ctx context.Context, nodeID uint64) (*apigen.NodeObservedStatus, error) {
	var st apigen.NodeObservedStatus
	err := scanNodeObservedStatusInto(&st, nil, q.db.QueryRowContext(ctx, `SELECT `+nodeObservedStatusColumns+` FROM node_observed_status WHERE node_id = ?`, nodeID))
	if errors.Is(err, sql.ErrNoRows) {
		return &apigen.NodeObservedStatus{NodeID: nodeID}, nil
	}
	return &st, err
}

func (q *Queries) listNodeObservedStatusRows(ctx context.Context) ([]nodeObservedStatusEnvelope, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+nodeObservedStatusColumns+`, metadata FROM node_observed_status ORDER BY node_id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []nodeObservedStatusEnvelope
	for rows.Next() {
		var st apigen.NodeObservedStatus
		var md apigen.WriteMetadata
		if err := scanNodeObservedStatusInto(&st, []any{metadataInto(&md)}, rows); err != nil {
			return nil, err
		}
		out = append(out, nodeObservedStatusEnvelope{Meta: md, Status: &st})
	}
	return out, rows.Err()
}

func (q *Queries) ListLatestNodeObservedStatuses(ctx context.Context) ([]*apigen.NodeObservedStatus, error) {
	rows, err := q.listNodeObservedStatusRows(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]*apigen.NodeObservedStatus, 0, len(rows))
	for _, r := range rows {
		out = append(out, r.Status)
	}
	return out, nil
}

const nodeObservedStatusHistoryFields = `updated_at, is_connected, last_connected_at, remote_address, metadata`

const appendNodeObservedStatusHistory = `INSERT INTO node_observed_status_history (node_id, n, ` + nodeObservedStatusHistoryFields + `)
SELECT node_id, ?,
 ` + nodeObservedStatusHistoryFields + ` FROM node_observed_status WHERE node_id = ?`

// CountNodeObservedStatusHistory is the number of statuses a node had.
func (q *Queries) CountNodeObservedStatusHistory(ctx context.Context, nodeID uint64) (uint64, error) {
	var n uint64
	err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM node_observed_status_history WHERE node_id = ?`, nodeID).Scan(&n)
	return n, err
}

// ListNodeObservedStatusHistorySince is every status a node had after since, oldest
// first.
func (q *Queries) ListNodeObservedStatusHistorySince(ctx context.Context, nodeID uint64, since time.Time) ([]*apigen.NodeObservedStatus, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+nodeObservedStatusColumns+` FROM node_observed_status_history WHERE node_id = ? AND updated_at > ? ORDER BY n`, nodeID, clockToNanos(apigen.TimeOf(since)))
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*apigen.NodeObservedStatus
	for rows.Next() {
		var st apigen.NodeObservedStatus
		if err := scanNodeObservedStatusInto(&st, nil, rows); err != nil {
			return nil, err
		}
		out = append(out, &st)
	}
	return out, rows.Err()
}

// reduceNodeObservedStatus makes a status the latest of its node and the next entry
// of its history.
func (q *Queries) reduceNodeObservedStatus(ctx context.Context, md *apigen.WriteMetadata, id uint64, st *apigen.NodeObservedStatus) error {
	if st == nil {
		return fmt.Errorf("payload has no status")
	}
	return q.reduceStatus(ctx, md, id, appendNodeObservedStatusHistory, `INSERT INTO node_observed_status (node_id, updated_at, is_connected, last_connected_at, remote_address, metadata)
VALUES (?, ?, ?, ?, ?, ?)
ON CONFLICT (node_id) DO UPDATE SET updated_at = excluded.updated_at, is_connected = excluded.is_connected, last_connected_at = excluded.last_connected_at,
  remote_address = excluded.remote_address, metadata = excluded.metadata`,
		id, clockToNanos(st.UpdatedAt), boolToInt(st.IsConnected), timeToMillis(st.LastConnectedAt), st.RemoteAddress, metadataBlob(md))
}

func (q *Queries) deleteNodeObservedStatusRow(ctx context.Context, id uint64) error {
	if err := q.exec(ctx, `DELETE FROM node_observed_status_history WHERE node_id = ?`, id); err != nil {
		return err
	}
	return q.exec(ctx, `DELETE FROM node_observed_status WHERE node_id = ?`, id)
}
