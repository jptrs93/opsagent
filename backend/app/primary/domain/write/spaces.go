package write

import (
	"context"
	"database/sql"
	"errors"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// ErrSpaceInvalid refuses a space whose name is empty or has surrounding
// space, and a write to a space every cluster starts with.
var ErrSpaceInvalid = errors.New("invalid space")

var allKinds = []apigen.MutationKind{pq.Create, pq.Update, pq.Delete}

func types(w *Writer) map[apigen.CoreEntityType]*Type {
	return map[apigen.CoreEntityType]*Type{
		apigen.CoreEntityType_CORE_ENTITY_SPACE:           spaceType(),
		apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY: vaultDirectoryType(),
		apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY: assetDirectoryType(),
		networkPolicyT:     networkPolicyType(),
		spaceDomainPolicyT: spaceDomainPolicyType(),
		nodeAccessPolicyT:  nodeAccessPolicyType(),
		grantT:             grantType(),
		grantTemplateT:     grantTemplateType(),
		deploymentT:        deploymentType(w),
		secretT:            secretType(),
		plainValueT:        plainValueType(),
		assetT:             assetType(),
		systemConfigT:      systemConfigType(w),
		nodeT:              nodeType(),
	}
}

func spaceType() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.Space == nil {
				return 0, false
			}
			return e.Value.Space.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			space, err := q.GetSpace(ctx, id)
			if errors.Is(err, sql.ErrNoRows) {
				return nil, nil
			}
			if err != nil {
				return nil, err
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Space: &space}}, nil
		},
		Shape: func(after *apigen.CoreEntity) error {
			if name := after.Value.Space.Name; name == "" || name != strings.TrimSpace(name) {
				return ErrSpaceInvalid
			}
			return nil
		},
		Change: func(_ *View, c *Change) error {
			if c.Kind != pq.Create && (c.ID == internaldeploy.SpaceID || c.ID == nodes.DefaultSpaceID) {
				return ErrSpaceInvalid
			}
			return nil
		},
		// A create is checked in the system space: the new space has no id
		// to check against.
		Authorize: func(_ *View, a Access, c *Change) error {
			if c.Kind == pq.Create {
				if !a.Can(create, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE, 0, 0) {
					return ErrDenied
				}
				return nil
			}
			return require(a, c, ErrSpaceNotFound, c.ID, c.ID, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SPACE)
		},
	}
}
