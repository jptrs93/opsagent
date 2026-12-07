package pq

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type nodeReportedStatusEnvelope struct {
	Meta   apigen.WriteMetadata
	Status *apigen.NodeReportedStatus
}

func scanNodeReportedStatus(row scanner, extra ...any) (*apigen.NodeReportedStatus, error) {
	var blob []byte
	if err := row.Scan(append([]any{&blob}, extra...)...); err != nil {
		return nil, err
	}
	return apigen.DecodeNodeReportedStatus(blob)
}

// LatestNodeReportedStatus is the latest status a node stated of its
// reconciliation, and nil when it stated none.
func (q *Queries) LatestNodeReportedStatus(ctx context.Context, nodeID uint64) (*apigen.NodeReportedStatus, error) {
	st, err := scanNodeReportedStatus(q.db.QueryRowContext(ctx, `SELECT status FROM node_reported_status WHERE node_id = ?`, nodeID))
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	return st, err
}

func (q *Queries) listNodeReportedStatusRows(ctx context.Context) ([]nodeReportedStatusEnvelope, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT status, metadata FROM node_reported_status ORDER BY node_id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []nodeReportedStatusEnvelope
	for rows.Next() {
		var md apigen.WriteMetadata
		st, err := scanNodeReportedStatus(rows, metadataInto(&md))
		if err != nil {
			return nil, err
		}
		out = append(out, nodeReportedStatusEnvelope{Meta: md, Status: st})
	}
	return out, rows.Err()
}

// NodeReportedStatusVersions is the version of the latest status each node
// stated of its reconciliation.
func (q *Queries) NodeReportedStatusVersions(ctx context.Context) (map[uint64]uint32, error) {
	rows, err := q.listNodeReportedStatusRows(ctx)
	if err != nil {
		return nil, err
	}
	out := make(map[uint64]uint32, len(rows))
	for _, r := range rows {
		out[r.Status.NodeID] = r.Meta.Authorship.Version
	}
	return out, nil
}

// CountNodeReportedStatusHistory is the number of statuses a node stated.
func (q *Queries) CountNodeReportedStatusHistory(ctx context.Context, nodeID uint64) (uint64, error) {
	var n uint64
	err := q.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM node_reported_status_history WHERE node_id = ?`, nodeID).Scan(&n)
	return n, err
}

func (q *Queries) reduceNodeReportedStatus(ctx context.Context, md *apigen.WriteMetadata, id uint64, st *apigen.NodeReportedStatus) error {
	if st == nil {
		return fmt.Errorf("payload has no status")
	}
	return q.reduceStatus(ctx, md, id, `INSERT INTO node_reported_status_history (node_id, n, status, metadata)
SELECT node_id, ?, status, metadata FROM node_reported_status WHERE node_id = ?`,
		`INSERT INTO node_reported_status (node_id, status, metadata) VALUES (?, ?, ?)
ON CONFLICT (node_id) DO UPDATE SET status = excluded.status, metadata = excluded.metadata`,
		id, st.Encode(), metadataBlob(md))
}

func (q *Queries) deleteNodeReportedStatusRow(ctx context.Context, id uint64) error {
	if err := q.exec(ctx, `DELETE FROM node_reported_status_history WHERE node_id = ?`, id); err != nil {
		return err
	}
	return q.exec(ctx, `DELETE FROM node_reported_status WHERE node_id = ?`, id)
}
