package state

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const nodeReportedStatusT = apigen.CoreEntityType_CORE_ENTITY_NODE_REPORTED_STATUS

var (
	// ErrNodeStatusShape refuses a write of the group that is not one
	// version of the status a node states of its reconciliation.
	ErrNodeStatusShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_STATUS_SHAPE, errors.New("the write is not one version of the reported status of a node"))
	// ErrNodeStatusForm refuses a status that is not in its normal form.
	ErrNodeStatusForm = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_STATUS_FORM, errors.New("the status is not in its normal form"))
)

// nodeStatusForm reports whether a status a node states of its
// reconciliation is in its normal form: its failures in the order of their
// parts with no part twice, and the accounts its profile misses in order
// with none twice.
func nodeStatusForm(st *apigen.NodeReportedStatus) bool {
	ascending := func(a, b apigen.ReconcileFailure) int { return int(a.Part) - int(b.Part) }
	if !slices.IsSortedFunc(st.Failures, ascending) || len(slices.CompactFunc(slices.Clone(st.Failures), func(a, b apigen.ReconcileFailure) bool { return a.Part == b.Part })) != len(st.Failures) {
		return false
	}
	missing := st.Profile.Value.SshMissingAccounts
	return slices.IsSorted(missing) && len(slices.Compact(slices.Clone(missing))) == len(missing)
}

// nodeStatus is the pathway of the operation group of the status of a node.
// The write is one version of the status the node of its author, a member,
// states of its reconciliation: a create for the first version and an
// update for a later one, in its normal form (nodeStatusForm). The engine
// refuses a version that is not the one after the version the state holds,
// and a status that is the one the state holds.
func (s *Engine) nodeStatus(op Operation) (pathway, error) {
	if len(op.Mutations) == 0 {
		return nil, refused(malformed(apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS))
	}
	m := &op.Mutations[0]
	c := &Change{Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
	if len(op.Mutations) != 1 || c.Type != nodeReportedStatusT || c.Kind != pq.Create && c.Kind != pq.Update {
		return nil, c.refuse(ErrNodeStatusShape)
	}
	if c.ID == 0 || c.Version == 0 || (c.Kind == pq.Create) != (c.Version == 1) {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
	}
	if c.After == nil || c.After.Value.NodeReportedStatus == nil || c.After.Value.NodeReportedStatus.NodeID != c.ID {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
	}
	if err := valueRefusal(c); err != nil {
		return nil, err
	}
	stated := c.After.Value.NodeReportedStatus
	if !nodeStatusForm(stated) {
		return nil, c.refuse(ErrNodeStatusForm)
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		if op.Author.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		noAccess := func(cause error) error {
			return c.refuse(apigen.NoAccess(m.Verb(), kNode, cause))
		}
		if c.ID != op.Author.ID {
			return nil, noAccess(ErrNodeNotFound)
		}
		row, err := q.GetNodeRowByID(ctx, c.ID)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, noAccess(ErrNodeNotFound)
		}
		if err != nil {
			return nil, err
		}
		if !laws.NodeIsMember(&row.Event.Value) {
			return nil, noAccess(laws.ErrNodeNotMember)
		}
		held, err := q.LatestNodeReportedStatus(ctx, c.ID)
		if err != nil {
			return nil, err
		}
		version, err := q.StatusVersion(ctx, nodeReportedStatusT, c.ID)
		if err != nil {
			return nil, err
		}
		if c.Version != version+1 {
			return nil, c.refuse(ErrVersion)
		}
		if held != nil && bytes.Equal(held.Encode(), stated.Encode()) {
			return nil, c.refuse(ErrUnchanged)
		}
		return b.Apply(ctx, pq.NodeReportedStatusMutation(c.Version, stated)), nil
	}, nil
}
