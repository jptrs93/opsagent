package write

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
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
	e := v.Entity(t, id.Value)
	if e == nil {
		return notFound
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
	if c.Kind == pq.Create {
		return notFound
	}
	return otherSpace
}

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
		Shape: func(after *apigen.CoreEntity) error {
			p := of(after)
			if !values.ValidName(p.Fs.Key) || p.Fs.Key != strings.TrimSpace(p.Fs.Key) {
				return values.ErrNameInvalid
			}
			if p.SpaceID == 0 {
				return ErrSpaceNotFound
			}
			return nil
		},
		Change: func(_ *View, c *Change) error {
			if c.Kind == pq.Update && of(c.After).SpaceID != of(c.Before).SpaceID {
				return values.ErrSpaceMoveUnsupported
			}
			return nil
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
			return require(a, c, values.ErrNotFound, space, c.ID, kPlainValue)
		},
		Context: func(v *View, c *Change) error {
			p := of(c.After)
			if p == nil {
				return nil
			}
			return inDirectory(v, c, vaultDirectoryT, p.Fs.DirectoryID, p.SpaceID, values.ErrDirectoryNotFound, values.ErrSpaceMoveUnsupported)
		},
	}
}

// An asset is renamed, moved inside its space and deleted through a write.
// Its content is fixed: an upload makes the asset and each version of it.
func assetType() *Type {
	of := func(e *apigen.CoreEntity) *apigen.Asset {
		if e == nil {
			return nil
		}
		return e.Value.Asset
	}
	return &Type{
		Kinds: []apigen.MutationKind{pq.Update, pq.Delete},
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
		Shape: func(after *apigen.CoreEntity) error {
			a := of(after)
			if !assets.ValidAssetKey(a.Fs.Key) || a.Fs.Key != strings.TrimSpace(a.Fs.Key) {
				return assets.ErrAssetKeyInvalid
			}
			return nil
		},
		Change: func(_ *View, c *Change) error {
			if c.Kind != pq.Update {
				return nil
			}
			before, after := of(c.Before), of(c.After)
			if after.SpaceID != before.SpaceID {
				return assets.ErrSpaceMoveUnsupported
			}
			content := *before
			content.Fs = after.Fs
			if !equal(&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Asset: &content}}, c.After) {
				return ErrFixed
			}
			return nil
		},
		Authorize: func(_ *View, a Access, c *Change) error {
			var space uint64
			if before := of(c.Before); before != nil {
				space = before.SpaceID
			}
			return require(a, c, assets.ErrAssetNotFound, space, c.ID, kAsset)
		},
		Context: func(v *View, c *Change) error {
			a := of(c.After)
			if a == nil {
				return nil
			}
			return inDirectory(v, c, assetDirectoryT, a.Fs.DirectoryID, a.SpaceID, assets.ErrDirectoryNotFound, assets.ErrSpaceMoveUnsupported)
		},
	}
}

// A secret is deleted through a write. Its other writes seal a value and
// keep their own requests.
func secretType() *Type {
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
		Authorize: func(_ *View, a Access, c *Change) error {
			var space uint64
			if c.Before != nil {
				space = c.Before.Value.Secret.SpaceID
			}
			if err := require(a, c, values.ErrNotFound, space, c.ID, kSecret); err != nil {
				return err
			}
			if secrets.IsInternal(space, c.Before.Value.Secret.Fs.Key) {
				return secrets.ErrReservedName
			}
			return nil
		},
	}
}

// staged is the value versions the write makes. A plain value whose value
// the write changes takes the version after the one it is at.
func (v *View) staged() deployments.Staged {
	var out deployments.Staged
	for h, c := range v.changes {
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
		out = append(out, deployments.StagedValue{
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
	return append(details, deployments.Details(v.ctx, v.q, live, records)...)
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
