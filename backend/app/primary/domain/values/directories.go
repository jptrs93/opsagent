package values

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

const directoryType = apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY

func ListDirectories(q *pq.Queries) []*apigen.VaultDirectory {
	return erru.Must(q.ListVaultDirectories(context.Background()))
}

func DirectoryMeta(q *pq.Queries, directoryID uint64) (*apigen.VaultDirectory, bool) {
	row, err := q.GetVaultDirectoryByID(context.Background(), directoryID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, false
	}
	if err != nil {
		panic(fmt.Sprintf("GetVaultDirectoryByID: %v", err))
	}
	return row, true
}

func CreateDirectory(store *state.Engine, spaceID, parentID uint64, name string, author apigen.Author) (*apigen.VaultDirectory, error) {
	if !ValidName(name) {
		return nil, ErrNameInvalid
	}
	ctx := context.Background()
	space := nodes.NormalizedUserSpaceID(spaceID)
	var d *apigen.VaultDirectory
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		if parentID != 0 {
			p, err := GetDirectory(ctx, q, parentID)
			if err != nil {
				return err
			}
			if p.SpaceID != space {
				return ErrDirectoryNotFound
			}
		}
		if err := requireNameFree(ctx, q, space, parentID, name, 0, 0); err != nil {
			return err
		}
		id, err := q.NextEntityID(ctx, directoryType)
		if err != nil {
			return err
		}
		d = &apigen.VaultDirectory{ID: id, SpaceID: space, Key: name, ParentID: DirectoryRef(parentID)}
		b.Apply(ctx, pq.VaultDirectoryMutation(pq.Create, d))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return d, nil
}

func RenameDirectory(store *state.Engine, directoryID uint64, newName string, author apigen.Author) (*apigen.VaultDirectory, error) {
	if !ValidName(newName) {
		return nil, ErrNameInvalid
	}
	ctx := context.Background()
	var d *apigen.VaultDirectory
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		var err error
		d, err = GetDirectory(ctx, q, directoryID)
		if err != nil {
			return err
		}
		if d.Key == newName {
			return nil
		}
		if err := requireNameFree(ctx, q, d.SpaceID, DirectoryID(d.ParentID), newName, directoryType, d.ID); err != nil {
			return err
		}
		d.Key = newName
		b.Apply(ctx, pq.VaultDirectoryMutation(pq.Update, d))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return d, nil
}

func MoveDirectorySpace(store *state.Engine, directoryID, newSpaceID uint64) error {
	d, err := GetDirectory(context.Background(), store.Queries(), directoryID)
	if err != nil {
		return err
	}
	if nodes.NormalizedUserSpaceID(newSpaceID) == d.SpaceID {
		return nil
	}
	return ErrSpaceMoveUnsupported
}

func MoveDirectory(store *state.Engine, directoryID, newParentID uint64, author apigen.Author) (*apigen.VaultDirectory, error) {
	ctx := context.Background()
	var d *apigen.VaultDirectory
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		var err error
		d, err = GetDirectory(ctx, q, directoryID)
		if err != nil {
			return err
		}
		if DirectoryID(d.ParentID) == newParentID {
			return nil
		}
		for cur := newParentID; cur != 0; {
			if cur == d.ID {
				return ErrDirectoryCycle
			}
			p, err := GetDirectory(ctx, q, cur)
			if err != nil {
				return err
			}
			if p.SpaceID != d.SpaceID {
				return ErrSpaceMoveUnsupported
			}
			cur = DirectoryID(p.ParentID)
		}
		if err := requireNameFree(ctx, q, d.SpaceID, newParentID, d.Key, directoryType, d.ID); err != nil {
			return err
		}
		d.ParentID = DirectoryRef(newParentID)
		b.Apply(ctx, pq.VaultDirectoryMutation(pq.Update, d))
		return nil
	})
	if err != nil {
		return nil, err
	}
	return d, nil
}

func DeleteDirectory(store *state.Engine, directoryID uint64, author apigen.Author) error {
	ctx := context.Background()
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		d, err := GetDirectory(ctx, q, directoryID)
		if err != nil {
			return err
		}
		children, err := q.CountValueKeysUnder(ctx, d.ID)
		if err != nil {
			return err
		}
		if children > 0 {
			return ErrDirectoryNotEmpty
		}
		b.Apply(ctx, pq.DeleteMutation(directoryType, d.ID))
		return nil
	})
}
