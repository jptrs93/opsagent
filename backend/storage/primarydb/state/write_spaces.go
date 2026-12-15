package state

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var allKinds = []apigen.MutationKind{pq.Create, pq.Update, pq.Delete}

func types() map[apigen.CoreEntityType]*Type {
	return map[apigen.CoreEntityType]*Type{
		apigen.CoreEntityType_CORE_ENTITY_SPACE:           spaceType(),
		apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY: vaultDirectoryType(),
		apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY: assetDirectoryType(),
		networkPolicyT:      networkPolicyType(),
		spaceDomainPolicyT:  spaceDomainPolicyType(),
		nodeAccessPolicyT:   nodeAccessPolicyType(),
		grantT:              grantType(),
		grantTemplateT:      grantTemplateType(),
		deploymentT:         deploymentType(),
		secretT:             secretType(),
		plainValueT:         plainValueType(),
		assetT:              assetType(),
		systemConfigT:       systemConfigType(),
		nodeT:               nodeType(),
		userT:               userType(),
		userInviteT:         userInviteType(),
		userRecoveryT:       userRecoveryType(),
		nodeInviteT:         nodeInviteType(),
		nodeProfileT:        nodeProfileType(),
		serviceAccountT:     serviceAccountType(),
		userSessionT:        userSessionType(),
		agentSessionT:       agentSessionType(),
		agentSessionInviteT: agentSessionInviteType(),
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
		// A create is checked in the system space: the new space has no id
		// to check against.
		Authorize: func(_ *View, a Access, c *Change) error {
			if !a.Can(apigen.AuthzVerb_AUTHZ_VERB_MANAGE, kSpace, 0, 0) {
				return apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_MANAGE, kSpace, ErrDenied)
			}
			if c.Kind != pq.Create && c.Before == nil {
				return apigen.NoAccess(view, kSpace, laws.ErrSpaceNotFound)
			}
			return nil
		},
	}
}
