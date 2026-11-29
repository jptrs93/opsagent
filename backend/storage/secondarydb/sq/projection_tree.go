package sq

import (
	"context"
)

type ProjectionTreeRow struct {
	Path []byte
	Leaf []byte
	Kind int64
}

const (
	ProjectionTreeBranch int64 = 0
	ProjectionTreeLeaf   int64 = 1
)

func (q *Queries) ClearProjectionTree(ctx context.Context) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM projection_tree`)
	return err
}

func (q *Queries) DeleteProjectionTreeAt(ctx context.Context, path []byte) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM projection_tree WHERE path = ?`, path)
	return err
}

func (q *Queries) DeleteProjectionTreeUnder(ctx context.Context, prefix []byte) error {
	end := append([]byte{}, prefix...)
	for i := len(end) - 1; i >= 0; i-- {
		end[i]++
		if end[i] != 0 {
			_, err := q.db.ExecContext(ctx, `DELETE FROM projection_tree WHERE path >= ? AND path < ?`, prefix, end)
			return err
		}
	}
	_, err := q.db.ExecContext(ctx, `DELETE FROM projection_tree WHERE path >= ?`, prefix)
	return err
}

func (q *Queries) PutProjectionTreeRow(ctx context.Context, row ProjectionTreeRow) error {
	leaf := row.Leaf
	if leaf == nil {
		leaf = []byte{}
	}
	_, err := q.db.ExecContext(ctx, `INSERT INTO projection_tree (path, kind, leaf) VALUES (?, ?, ?) ON CONFLICT(path) DO UPDATE SET kind = excluded.kind, leaf = excluded.leaf`, row.Path, row.Kind, leaf)
	return err
}

func (q *Queries) ListProjectionTree(ctx context.Context) ([]ProjectionTreeRow, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT path, kind, leaf FROM projection_tree ORDER BY path`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []ProjectionTreeRow
	for rows.Next() {
		var row ProjectionTreeRow
		if err := rows.Scan(&row.Path, &row.Kind, &row.Leaf); err != nil {
			return nil, err
		}
		out = append(out, row)
	}
	return out, rows.Err()
}
