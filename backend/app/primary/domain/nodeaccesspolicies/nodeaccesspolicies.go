package nodeaccesspolicies

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func ByID(q *pq.Queries, id uint64) *pq.NodeAccessPolicyEvent {
	row, err := q.GetNodeAccessPolicy(context.Background(), id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	if err != nil {
		panic(err)
	}
	return row
}

func view(id uint64, policy apigen.NodeAccessPolicy) *pq.NodeAccessPolicyEvent {
	policy.ID = id
	return &pq.NodeAccessPolicyEvent{NodeAccessPolicyID: id, Value: policy}
}

func EnsureBuiltins(store *state.Engine) error {
	ctx := context.Background()
	return state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		rows, err := q.ListNodeAccessPolicies(ctx)
		if err != nil {
			return err
		}
		held := map[apigen.NodeAccessBuiltin]*pq.NodeAccessPolicyEvent{}
		for _, row := range rows {
			held[row.Value.Builtin] = row
		}
		var mutations []pq.Mutation
		for _, want := range nodeaccess.Builtins() {
			prev := held[want.Builtin]
			if prev == nil {
				id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY)
				if err != nil {
					return err
				}
				mutations = append(mutations, view(id, want).Mutation(pq.Create))
				continue
			}
			want.Disabled = prev.Value.Disabled && want.Builtin != apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_SYSTEM
			if nodeaccess.SameDefinition(prev.Value, want) && prev.Value.Disabled == want.Disabled {
				continue
			}
			mutations = append(mutations, view(prev.NodeAccessPolicyID, want).Mutation(pq.Update))
		}
		if len(mutations) == 0 {
			return nil
		}
		b.Apply(ctx, mutations...)
		return nil
	})
}
