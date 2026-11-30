package deployments

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/runtimeinputs"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// In-lock locality checks use current database metadata, including space moves
// since the request's pre-lock validation. Secret values are never loaded.
func validateRefSpaces(ctx context.Context, q *pq.Queries, spec *apigen.DeploymentSpec, spaceID uint64) error {
	cfg := &apigen.DeploymentRecord{Deployment: apigen.Deployment{Spec: *spec}}
	for _, ref := range runtimeinputs.SecretRefs(cfg) {
		joined, err := q.GetSecretVersionJoined(ctx, ref)
		if errors.Is(err, sql.ErrNoRows) {
			return InvalidConfigErrf("unknown secret %s", ref)
		}
		if err != nil {
			return err
		}
		secret := joined.Secret
		if secret.SpaceID == internaldeploy.SpaceID || secret.SpaceID != spaceID && secret.SpaceID != nodes.DefaultSpaceID {
			e := SecretRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Secret %q lives in space %d and cannot be referenced from a deployment in space %d", secret.Key, secret.SpaceID, spaceID)
			return e
		}
	}
	for _, ref := range runtimeinputs.PlainValueRefs(cfg) {
		joined, err := q.GetPlainValueVersionJoined(ctx, ref)
		if errors.Is(err, sql.ErrNoRows) {
			return InvalidConfigErrf("unknown plain value %s", ref)
		}
		if err != nil {
			return err
		}
		plainValue := joined.PlainValue
		if plainValue.SpaceID == internaldeploy.SpaceID || plainValue.SpaceID != spaceID && plainValue.SpaceID != nodes.DefaultSpaceID {
			e := PlainValueRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Plain value %q lives in space %d and cannot be referenced from a deployment in space %d", plainValue.Key, plainValue.SpaceID, spaceID)
			return e
		}
	}
	for _, ref := range runtimeinputs.RequiredAssetRefs(cfg) {
		version, err := q.GetAssetVersionJoined(ctx, ref.Ref)
		if errors.Is(err, sql.ErrNoRows) {
			return InvalidConfigErrf("asset %s not found", ref.Ref)
		}
		if err != nil {
			return err
		}
		if version.Asset.SpaceID == internaldeploy.SpaceID || version.Asset.SpaceID != spaceID && version.Asset.SpaceID != nodes.DefaultSpaceID {
			e := AssetRefOutsideSpaceErr
			e.DisplayErr = fmt.Sprintf("Asset %q lives in space %d and cannot be referenced from a deployment in space %d", version.Asset.Key, version.Asset.SpaceID, spaceID)
			return e
		}
	}
	return nil
}
