package state

import (
	"bytes"
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var (
	// ErrNodeReportShape refuses a write of the group that is not one update
	// of a node.
	ErrNodeReportShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_REPORT_SHAPE, errors.New("the write is not one update of a node"))
	// ErrNodeReportChangesMore refuses a report that changes another field
	// of the node than what the node reads of itself.
	ErrNodeReportChangesMore = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_REPORT_CHANGES_MORE, errors.New("the report changes more of the node than what the node reads of itself"))
	// ErrNodeReportForm refuses a report that is not in its normal form.
	ErrNodeReportForm = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_REPORT_FORM, errors.New("what the node states of itself is not in its normal form"))
	// ErrNodeReportUnderlayFamily refuses an underlay address of another
	// address family than the other members have.
	ErrNodeReportUnderlayFamily = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_REPORT_UNDERLAY_FAMILY, errors.New("the underlay address is of another address family than the other members"))
)

// nodeReport is the pathway of the operation group of the report of a node.
// The write is one update of the node of its author, a member, that states
// what the node reads of itself in its normal form (reportedForm): its
// underlay address, its WireGuard public key, its host addresses, its
// architecture, its capacity and the release of its agent. It changes nothing
// else, and its underlay address is of the address family of the other
// members. A node reads its entity and its version from its
// projection, so a node written since then refuses the report as stale.
func (s *Engine) nodeReport(op Operation) (pathway, error) {
	if len(op.Mutations) == 0 {
		return nil, refused(malformed(apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS))
	}
	m := &op.Mutations[0]
	c := &Change{Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
	if len(op.Mutations) != 1 || c.Type != nodeT || c.Kind != pq.Update {
		return nil, c.refuse(ErrNodeReportShape)
	}
	if c.ID == 0 || c.Version < 2 {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
	}
	if c.After == nil || c.After.Value.Node == nil || c.After.Value.Node.ID != c.ID {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
	}
	if err := valueRefusal(c); err != nil {
		return nil, err
	}
	stated := *c.After.Value.Node
	if !reportedForm(&stated.Reported) {
		return nil, c.refuse(ErrNodeReportForm)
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
		held := row.Event.Value
		if !laws.NodeIsMember(&held) {
			return nil, noAccess(laws.ErrNodeNotMember)
		}
		if c.Version != row.Event.Meta.Authorship.Version+1 {
			return nil, c.refuse(ErrVersion)
		}
		if sameNode(c, held) {
			return nil, c.refuse(ErrUnchanged)
		}
		want := held
		want.Reported.UnderlayAddress = stated.Reported.UnderlayAddress
		want.Reported.WgPublicKey = stated.Reported.WgPublicKey
		want.Reported.HostAddresses = stated.Reported.HostAddresses
		want.Reported.Architecture = stated.Reported.Architecture
		want.Reported.Capacity = stated.Reported.Capacity
		want.Reported.Agent = stated.Reported.Agent
		if !sameNode(c, want) {
			return nil, c.refuse(ErrNodeReportChangesMore)
		}
		if fits, err := underlayFamilyFits(ctx, q, c.ID, stated.Reported.UnderlayAddress); err != nil {
			return nil, err
		} else if !fits {
			return nil, c.refuse(ErrNodeReportUnderlayFamily)
		}
		return b.Apply(ctx, pq.NodeMutation(pq.Update, &stated)), nil
	}, nil
}

// sameNode reports whether the node a write states is want.
func sameNode(c *Change, want apigen.Node) bool {
	entity := apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Node: &want}}
	return bytes.Equal(entity.EncodeUnchecked(), c.After.EncodeUnchecked())
}
