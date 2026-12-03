package state

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func parentRef(id uint64) apigen.Maybe[uint64] {
	if id == 0 {
		return apigen.Maybe[uint64]{}
	}
	return apigen.Some(id)
}

func commitForTest(s *Engine, author apigen.Author, mutate func(q *pq.Queries, b *Block) error) {
	erru.Must(0, Write(s, author, mutate))
}

func createSecretForTest(s *Engine, key string) uint64 {
	ctx := context.Background()
	var id uint64
	commitForTest(s, apigen.UserAuthor(1), func(q *pq.Queries, b *Block) error {
		var err error
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET); err != nil {
			return err
		}
		secret := apigen.Secret{Fs: apigen.SecretFs{Key: key}, SpaceID: 1, Sealed: apigen.Some(apigen.SealedSecret{SmkVersion: 1, Ciphertext: []byte{byte(id)}, Nonce: []byte{2}})}
		b.Apply(ctx, pq.SecretMutation(pq.Create, id, secret))
		return nil
	})
	return id
}

func currentSecretForTest(ctx context.Context, q *pq.Queries, id uint64) (pq.SecretRow, pq.SecretVersionRow, error) {
	row, err := q.GetSecretRowByID(ctx, id)
	if err != nil {
		return row, pq.SecretVersionRow{}, err
	}
	v, err := q.GetSecretVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion})
	return row, v, err
}

// carrySecretForTest renames a secret or deletes it; the sealed value is
// carried unchanged.
func carrySecretForTest(s *Engine, id uint64, key string, kind apigen.MutationKind) {
	ctx := context.Background()
	commitForTest(s, apigen.UserAuthor(1), func(q *pq.Queries, b *Block) error {
		row, v, err := currentSecretForTest(ctx, q, id)
		if err != nil {
			return err
		}
		if kind == pq.Delete {
			b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SECRET, id))
			return nil
		}
		entity := pq.SecretEntity(row, v)
		entity.Fs.Key = key
		b.Apply(ctx, pq.SecretMutation(kind, id, entity))
		return nil
	})
}

func appendSecretVersionForTest(s *Engine, id uint64, ciphertext []byte) {
	ctx := context.Background()
	commitForTest(s, apigen.UserAuthor(2), func(q *pq.Queries, b *Block) error {
		row, v, err := currentSecretForTest(ctx, q, id)
		if err != nil {
			return err
		}
		entity := pq.SecretEntity(row, v)
		entity.Sealed = apigen.Some(apigen.SealedSecret{SmkVersion: v.SmkVersion, Ciphertext: ciphertext, Nonce: []byte{3}})
		b.Apply(ctx, pq.SecretMutation(pq.Update, id, entity))
		return nil
	})
}

func createPlainValueForTest(s *Engine, key, value string) uint64 {
	ctx := context.Background()
	var id uint64
	commitForTest(s, apigen.UserAuthor(1), func(q *pq.Queries, b *Block) error {
		var err error
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE); err != nil {
			return err
		}
		plainValue := apigen.PlainValue{Fs: apigen.PlainValueFs{Key: key}, SpaceID: 1, Value: value}
		b.Apply(ctx, pq.PlainValueMutation(pq.Create, id, plainValue))
		return nil
	})
	return id
}

func currentPlainValueForTest(ctx context.Context, q *pq.Queries, id uint64) (apigen.PlainValue, error) {
	row, err := q.GetPlainValueRowByID(ctx, id)
	if err != nil {
		return apigen.PlainValue{}, err
	}
	v, err := q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion})
	if err != nil {
		return apigen.PlainValue{}, err
	}
	return pq.PlainValueEntity(row, v), nil
}

// writePlainValueForTest appends a value version, renames, or deletes a plain value.
func writePlainValueForTest(s *Engine, id uint64, kind apigen.MutationKind, value string) {
	ctx := context.Background()
	commitForTest(s, apigen.UserAuthor(1), func(q *pq.Queries, b *Block) error {
		entity, err := currentPlainValueForTest(ctx, q, id)
		if err != nil {
			return err
		}
		if kind == pq.Delete {
			b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, id))
			return nil
		}
		entity.Value = value
		b.Apply(ctx, pq.PlainValueMutation(kind, id, entity))
		return nil
	})
}

func renamePlainValueForTest(s *Engine, id uint64, key string) {
	ctx := context.Background()
	commitForTest(s, apigen.UserAuthor(1), func(q *pq.Queries, b *Block) error {
		entity, err := currentPlainValueForTest(ctx, q, id)
		if err != nil {
			return err
		}
		entity.Fs.Key = key
		b.Apply(ctx, pq.PlainValueMutation(pq.Update, id, entity))
		return nil
	})
}

func setAssetByKeyForTest(s *Engine, key string, blob []byte) *pq.AssetEvent {
	ctx := context.Background()
	sha, storageKey := putAssetContentForTest(s, blob)
	var id uint64
	commitForTest(s, s.Self(), func(q *pq.Queries, b *Block) error {
		k, err := q.LookupAssetKey(ctx, defaultSpaceID, 0, key)
		if err == nil && k.Kind == apigen.CoreEntityType_CORE_ENTITY_ASSET {
			id = k.ID
			row, err := q.GetAssetRowByID(ctx, id)
			if err != nil {
				return err
			}
			v, err := q.GetAssetVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion})
			if err != nil {
				return err
			}
			entity := pq.AssetEntity(row, v)
			entity.SizeBytes, entity.Sha256, entity.StorageKey = uint64(len(blob)), pq.Sha256Bytes(sha), storageKey
			b.Apply(ctx, pq.AssetMutation(pq.Update, id, entity))
			return nil
		}
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return err
		}
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ASSET); err != nil {
			return err
		}
		entity := apigen.Asset{Fs: apigen.AssetFs{Key: key}, SpaceID: defaultSpaceID, SizeBytes: uint64(len(blob)), Sha256: pq.Sha256Bytes(sha), StorageKey: storageKey}
		b.Apply(ctx, pq.AssetMutation(pq.Create, id, entity))
		return nil
	})
	return erru.Must(s.q.GetAssetEvent(ctx, id))
}

func deleteAssetForTest(s *Engine, assetID uint64) {
	commitForTest(s, s.Self(), func(q *pq.Queries, b *Block) error {
		b.Apply(context.Background(), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_ASSET, assetID))
		return nil
	})
}

func createAssetDirectoryForTest(s *Engine, spaceID, parentID uint64, key string, author apigen.Author) apigen.AssetDirectory {
	ctx := context.Background()
	var d apigen.AssetDirectory
	commitForTest(s, author, func(q *pq.Queries, b *Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY)
		if err != nil {
			return err
		}
		d = apigen.AssetDirectory{ID: id, SpaceID: spaceID, Key: key, ParentID: parentRef(parentID)}
		b.Apply(ctx, pq.AssetDirectoryMutation(pq.Create, d))
		return nil
	})
	return d
}

func deleteAssetDirectoryForTest(s *Engine, id uint64) {
	commitForTest(s, s.Self(), func(q *pq.Queries, b *Block) error {
		b.Apply(context.Background(), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, id))
		return nil
	})
}

func createVaultDirectoryForTest(s *Engine, spaceID, parentID uint64, key string, author apigen.Author) *apigen.VaultDirectory {
	ctx := context.Background()
	var d *apigen.VaultDirectory
	commitForTest(s, author, func(q *pq.Queries, b *Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY)
		if err != nil {
			return err
		}
		d = &apigen.VaultDirectory{ID: id, SpaceID: spaceID, Key: key, ParentID: parentRef(parentID)}
		b.Apply(ctx, pq.VaultDirectoryMutation(pq.Create, d))
		return nil
	})
	return d
}

func deleteVaultDirectoryForTest(s *Engine, id uint64) {
	commitForTest(s, s.Self(), func(q *pq.Queries, b *Block) error {
		b.Apply(context.Background(), pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, id))
		return nil
	})
}
