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

func directoryMutation(seq int64, author int64, verb apigen.AuthzVerb, d *apigen.VaultDirectory) pq.Mutation {
	return pq.VaultDirectoryMutation(WriteMeta(seq, nowMillis(), author, verb), d)
}

func CreateDirectory(store *state.Service, spaceID, parentID uint64, name string, author int64) (*apigen.VaultDirectory, error) {
	if !ValidName(name) {
		return nil, ErrNameInvalid
	}
	ctx := context.Background()
	space := nodes.NormalizedUserSpaceID(spaceID)
	var d *apigen.VaultDirectory
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return q.Apply(ctx, u, directoryMutation(u.Seq, author, apigen.AuthzVerb_AUTHZ_VERB_CREATE, d))
	})
	if err != nil {
		return nil, err
	}
	return d, nil
}

func RenameDirectory(store *state.Service, directoryID uint64, newName string, author int64) (*apigen.VaultDirectory, error) {
	if !ValidName(newName) {
		return nil, ErrNameInvalid
	}
	ctx := context.Background()
	var d *apigen.VaultDirectory
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return q.Apply(ctx, u, directoryMutation(u.Seq, author, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, d))
	})
	if err != nil {
		return nil, err
	}
	return d, nil
}

func MoveDirectorySpace(store *state.Service, directoryID, newSpaceID uint64) error {
	d, err := GetDirectory(context.Background(), store.Queries(), directoryID)
	if err != nil {
		return err
	}
	if nodes.NormalizedUserSpaceID(newSpaceID) == d.SpaceID {
		return nil
	}
	return ErrSpaceMoveUnsupported
}

func MoveDirectory(store *state.Service, directoryID, newParentID uint64, author int64) (*apigen.VaultDirectory, error) {
	ctx := context.Background()
	var d *apigen.VaultDirectory
	err := store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return q.Apply(ctx, u, directoryMutation(u.Seq, author, apigen.AuthzVerb_AUTHZ_VERB_UPDATE, d))
	})
	if err != nil {
		return nil, err
	}
	return d, nil
}

func DeleteDirectory(store *state.Service, directoryID uint64, author int64) error {
	ctx := context.Background()
	return store.Commit(ctx, nil, func(q *pq.Queries, u *state.WriteUpdate) error {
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
		return q.Apply(ctx, u, pq.DeleteMutation(WriteMeta(u.Seq, nowMillis(), author, apigen.AuthzVerb_AUTHZ_VERB_DELETE), directoryType, d.ID))
	})
}
