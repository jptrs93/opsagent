package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const nodeProfileColumns = `id, data_blob, metadata`

func scanNodeProfile(row scanner) (*NodeProfileEvent, error) {
	var e NodeProfileEvent
	var blob []byte
	if err := row.Scan(&e.NodeProfileID, &blob, metadataInto(&e.Meta)); err != nil {
		return nil, err
	}
	value, err := apigen.DecodeNodeProfile(blob)
	if err != nil {
		return nil, err
	}
	e.Value = *value
	e.Value.ID = e.NodeProfileID
	return &e, nil
}

func (q *Queries) GetNodeProfile(ctx context.Context, id uint64) (*NodeProfileEvent, error) {
	return scanNodeProfile(q.db.QueryRowContext(ctx, `SELECT `+nodeProfileColumns+` FROM node_profiles WHERE id = ?`, id))
}

func (q *Queries) ListNodeProfiles(ctx context.Context) ([]*NodeProfileEvent, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+nodeProfileColumns+` FROM node_profiles ORDER BY id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []*NodeProfileEvent
	for rows.Next() {
		e, err := scanNodeProfile(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, e)
	}
	return out, rows.Err()
}

func (q *Queries) reduceNodeProfile(ctx context.Context, md *apigen.WriteMetadata, id uint64, p *apigen.NodeProfile) error {
	if p == nil {
		return fmt.Errorf("payload has no profile")
	}
	value := *p
	value.ID = 0
	return q.exec(ctx, `INSERT INTO node_profiles (id, data_blob, metadata) VALUES (?, ?, ?)
ON CONFLICT (id) DO UPDATE SET data_blob = excluded.data_blob, metadata = excluded.metadata`,
		id, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteNodeProfileRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM node_profiles WHERE id = ?`, id)
	return err
}
