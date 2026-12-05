package assets

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var ()

const assetType = apigen.CoreEntityType_CORE_ENTITY_ASSET

func ListAssets(q *pq.Queries) []*pq.AssetEvent {
	return erru.Must(q.ListAssetEvents(context.Background()))
}

func GetAsset(q *pq.Queries, assetID uint64) (*pq.AssetEvent, bool) {
	row, err := q.GetAssetEvent(context.Background(), assetID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, false
	}
	if err != nil {
		panic(err)
	}
	return row, true
}

func GetAssetInDirectory(q *pq.Queries, spaceID, directoryID uint64, key string) (pq.AssetRow, bool) {
	ctx := context.Background()
	k, err := q.LookupAssetKey(ctx, nodes.NormalizedUserSpaceID(spaceID), directoryID, key)
	if errors.Is(err, sql.ErrNoRows) {
		return pq.AssetRow{}, false
	}
	if err != nil {
		panic(fmt.Sprintf("LookupAssetKey: %v", err))
	}
	if k.Kind != assetType {
		return pq.AssetRow{}, false
	}
	r, err := q.GetAssetRowByID(ctx, k.ID)
	if err != nil {
		panic(fmt.Sprintf("GetAssetRowByID: %v", err))
	}
	return r, true
}

// GetAssetValueJoined resolves a pinned asset value reference.
func GetAssetValueJoined(q *pq.Queries, ref apigen.ValueRef) (pq.AssetVersionJoined, bool) {
	r, err := q.GetAssetVersionJoined(context.Background(), ref)
	if errors.Is(err, sql.ErrNoRows) {
		return pq.AssetVersionJoined{}, false
	}
	if err != nil {
		panic(fmt.Sprintf("GetAssetVersionJoined: %v", err))
	}
	return r, true
}

func assetSiblingKeyTaken(ctx context.Context, q *pq.Queries, spaceID, directoryID uint64, key string, self apigen.CoreEntityType, selfID uint64) bool {
	return erru.Must(q.AssetKeyTaken(ctx, spaceID, directoryID, key, self, selfID))
}

// requireStoredContent checks that storageKey names a completed content row
// holding sha256, so an identity never points at content that is not there.
func requireStoredContent(ctx context.Context, q *pq.Queries, sha256, storageKey string) error {
	if sha256 == "" || storageKey == "" {
		return laws.ErrAssetContentMissing
	}
	row, err := q.GetAssetStoreRowByID(ctx, storageKey)
	if errors.Is(err, sql.ErrNoRows) {
		return laws.ErrAssetContentMissing
	}
	if err != nil {
		panic(fmt.Sprintf("GetAssetStoreRowByID: %v", err))
	}
	if row.Sha256 != sha256 {
		return laws.ErrAssetContentMissing
	}
	return nil
}

type currentAsset struct {
	Asset   pq.AssetRow
	Version pq.AssetVersionRow
}

func (c currentAsset) entity() apigen.Asset { return pq.AssetEntity(c.Asset, c.Version) }

func latestAsset(ctx context.Context, q *pq.Queries, assetID uint64) (currentAsset, bool) {
	a, err := q.GetAssetRowByID(ctx, assetID)
	if errors.Is(err, sql.ErrNoRows) {
		return currentAsset{}, false
	}
	if err != nil {
		panic(fmt.Sprintf("GetAssetRowByID: %v", err))
	}
	v, err := q.GetAssetVersion(ctx, apigen.ValueRef{ID: a.ID, Version: a.ValueVersion})
	if err != nil {
		panic(fmt.Sprintf("GetAssetVersion: %v", err))
	}
	return currentAsset{Asset: a, Version: v}, true
}

type assetWrite struct {
	kind  apigen.MutationKind
	id    uint64
	asset apigen.Asset
}

// commitAssetWrite writes the mutation build returns as author; build
// returns nil to write nothing.
func commitAssetWrite(store *state.Engine, ctx context.Context, author apigen.Author, inlockValidate func(*pq.Queries) error, build func(q *pq.Queries) (*assetWrite, error)) error {
	return state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		w, err := build(q)
		if err != nil || w == nil {
			return err
		}
		if inlockValidate != nil {
			if err := inlockValidate(q); err != nil {
				return err
			}
		}
		if w.kind == pq.Delete {
			b.Apply(ctx, pq.DeleteMutation(assetType, w.id))
			return nil
		}
		b.Apply(ctx, pq.AssetMutation(w.kind, w.id, w.asset))
		return nil
	})
}

func CreateAssetWithVersion(store *state.Engine, key string, spaceID, directoryID uint64, author apigen.Author, sha256, storageKey string, sizeBytes int64) (*pq.AssetEvent, error) {
	if !laws.ValidAssetKey(key) {
		return nil, laws.ErrAssetKeyInvalid
	}
	ctx := context.Background()
	space := nodes.NormalizedUserSpaceID(spaceID)
	var assetID uint64
	err := commitAssetWrite(store, ctx, author, nil, func(q *pq.Queries) (*assetWrite, error) {
		if err := requireStoredContent(ctx, q, sha256, storageKey); err != nil {
			return nil, err
		}
		dirID, err := resolveAssetDirectory(ctx, q, space, directoryID)
		if err != nil {
			return nil, err
		}
		if assetSiblingKeyTaken(ctx, q, space, dirID, key, 0, 0) {
			return nil, laws.ErrAssetAlreadyExists
		}
		assetID, err = q.NextEntityID(ctx, assetType)
		if err != nil {
			return nil, err
		}
		return &assetWrite{kind: pq.Create, id: assetID, asset: apigen.Asset{
			Fs: apigen.AssetFs{Key: key, DirectoryID: directoryRef(dirID)}, SpaceID: space, SizeBytes: uint64(sizeBytes), Sha256: pq.Sha256Bytes(sha256), StorageKey: storageKey,
		}}, nil
	})
	if err != nil {
		return nil, err
	}
	asset, ok := GetAsset(store.Queries(), assetID)
	if !ok {
		panic(fmt.Sprintf("created asset %d not readable", assetID))
	}
	return asset, nil
}

func AppendAssetVersion(store *state.Engine, assetID uint64, author apigen.Author, sha256, storageKey string, sizeBytes int64) (*pq.AssetEvent, error) {
	ctx := context.Background()
	err := commitAssetWrite(store, ctx, author, nil, func(q *pq.Queries) (*assetWrite, error) {
		if err := requireStoredContent(ctx, q, sha256, storageKey); err != nil {
			return nil, err
		}
		prev, ok := latestAsset(ctx, q, assetID)
		if !ok {
			return nil, laws.ErrAssetNotFound
		}
		if prev.Version.Sha256 == sha256 && prev.Version.StorageKey == storageKey {
			return nil, nil
		}
		next := prev.entity()
		next.SizeBytes, next.Sha256, next.StorageKey = uint64(sizeBytes), pq.Sha256Bytes(sha256), storageKey
		return &assetWrite{kind: pq.Update, id: prev.Asset.ID, asset: next}, nil
	})
	if err != nil {
		return nil, err
	}
	asset, ok := GetAsset(store.Queries(), assetID)
	if !ok {
		panic(fmt.Sprintf("appended asset %d not readable", assetID))
	}
	return asset, nil
}

func directoryRef(id uint64) apigen.Maybe[uint64] {
	if id == 0 {
		return apigen.Maybe[uint64]{}
	}
	return apigen.Some(id)
}
