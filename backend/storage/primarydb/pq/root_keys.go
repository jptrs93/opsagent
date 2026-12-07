package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type RootKeyRow struct {
	Key  apigen.RootKey
	Meta apigen.WriteMetadata
}

func (q *Queries) ListRootKeys(ctx context.Context) ([]RootKeyRow, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT data_blob, metadata FROM root_keys ORDER BY id`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []RootKeyRow
	for rows.Next() {
		var r RootKeyRow
		var blob []byte
		if err := rows.Scan(&blob, metadataInto(&r.Meta)); err != nil {
			return nil, err
		}
		key, err := apigen.DecodeRootKey(blob)
		if err != nil {
			return nil, fmt.Errorf("root key: %w", err)
		}
		r.Key = *key
		out = append(out, r)
	}
	return out, rows.Err()
}

func (q *Queries) reduceRootKey(ctx context.Context, md *apigen.WriteMetadata, id uint64, k *apigen.RootKey) error {
	if k == nil {
		return fmt.Errorf("payload has no root key")
	}
	value := *k
	value.ID = id
	return q.exec(ctx, `INSERT INTO root_keys (id, data_blob, metadata) VALUES (?, ?, ?)
ON CONFLICT (id) DO UPDATE SET data_blob = excluded.data_blob, metadata = excluded.metadata`,
		id, notNullBlob(value.Encode()), metadataBlob(md))
}

func (q *Queries) deleteRootKeyRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM root_keys WHERE id = ?`, id)
	return err
}
