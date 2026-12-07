package state

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// directory is what a vault directory and an asset directory have in common.
type directory struct {
	id, space uint64
	key       string
	parent    apigen.Maybe[uint64]
}

// directoryRules is one of the two directory types: how to read it, the
// permissions it asks for, and its refusals.
type directoryRules struct {
	typ      apigen.CoreEntityType
	of       func(e *apigen.CoreEntity) (directory, bool)
	read     func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error)
	validKey func(string) bool
	kinds    []apigen.AuthzEntityKind

	invalid, notFound, cycle, otherSpace error
	noCycle, parentInSpace               apigen.Law
}

func (r directoryRules) rules() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			d, ok := r.of(e)
			return d.id, ok
		},
		Read: r.read,
		// A directory holds the entities of its kinds, so a permission on
		// any of them in the space is enough.
		Authorize: func(_ *View, a Access, c *Change) error {
			e := c.After
			if e == nil {
				e = c.Before
			}
			var space uint64
			if e != nil {
				d, _ := r.of(e)
				space = d.space
			}
			return require(a, c, r.notFound, space, 0, r.kinds...)
		},
		Context: func(v *View, c *Change) error {
			if c.After == nil {
				return nil
			}
			d, _ := r.of(c.After)
			// The walk may enter a cycle that another mutation of the write
			// closes, so it stops at any directory it meets twice.
			seen := map[uint64]struct{}{d.id: {}}
			for cur := d.parent; cur.Present; {
				parent := apigen.At{}.F(4)
				if _, twice := seen[cur.Value]; twice {
					return apigen.Breaks(r.noCycle, r.cycle, parent)
				}
				seen[cur.Value] = struct{}{}
				e := v.Entity(r.typ, cur.Value)
				if e == nil {
					return apigen.NoAccess(view, r.kinds[0], r.notFound, parent)
				}
				p, _ := r.of(e)
				if p.space != d.space {
					if c.Kind == pq.Create {
						return apigen.Breaks(r.parentInSpace, r.notFound, parent)
					}
					return apigen.Breaks(r.parentInSpace, r.otherSpace, parent)
				}
				cur = p.parent
			}
			return nil
		},
	}
}

func vaultDirectoryType() *Type {
	return directoryRules{
		typ: apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY,
		of: func(e *apigen.CoreEntity) (directory, bool) {
			d := e.Value.VaultDirectory
			if d == nil {
				return directory{}, false
			}
			return directory{id: d.ID, space: d.SpaceID, key: d.Key, parent: d.ParentID}, true
		},
		read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			d, err := q.GetVaultDirectoryByID(ctx, id)
			if errors.Is(err, sql.ErrNoRows) {
				return nil, nil
			}
			if err != nil {
				return nil, err
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{VaultDirectory: d}}, nil
		},
		validKey: laws.ValidValueName,
		kinds:    []apigen.AuthzEntityKind{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE},
		invalid:  laws.ErrValueNameInvalid, notFound: laws.ErrVaultDirectoryNotFound, cycle: laws.ErrVaultDirectoryCycle, otherSpace: laws.ErrValueSpaceMoveUnsupported,
		noCycle: apigen.LawVaultDirectoryNoParentCycle, parentInSpace: apigen.LawVaultDirectoryParentInSpace,
	}.rules()
}

func assetDirectoryType() *Type {
	return directoryRules{
		typ: apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY,
		of: func(e *apigen.CoreEntity) (directory, bool) {
			d := e.Value.AssetDirectory
			if d == nil {
				return directory{}, false
			}
			return directory{id: d.ID, space: d.SpaceID, key: d.Key, parent: d.ParentID}, true
		},
		read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			d, err := q.GetAssetDirectoryByID(ctx, id)
			if errors.Is(err, sql.ErrNoRows) {
				return nil, nil
			}
			if err != nil {
				return nil, err
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AssetDirectory: &d}}, nil
		},
		validKey: laws.ValidAssetKey,
		kinds:    []apigen.AuthzEntityKind{apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET},
		invalid:  laws.ErrAssetKeyInvalid, notFound: laws.ErrAssetDirectoryNotFound, cycle: laws.ErrAssetDirectoryCycle, otherSpace: laws.ErrAssetSpaceMoveUnsupported,
		noCycle: apigen.LawAssetDirectoryNoParentCycle, parentInSpace: apigen.LawAssetDirectoryParentInSpace,
	}.rules()
}
