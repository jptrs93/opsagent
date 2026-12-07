package state

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/hex"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	secretT         = apigen.CoreEntityType_CORE_ENTITY_SECRET
	plainValueT     = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	assetT          = apigen.CoreEntityType_CORE_ENTITY_ASSET
	vaultDirectoryT = apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY
	assetDirectoryT = apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY
	systemConfigT   = apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG

	kSecret     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET
	kPlainValue = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE
	kAsset      = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_ASSET
)

// inDirectory is the rule that the directory of a value is a directory of
// its space.
func inDirectory(v *View, c *Change, t apigen.CoreEntityType, id apigen.Maybe[uint64], space uint64, notFound, otherSpace error) error {
	if !id.Present {
		return nil
	}
	at := apigen.At{}.F(2).F(2)
	e := v.Entity(t, id.Value)
	if e == nil {
		return apigen.NoAccess(view, kindOfDirectory[t], notFound, at)
	}
	in := uint64(0)
	if t == vaultDirectoryT {
		in = e.Value.VaultDirectory.SpaceID
	} else {
		in = e.Value.AssetDirectory.SpaceID
	}
	if in == space {
		return nil
	}
	law := apigen.LawPlainValueDirectoryInSpace
	switch c.Type {
	case assetT:
		law = apigen.LawAssetDirectoryInSpace
	case secretT:
		law = apigen.LawSecretDirectoryInSpace
	}
	if c.Kind == pq.Create {
		return apigen.Breaks(law, notFound, at)
	}
	return apigen.Breaks(law, otherSpace, at)
}

var kindOfDirectory = map[apigen.CoreEntityType]apigen.AuthzEntityKind{vaultDirectoryT: kPlainValue, assetDirectoryT: kAsset}

// A plain value is written whole. The reducer gives it the value version
// after the one it is at when the write changes its value, and a write that
// changes its key or its directory alone keeps the value version.
func plainValueType() *Type {
	of := func(e *apigen.CoreEntity) *apigen.PlainValue {
		if e == nil {
			return nil
		}
		return e.Value.PlainValue
	}
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.PlainValue == nil {
				return 0, false
			}
			return e.Value.PlainValue.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetPlainValueRowByID(ctx, id)
			if errors.Is(err, sql.ErrNoRows) {
				return nil, nil
			}
			if err != nil {
				return nil, err
			}
			version, err := q.GetPlainValueVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion})
			if err != nil {
				return nil, err
			}
			p := pq.PlainValueEntity(row, version)
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{PlainValue: &p}}, nil
		},
		Authorize: func(_ *View, a Access, c *Change) error {
			p := of(c.After)
			if p == nil {
				p = of(c.Before)
			}
			var space uint64
			if p != nil {
				space = p.SpaceID
			}
			return require(a, c, laws.ErrValueNotFound, space, c.ID, kPlainValue)
		},
		Context: func(v *View, c *Change) error {
			p := of(c.After)
			if p == nil {
				return nil
			}
			return inDirectory(v, c, vaultDirectoryT, p.Fs.DirectoryID, p.SpaceID, laws.ErrVaultDirectoryNotFound, laws.ErrValueSpaceMoveUnsupported)
		},
	}
}

// An asset is written whole. Its content is the bytes the content store
// holds under its storage key: an upload stores them first, and a create or
// an update that names other content names a row of the store with the hash
// and the size the asset states. The reducer gives the asset the value
// version after the one it is at when the write changes its content, and a
// write that changes its key or its directory alone keeps the value version.
func assetType() *Type {
	of := func(e *apigen.CoreEntity) *apigen.Asset {
		if e == nil {
			return nil
		}
		return e.Value.Asset
	}
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.Asset == nil {
				return 0, false
			}
			return e.Value.Asset.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetAssetRowByID(ctx, id)
			if errors.Is(err, sql.ErrNoRows) {
				return nil, nil
			}
			if err != nil {
				return nil, err
			}
			version, err := q.GetAssetVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion})
			if err != nil {
				return nil, err
			}
			a := pq.AssetEntity(row, version)
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Asset: &a}}, nil
		},
		Authorize: func(_ *View, a Access, c *Change) error {
			asset := of(c.Before)
			if asset == nil {
				asset = of(c.After)
			}
			var space uint64
			if asset != nil {
				space = asset.SpaceID
			}
			return require(a, c, laws.ErrAssetNotFound, space, c.ID, kAsset)
		},
		Context: func(v *View, c *Change) error {
			a := of(c.After)
			if a == nil {
				return nil
			}
			directory := inDirectory(v, c, assetDirectoryT, a.Fs.DirectoryID, a.SpaceID, laws.ErrAssetDirectoryNotFound, laws.ErrAssetSpaceMoveUnsupported)
			var access *apigen.AccessError
			if errors.As(directory, &access) {
				return directory
			}
			if before := of(c.Before); before == nil || !sameContent(before, a) {
				if err := contentStored(v, a); err != nil {
					return err
				}
			}
			return directory
		},
	}
}

func sameContent(a, b *apigen.Asset) bool {
	return a.StorageKey == b.StorageKey && a.SizeBytes == b.SizeBytes && bytes.Equal(a.Sha256, b.Sha256)
}

// contentStored is the rule of the group on the content an asset names: the
// content store holds a row of the storage key, with the hash and the size
// the asset states. The store is outside the state. A row that an upload
// has not finished holds no hash.
func contentStored(v *View, a *apigen.Asset) error {
	row, err := v.q.GetAssetStoreRowByID(v.ctx, a.StorageKey)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		panic(fmt.Sprintf("GetAssetStoreRowByID: %v", err))
	}
	if err != nil || row.Sha256 != hex.EncodeToString(a.Sha256) || row.SizeBytes != int64(a.SizeBytes) {
		return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_ASSET_CONTENT_NOT_STORED, laws.ErrAssetContentMissing)
	}
	return nil
}

// A secret is deleted through a write of the group of entity writes. The
// state holds a secret with its sealed value, which no author states, so a
// create and an update are writes of the groups of a secret, whose pathways
// bring the stated secret to the form of the state (write_secrets.go). A
// secret of an internal name is the primary's own.
func secretType() *Type {
	of := func(e *apigen.CoreEntity) *apigen.Secret {
		if e == nil {
			return nil
		}
		return e.Value.Secret
	}
	return &Type{
		Kinds: []apigen.MutationKind{pq.Delete},
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.Secret == nil {
				return 0, false
			}
			return e.Value.Secret.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetSecretRowByID(ctx, id)
			if errors.Is(err, sql.ErrNoRows) {
				return nil, nil
			}
			if err != nil {
				return nil, err
			}
			version, err := q.GetSecretVersion(ctx, apigen.ValueRef{ID: row.ID, Version: row.ValueVersion})
			if err != nil {
				return nil, err
			}
			s := pq.SecretEntity(row, version)
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Secret: &s}}, nil
		},
		Authorize: func(v *View, a Access, c *Change) error {
			before, after := of(c.Before), of(c.After)
			secret := before
			if secret == nil {
				secret = after
			}
			var space uint64
			if secret != nil {
				space = secret.SpaceID
			}
			if err := require(a, c, laws.ErrValueNotFound, space, c.ID, kSecret); err != nil {
				return err
			}
			// An author that states the value of a new secret knows it.
			if c.Kind == pq.Create && !a.Can(reveal, kSecret, space, 0) {
				return apigen.NoAccess(reveal, kSecret, ErrDenied)
			}
			if v.byPrimary() {
				return nil
			}
			for _, s := range []*apigen.Secret{before, after} {
				if s != nil && laws.SecretIsInternal(s.SpaceID, s.Fs.Key) {
					return laws.ErrSecretReservedName
				}
			}
			return nil
		},
		Context: func(v *View, c *Change) error {
			s := of(c.After)
			if s == nil {
				return nil
			}
			return inDirectory(v, c, vaultDirectoryT, s.Fs.DirectoryID, s.SpaceID, laws.ErrVaultDirectoryNotFound, laws.ErrValueSpaceMoveUnsupported)
		},
	}
}

func sameSealed(a, b apigen.Maybe[apigen.SealedSecret]) bool {
	return a.Present == b.Present && a.Value.SmkVersion == b.Value.SmkVersion && bytes.Equal(a.Value.Ciphertext, b.Value.Ciphertext) && bytes.Equal(a.Value.Nonce, b.Value.Nonce)
}

// staged is the value versions the write makes. A plain value whose value
// the write changes takes the version after the one it is at, and so does a
// secret whose value the write states.
func (v *View) staged() Staged {
	var out Staged
	for h, c := range v.changes {
		if h.Type == secretT && c.Kind == pq.Update && c.Before != nil {
			after := c.After.Value.Secret
			if len(after.Value) == 0 && sameSealed(after.Sealed, c.Before.Value.Secret.Sealed) {
				continue
			}
			row, err := v.q.GetSecretRowByID(v.ctx, h.ID)
			if err != nil {
				panic(fmt.Sprintf("GetSecretRowByID: %v", err))
			}
			out = append(out, StagedValue{
				Type: secretT, Ref: apigen.ValueRef{ID: h.ID, Version: row.ValueVersion + 1}, SpaceID: after.SpaceID, Key: after.Fs.Key,
			})
			continue
		}
		if h.Type != plainValueT || c.Kind != pq.Update || c.Before == nil {
			continue
		}
		before, after := c.Before.Value.PlainValue, c.After.Value.PlainValue
		if before.Value == after.Value {
			continue
		}
		row, err := v.q.GetPlainValueRowByID(v.ctx, h.ID)
		if err != nil {
			panic(fmt.Sprintf("GetPlainValueRowByID: %v", err))
		}
		out = append(out, StagedValue{
			Type: plainValueT, Ref: apigen.ValueRef{ID: h.ID, Version: row.ValueVersion + 1}, SpaceID: after.SpaceID, Key: after.Fs.Key,
		})
	}
	return out
}

// pinned is the subject of the refusal of a delete of a value that a
// deployment or the cluster settings pin.
var pinned = map[apigen.CoreEntityType]string{
	secretT:     "Secret",
	plainValueT: "Plain value",
	assetT:      "Asset",
}

// pinDetails names the referrers of a value: the fields of the cluster
// settings, then the deployments.
func (v *View) pinDetails(k laws.Key, referrers []laws.Holder) []string {
	var details []string
	var records []*apigen.DeploymentRecord
	live := v.live()
	for _, h := range referrers {
		switch h.Type {
		case deploymentT:
			records = append(records, live.Deployments[h.ID])
		case systemConfigT:
			details = append(details, v.settingsDetails(k)...)
		}
	}
	return append(details, Details(v.ctx, v.q, live, records)...)
}

func (v *View) settingsDetails(k laws.Key) []string {
	config := v.Entity(systemConfigT, pq.SystemConfigEntityID).Value.SystemConfig
	var out []string
	add := func(field string) {
		line := "cluster settings (" + field + ")"
		for _, have := range out {
			if have == line {
				return
			}
		}
		out = append(out, line)
	}
	switch k.Type {
	case secretT:
		for _, ref := range config.Settings.SecretRefs() {
			if ref.Ref.Present && ref.Ref.Value.Valid() && ref.Ref.Value.SecretID == k.A {
				add(ref.Field)
			}
		}
	case plainValueT:
		for _, ref := range config.Settings.PlainValueRefs() {
			if ref.Ref != nil && ref.Ref.Valid() && ref.Ref.PlainValueID == k.A {
				add(ref.Field)
			}
		}
	}
	return out
}
