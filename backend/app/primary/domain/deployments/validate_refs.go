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

// validateRefSpaces checks that every value a spec pins is in the
// deployment's space or the global space, from the rows as they are under the
// write lock. Secret values are never loaded. staged is the clone a move is
// about to write: a pin on it at version 1 is read from it and not from a row.
func validateRefSpaces(ctx context.Context, q *pq.Queries, spec *apigen.DeploymentSpec, spaceID uint64, staged *values.StagedClone) error {
	cfg := &apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: *spec}}
	stagedAt := func(t apigen.CoreEntityType, ref apigen.ValueRef) bool {
		return staged != nil && staged.Type == t && staged.ID == ref.ID && ref.Version == 1
	}
	for _, ref := range runtimeinputs.SecretRefs(cfg) {
		key, space := "", uint64(0)
		if stagedAt(apigen.CoreEntityType_CORE_ENTITY_SECRET, ref) {
			key, space = staged.Key, staged.SpaceID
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
		if stagedAt(apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, ref) {
			key, space = staged.Key, staged.SpaceID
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
		if stagedAt(apigen.CoreEntityType_CORE_ENTITY_ASSET, ref.Ref) {
			key, space = staged.Key, staged.SpaceID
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
