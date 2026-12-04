package write

import (
	"context"
	"errors"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var (
	// ErrNodeInvalid refuses a node whose name is empty or has surrounding
	// space.
	ErrNodeInvalid  = errors.New("invalid node")
	ErrNodeNotFound = errors.New("node not found")
)

const kNode = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE

// A node is made by an enrolment and written by the node and the primary. A
// write of a user changes its name, and moves a member between normal and
// draining. Every other field is fixed for it.
func nodeType() *Type {
	normal, draining := apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL, apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING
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
				return found(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &row.Event.Value}}, nil
		},
		Shape: func(after *apigen.CoreEntity) error {
			if name := after.Value.Node.Operator.Name; name == "" || name != strings.TrimSpace(name) {
				return ErrNodeInvalid
			}
			return nil
		},
		Change: func(_ *View, c *Change) error {
			before, after := c.Before.Value.Node, c.After.Value.Node
			fixed := *before
			fixed.Status = after.Status
			fixed.Operator.Name = after.Operator.Name
			if !equal(&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &fixed}}, c.After) {
				return ErrFixed
			}
			if after.Status == before.Status {
				return nil
			}
			if !nodes.IsMember(before) || after.Status != normal && after.Status != draining {
				return nodes.ErrNodeNotMember
			}
			if nodes.IsPrimary(before) {
				return nodes.ErrNodeIsPrimary
			}
			return nil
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
