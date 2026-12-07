package state

import (
	"context"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	serviceAccountT  = apigen.CoreEntityType_CORE_ENTITY_SERVICE_ACCOUNT
	instanceSessionT = apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION

	kServiceAccount = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SERVICE_ACCOUNT
	runAs           = apigen.AuthzVerb_AUTHZ_VERB_RUN_AS
)

// serviceAccountType is a service account as a write takes it. An account
// is in no space: its permissions are those of its kind in space 0, on the
// account itself, so a rule may name single accounts.
func serviceAccountType() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.ServiceAccount == nil {
				return 0, false
			}
			return e.Value.ServiceAccount.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetServiceAccount(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{ServiceAccount: &row.Value}}, nil
		},
		Authorize: clusterPolicy(kServiceAccount, laws.ServiceAccountNotFoundErr),
	}
}
