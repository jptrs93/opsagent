package state

import (
	"context"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var (
	ErrNodeNotFound = errors.New("node not found")
)

const kNode = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE

// A node is made by an enrolment and written by the node and the primary. A
// write of a user changes its name, and moves a member between normal and
// draining. Every other field is fixed for it.
func nodeType() *Type {
	return &Type{
		Kinds: []apigen.MutationKind{pq.Update},
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.Node == nil {
				return 0, false
			}
			return e.Value.Node.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetNodeRowByID(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &row.Event.Value}}, nil
		},
		Authorize: func(_ *View, a Access, c *Change) error {
			if c.Before == nil || !a.NodeVisible(c.ID) {
				return ErrNodeNotFound
			}
			if !a.Can(update, kNode, 0, c.ID) {
				return ErrDenied
			}
			return nil
		},
	}
}
