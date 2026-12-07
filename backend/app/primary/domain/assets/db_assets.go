package assets

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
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
