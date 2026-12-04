package nodeaccesspolicies

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var InvalidErr = apigen.NewApiErr("Invalid node access policy", "invalid_node_access_policy", http.StatusBadRequest)
var NotFoundErr = apigen.NewApiErr("Node access policy not found", "node_access_policy_not_found", http.StatusNotFound)
var VersionConflictErr = apigen.NewApiErr("Node access policy was modified concurrently", "node_access_policy_version_conflict", http.StatusConflict)
var DuplicateNameErr = apigen.NewApiErr("A node access policy with this name already exists", "node_access_policy_duplicate_name", http.StatusConflict)
var SpaceNotFoundErr = apigen.NewApiErr("Node access policy names a space that does not exist", "node_access_policy_space_not_found", http.StatusNotFound)
var NodeNotFoundErr = apigen.NewApiErr("Node access policy names a node that does not exist", "node_access_policy_node_not_found", http.StatusNotFound)
var PlacementsInUseErr = apigen.NewApiErr("Node access policies must keep every placed deployment allowed", "node_access_policy_placements_in_use", http.StatusConflict)
var BuiltinErr = apigen.NewApiErr("A built-in node access policy can only be enabled or disabled", "node_access_policy_builtin", http.StatusConflict)
var AlwaysEnabledErr = apigen.NewApiErr("This built-in node access policy cannot be disabled", "node_access_policy_always_enabled", http.StatusConflict)

func invalidf(format string, args ...any) error {
	e := InvalidErr
	e.DisplayErr = "Invalid node access policy: " + fmt.Sprintf(format, args...)
	return e
}

func Normalize(policy *apigen.NodeAccessPolicy) error {
	if err := nodeaccess.Normalize(policy); err != nil {
		return invalidf("%s", err)
	}
	return nil
}

// RequireNormal refuses a policy that Normalize would change: a write states
// the policy as it is stored.
func RequireNormal(policy *apigen.NodeAccessPolicy) error {
	stated, err := policy.EncodeChecked()
	if err != nil {
		return invalidf("%s", err)
	}
	normal, err := apigen.DecodeNodeAccessPolicy(stated)
	if err != nil {
		return err
	}
	if err := Normalize(normal); err != nil {
		return err
	}
	if !bytes.Equal(normal.Encode(), stated) {
		return invalidf("the name has surrounding space, or a list is not in canonical form")
	}
	return nil
}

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
