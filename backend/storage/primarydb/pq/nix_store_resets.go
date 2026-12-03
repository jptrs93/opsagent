package pq

import (
	"context"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// NixStoreResetRow is one repository's newest reset request and the
// envelope of the write that made it. ID is the stream entity id;
// RequestedAt is the clock of the newest request, epoch ms.
type NixStoreResetRow struct {
	ID          uint64
	Repo        string
	RequestedAt int64
	Meta        apigen.WriteMetadata
}

func (r NixStoreResetRow) Entity() *apigen.NixStoreReset {
	return &apigen.NixStoreReset{ID: r.ID, Repo: r.Repo}
}

const nixStoreResetColumns = `id, repo, requested_at, metadata`

func scanNixStoreResetRow(row scanner) (NixStoreResetRow, error) {
	var r NixStoreResetRow
	err := row.Scan(&r.ID, &r.Repo, &r.RequestedAt, metadataInto(&r.Meta))
	return r, err
}

// GetNixStoreReset returns the repository's request, or sql.ErrNoRows when
// none was ever made.
func (q *Queries) GetNixStoreReset(ctx context.Context, repo string) (NixStoreResetRow, error) {
	return scanNixStoreResetRow(q.db.QueryRowContext(ctx, `SELECT `+nixStoreResetColumns+` FROM nix_store_resets WHERE repo = ?`, repo))
}

func (q *Queries) ListNixStoreResetRows(ctx context.Context) ([]NixStoreResetRow, error) {
	rows, err := q.db.QueryContext(ctx, `SELECT `+nixStoreResetColumns+` FROM nix_store_resets ORDER BY repo`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []NixStoreResetRow
	for rows.Next() {
		r, err := scanNixStoreResetRow(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// reduceNixStoreReset records the newest request per repository; the
// request time is the write's clock.
func (q *Queries) reduceNixStoreReset(ctx context.Context, md *apigen.WriteMetadata, id uint64, r *apigen.NixStoreReset) error {
	if r == nil {
		return fmt.Errorf("payload has no reset")
	}
	return q.exec(ctx, `INSERT INTO nix_store_resets (id, repo, requested_at, metadata) VALUES (?, ?, ?, ?)
ON CONFLICT (id) DO UPDATE SET repo = excluded.repo, requested_at = excluded.requested_at, metadata = excluded.metadata`,
		id, r.Repo, md.Acceptance.Time, metadataBlob(md))
}

func (q *Queries) deleteNixStoreResetRow(ctx context.Context, id uint64) error {
	_, err := q.db.ExecContext(ctx, `DELETE FROM nix_store_resets WHERE id = ?`, id)
	return err
}
