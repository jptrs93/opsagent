package values

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// NameTaken reports whether key under a directory belongs to a secret,
// plain value, or directory other than the entity given by self and selfID.
func NameTaken(ctx context.Context, q *pq.Queries, spaceID, directoryID uint64, key string, self apigen.CoreEntityType, selfID uint64) (bool, error) {
	return q.ValueKeyTaken(ctx, spaceID, directoryID, key, self, selfID)
}

// DirectoryRef is the wire form of a directory id: absent for the space root.
func DirectoryRef(id uint64) apigen.Maybe[uint64] {
	if id == 0 {
		return apigen.Maybe[uint64]{}
	}
	return apigen.Some(id)
}

// DirectoryID is the directory a wire reference names, 0 for the space root.
func DirectoryID(ref apigen.Maybe[uint64]) uint64 {
	if !ref.Present {
		return 0
	}
	return ref.Value
}

func GetDirectory(ctx context.Context, q *pq.Queries, id uint64) (*apigen.VaultDirectory, error) {
	d, err := q.GetVaultDirectoryByID(ctx, id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, laws.ErrVaultDirectoryNotFound
	}
	return d, err
}

func ResolveDirectory(ctx context.Context, q *pq.Queries, spaceID uint64, directoryID uint64) (uint64, error) {
	if directoryID == 0 {
		return 0, nil
	}
	d, err := GetDirectory(ctx, q, directoryID)
	if err != nil {
		return 0, err
	}
	if d.SpaceID != spaceID {
		return 0, laws.ErrVaultDirectoryNotFound
	}
	return directoryID, nil
}
