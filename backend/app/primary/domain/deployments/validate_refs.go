package deployments

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func refOutsideSpace(valueSpace, spaceID uint64) bool {
	return valueSpace == internaldeploy.SpaceID || valueSpace != spaceID && valueSpace != nodes.DefaultSpaceID
}

// StagedValue is a value version that a write is about to make.
type StagedValue struct {
	Type    apigen.CoreEntityType
	Ref     apigen.ValueRef
	SpaceID uint64
	Key     string
}

// Staged is the value versions a write is about to make. A pin on one of
// them is read from it and not from a row.
type Staged []StagedValue

func (s Staged) at(t apigen.CoreEntityType, ref apigen.ValueRef) (StagedValue, bool) {
	for _, v := range s {
		if v.Type == t && v.Ref == ref {
			return v, true
		}
	}
	return StagedValue{}, false
}

// stagedClone is the clone a move is about to write, at its first version.
func stagedClone(c *values.StagedClone) Staged {
	if c == nil {
		return nil
	}
	return Staged{{Type: c.Type, Ref: apigen.ValueRef{ID: c.ID, Version: 1}, SpaceID: c.SpaceID, Key: c.Key}}
}

// validateRefSpaces checks that every value a spec pins is in the
// deployment's space or the global space, from the rows as they are under the
// write lock and from the value versions the write stages. Secret values are
// never loaded.
func validateRefSpaces(ctx context.Context, q *pq.Queries, spec *apigen.DeploymentSpec, spaceID uint64, staged Staged) error {
	cfg := &apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: *spec}}
	for _, ref := range runtimeinputs.SecretRefs(cfg) {
		key, space := "", uint64(0)
		if v, ok := staged.at(apigen.CoreEntityType_CORE_ENTITY_SECRET, ref); ok {
			key, space = v.Key, v.SpaceID
		} else {
			joined, err := q.GetSecretVersionJoined(ctx, ref)
			if errors.Is(err, sql.ErrNoRows) {
				return InvalidConfigErrf("unknown secret %s", ref)
			}
			if err != nil {
				return err
			}
			key, space = joined.Secret.Key, joined.Secret.SpaceID
		}
		if refOutsideSpace(space, spaceID) {
			e := SecretRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Secret %q lives in space %d and cannot be referenced from a deployment in space %d", key, space, spaceID)
			return e
		}
	}
	for _, ref := range runtimeinputs.PlainValueRefs(cfg) {
		key, space := "", uint64(0)
		if v, ok := staged.at(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref); ok {
			key, space = v.Key, v.SpaceID
		} else {
			joined, err := q.GetPlainValueVersionJoined(ctx, ref)
			if errors.Is(err, sql.ErrNoRows) {
				return InvalidConfigErrf("unknown plain value %s", ref)
			}
			if err != nil {
				return err
			}
			key, space = joined.PlainValue.Key, joined.PlainValue.SpaceID
		}
		if refOutsideSpace(space, spaceID) {
			e := PlainValueRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Plain value %q lives in space %d and cannot be referenced from a deployment in space %d", key, space, spaceID)
			return e
		}
	}
	for _, ref := range runtimeinputs.RequiredAssetRefs(cfg) {
		key, space := "", uint64(0)
		if v, ok := staged.at(apigen.CoreEntityType_CORE_ENTITY_ASSET, ref.Ref); ok {
			key, space = v.Key, v.SpaceID
		} else {
			version, err := q.GetAssetVersionJoined(ctx, ref.Ref)
			if errors.Is(err, sql.ErrNoRows) {
				return InvalidConfigErrf("asset %s not found", ref.Ref)
			}
			if err != nil {
				return err
			}
			key, space = version.Asset.Key, version.Asset.SpaceID
		}
		if refOutsideSpace(space, spaceID) {
			e := AssetRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Asset %q lives in space %d and cannot be referenced from a deployment in space %d", key, space, spaceID)
			return e
		}
	}
	return nil
}
