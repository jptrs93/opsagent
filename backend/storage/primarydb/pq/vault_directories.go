package pq

import (
	"context"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const vaultDirectoryColumns = `id, space_id, parent_id, key`

func scanVaultDirectory(row scanner) (*apigen.VaultDirectory, error) {
	d := &apigen.VaultDirectory{}
	var parent uint64
	if err := row.Scan(&d.ID, &d.SpaceID, &parent, &d.Key); err != nil {
		return nil, err
	}
	d.ParentID = directoryRef(parent)
	return d, nil
}

// GetVaultDirectoryByID returns the live directory, or sql.ErrNoRows when it
// never existed or was deleted.
func (q *Queries) GetVaultDirectoryByID(ctx context.Context, directoryID uint64) (*apigen.VaultDirectory, error) {
	return scanVaultDirectory(q.db.QueryRowContext(ctx, `SELECT `+vaultDirectoryColumns+` FROM value_directories WHERE id = ?`, directoryID))
}

func (q *Queries) ListVaultDirectories(ctx context.Context) ([]*apigen.VaultDirectory, error) {
	return listRows(ctx, q, scanVaultDirectory, `SELECT `+vaultDirectoryColumns+` FROM value_directories ORDER BY space_id, parent_id, key`)
}

type vaultDirectoryRow struct {
	rowEnvelope
	Directory *apigen.VaultDirectory
}

func (q *Queries) listVaultDirectoryRows(ctx context.Context) ([]vaultDirectoryRow, error) {
	return listRows(ctx, q, func(row scanner) (vaultDirectoryRow, error) {
		var r vaultDirectoryRow
		d := &apigen.VaultDirectory{}
		var parent uint64
		if err := row.Scan(&d.ID, &d.SpaceID, &parent, &d.Key, &r.Seq, &r.EventTime, &r.Author, &r.CreatedTime); err != nil {
			return r, err
		}
		d.ParentID = directoryRef(parent)
		r.Directory = d
		return r, nil
	}, `SELECT `+vaultDirectoryColumns+`, seq, event_time, author, created_time FROM value_directories ORDER BY id`)
}
