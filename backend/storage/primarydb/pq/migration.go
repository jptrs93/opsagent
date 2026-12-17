package pq

import (
	"context"
	"database/sql"
	"errors"
)

func (q *Queries) SetMigrationFounding(ctx context.Context, rootKeyID uint64, data []byte) error {
	return q.exec(ctx, `INSERT INTO migration_founding (id, root_key_id, data_blob) VALUES (1, ?, ?)
ON CONFLICT (id) DO UPDATE SET root_key_id = excluded.root_key_id, data_blob = excluded.data_blob`, rootKeyID, data)
}

type MigrationFoundingRow struct {
	RootKeyID uint64
	Data      []byte
}

func (q *Queries) GetMigrationFounding(ctx context.Context) (*MigrationFoundingRow, error) {
	var r MigrationFoundingRow
	err := q.db.QueryRowContext(ctx, `SELECT root_key_id, data_blob FROM migration_founding`).Scan(&r.RootKeyID, &r.Data)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return &r, nil
}

func (q *Queries) SetMigrationNodeKey(ctx context.Context, nodeID uint64, key []byte) (bool, error) {
	res, err := q.db.ExecContext(ctx, `INSERT INTO migration_node_keys (node_id, signing_public_key) VALUES (?, ?)
ON CONFLICT (node_id) DO UPDATE SET signing_public_key = excluded.signing_public_key
WHERE signing_public_key != excluded.signing_public_key`, nodeID, key)
	if err != nil {
		return false, err
	}
	n, err := res.RowsAffected()
	return n == 1, err
}

func (q *Queries) ListMigrationNodeKeys(ctx context.Context) (map[uint64][]byte, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT node_id, signing_public_key FROM migration_node_keys`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[uint64][]byte{}
	for rows.Next() {
		var id uint64
		var key []byte
		if err := rows.Scan(&id, &key); err != nil {
			return nil, err
		}
		out[id] = key
	}
	return out, rows.Err()
}
