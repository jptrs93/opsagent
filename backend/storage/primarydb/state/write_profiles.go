package state

import (
	"context"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const nodeProfileT = apigen.CoreEntityType_CORE_ENTITY_NODE_PROFILE

// nodeProfileType is a node profile as a write takes it. A profile is the
// configuration of the machines of the nodes that reference it, so it is
// written with the permissions of the cluster.
func nodeProfileType() *Type {
	return &Type{
		Kinds: allKinds,
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.NodeProfile == nil {
				return 0, false
			}
			return e.Value.NodeProfile.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetNodeProfile(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NodeProfile: &row.Value}}, nil
		},
		Authorize: clusterPolicy(kCluster, laws.NodeProfileNotFoundErr),
	}
}

// profileChanged reports whether an update of a node changes the profile it
// references.
func profileChanged(c *Change) bool {
	return c.Before != nil && c.After != nil && c.Before.Value.Node.Profile != c.After.Value.Node.Profile
}
