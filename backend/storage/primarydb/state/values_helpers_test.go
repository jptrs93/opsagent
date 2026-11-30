package state

import (
	"context"
	"database/sql"
	"errors"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func valueMeta(seq int64, author int64, verb apigen.AuthzVerb) pq.EventMeta {
	return pq.EventMeta{GlobalSeq: seq, EventTime: time.Now().UnixMilli(), Author: author, EventType: verb}
}

func parentRef(id uint64) apigen.Maybe[uint64] {
	if id == 0 {
		return apigen.Maybe[uint64]{}
	}
	return apigen.Some(id)
}

func commitForTest(s *Service, mutate Mutate) {
	erru.Must(0, s.Commit(context.Background(), nil, mutate))
}

func createSecretForTest(s *Service, key string) uint64 {
	ctx := context.Background()
	var id uint64
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SECRET); err != nil {
			return err
		}
		meta := valueMeta(u.Seq, 1, apigen.AuthzVerb_AUTHZ_VERB_CREATE)
		secret := apigen.Secret{Fs: apigen.SecretFs{Key: key}, SpaceID: 1, Sealed: apigen.Some(apigen.SealedSecret{SmkVersion: 1, Ciphertext: []byte{byte(id)}, Nonce: []byte{2}})}
		return q.Apply(ctx, u, pq.SecretMutation(meta, id, secret))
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
func carrySecretForTest(s *Service, id uint64, key string, verb apigen.AuthzVerb) {
	ctx := context.Background()
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		row, v, err := currentSecretForTest(ctx, q, id)
		if err != nil {
			return err
		}
		if verb == apigen.AuthzVerb_AUTHZ_VERB_DELETE {
			return q.Apply(ctx, u, pq.DeleteMutation(valueMeta(u.Seq, 1, verb), apigen.CoreEntityType_CORE_ENTITY_SECRET, id))
		}
		entity := pq.SecretEntity(row, v)
		entity.Fs.Key = key
		return q.Apply(ctx, u, pq.SecretMutation(valueMeta(u.Seq, 1, verb), id, entity))
	})
}

func appendSecretVersionForTest(s *Service, id uint64, ciphertext []byte) {
	ctx := context.Background()
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		row, v, err := currentSecretForTest(ctx, q, id)
		if err != nil {
			return err
		}
		entity := pq.SecretEntity(row, v)
		entity.Sealed = apigen.Some(apigen.SealedSecret{SmkVersion: v.SmkVersion, Ciphertext: ciphertext, Nonce: []byte{3}})
		return q.Apply(ctx, u, pq.SecretMutation(valueMeta(u.Seq, 2, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), id, entity))
	})
}

func createPlainValueForTest(s *Service, key, value string) uint64 {
	ctx := context.Background()
	var id uint64
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		var err error
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE); err != nil {
			return err
		}
		meta := valueMeta(u.Seq, 1, apigen.AuthzVerb_AUTHZ_VERB_CREATE)
		plainValue := apigen.PlainValue{Fs: apigen.PlainValueFs{Key: key}, SpaceID: 1, Value: value}
		return q.Apply(ctx, u, pq.PlainValueMutation(meta, id, plainValue))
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
func writePlainValueForTest(s *Service, id uint64, verb apigen.AuthzVerb, value string) {
	ctx := context.Background()
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		entity, err := currentPlainValueForTest(ctx, q, id)
		if err != nil {
			return err
		}
		if verb == apigen.AuthzVerb_AUTHZ_VERB_DELETE {
			return q.Apply(ctx, u, pq.DeleteMutation(valueMeta(u.Seq, 1, verb), apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, id))
		}
		entity.Value = value
		return q.Apply(ctx, u, pq.PlainValueMutation(valueMeta(u.Seq, 1, verb), id, entity))
	})
}

func renamePlainValueForTest(s *Service, id uint64, key string) {
	ctx := context.Background()
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		entity, err := currentPlainValueForTest(ctx, q, id)
		if err != nil {
			return err
		}
		entity.Fs.Key = key
		return q.Apply(ctx, u, pq.PlainValueMutation(valueMeta(u.Seq, 1, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), id, entity))
	})
}

func setAssetByKeyForTest(s *Service, key string, blob []byte) *pq.AssetEvent {
	ctx := context.Background()
	sha, storageKey := putAssetContentForTest(s, blob)
	var id uint64
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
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
			return q.Apply(ctx, u, pq.AssetMutation(valueMeta(u.Seq, 0, apigen.AuthzVerb_AUTHZ_VERB_UPDATE), id, entity))
		}
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return err
		}
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ASSET); err != nil {
			return err
		}
		meta := valueMeta(u.Seq, 0, apigen.AuthzVerb_AUTHZ_VERB_CREATE)
		entity := apigen.Asset{Fs: apigen.AssetFs{Key: key}, SpaceID: defaultSpaceID, SizeBytes: uint64(len(blob)), Sha256: pq.Sha256Bytes(sha), StorageKey: storageKey}
		return q.Apply(ctx, u, pq.AssetMutation(meta, id, entity))
	})
	return erru.Must(s.q.GetAssetEvent(ctx, id))
}

func deleteAssetForTest(s *Service, assetID uint64) {
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		return q.Apply(context.Background(), u, pq.DeleteMutation(valueMeta(u.Seq, 0, apigen.AuthzVerb_AUTHZ_VERB_DELETE), apigen.CoreEntityType_CORE_ENTITY_ASSET, assetID))
	})
}

func createAssetDirectoryForTest(s *Service, spaceID, parentID uint64, key string, author int64) apigen.AssetDirectory {
	ctx := context.Background()
	var d apigen.AssetDirectory
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY)
		if err != nil {
			return err
		}
		meta := valueMeta(u.Seq, author, apigen.AuthzVerb_AUTHZ_VERB_CREATE)
		d = apigen.AssetDirectory{ID: id, SpaceID: spaceID, Key: key, ParentID: parentRef(parentID)}
		return q.Apply(ctx, u, pq.AssetDirectoryMutation(meta, d))
	})
	return d
}

func deleteAssetDirectoryForTest(s *Service, id uint64) {
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		return q.Apply(context.Background(), u, pq.DeleteMutation(valueMeta(u.Seq, 0, apigen.AuthzVerb_AUTHZ_VERB_DELETE), apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, id))
	})
}

func createVaultDirectoryForTest(s *Service, spaceID, parentID uint64, key string, author int64) *apigen.VaultDirectory {
	ctx := context.Background()
	var d *apigen.VaultDirectory
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY)
		if err != nil {
			return err
		}
		meta := valueMeta(u.Seq, author, apigen.AuthzVerb_AUTHZ_VERB_CREATE)
		d = &apigen.VaultDirectory{ID: id, SpaceID: spaceID, Key: key, ParentID: parentRef(parentID)}
		return q.Apply(ctx, u, pq.VaultDirectoryMutation(meta, d))
	})
	return d
}

func deleteVaultDirectoryForTest(s *Service, id uint64) {
	commitForTest(s, func(q *pq.Queries, u *WriteUpdate) error {
		return q.Apply(context.Background(), u, pq.DeleteMutation(valueMeta(u.Seq, 0, apigen.AuthzVerb_AUTHZ_VERB_DELETE), apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, id))
	})
}
