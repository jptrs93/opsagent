package state

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/lib/wgkey"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	nodeEnrollmentRequested = apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_ENROLLMENT_REQUESTED
	nodeInviteT             = apigen.CoreEntityType_CORE_ENTITY_NODE_INVITE
)

var (
	// ErrNodeEnrollmentShape refuses a write that is not one create of a
	// node.
	ErrNodeEnrollmentShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_SHAPE, errors.New("the write is not one create of a node"))
	// ErrNodeEnrollmentForm refuses a node that is not a request for
	// enrolment in its normal form.
	ErrNodeEnrollmentForm = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_FORM, errors.New("the node is not a request for enrolment in its normal form"))
	// ErrNodeInviteClosed refuses a request whose invite is revoked, is past
	// its expiry or has made as many nodes as it may.
	ErrNodeInviteClosed = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_INVITE_CLOSED, errors.New("the node invite is revoked, expired or used up"))
	// ErrNodeUnderlayFamily refuses an underlay address of another address
	// family than the members of the cluster have.
	ErrNodeUnderlayFamily = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_NODE_ENROLLMENT_UNDERLAY_FAMILY, errors.New("the underlay address is of another address family than the cluster"))
	// ErrNodeIdentifierTaken is the cause of a create of a node whose
	// identifier another node has.
	ErrNodeIdentifierTaken = errors.New("a node with this identifier exists")
)

// valueRefusal is the refusal of a mutation whose entity is not of its type
// or breaks a value law, and nil for one that breaks nothing.
func valueRefusal(c *Change) error {
	check := c.After.CheckValue()
	if len(check.NotOfType) > 0 {
		return c.refuse(&apigen.MalformedError{Reason: apigen.MalformedReason_MALFORMED_REASON_VALUE_TYPE, Paths: check.NotOfType, Cause: ErrShape})
	}
	if len(check.Laws) == 0 {
		return nil
	}
	refusal := &OperationError{Complete: true}
	for _, v := range check.Laws {
		law := v.Law.Law()
		refusal.Refusals = append(refusal.Refusals, Refusal{Index: c.Index, Type: c.Type,
			Err: &apigen.LawError{Law: law, Paths: v.Paths, Cause: fmt.Errorf("%w: %v", ErrValue, law)}})
	}
	return refusal
}

// reportedForm reports whether what a node states of itself is in its
// normal form: an underlay address that is not an IPv4 address mapped into
// IPv6, a WireGuard key in its canonical encoding, its host addresses in
// their canonical form, and its architecture and its capacity.
func reportedForm(r *apigen.NodeReported) bool {
	underlay := r.UnderlayAddress.Addr()
	key, err := wgkey.ValidatePublic(r.WgPublicKey)
	return underlay.IsValid() && !underlay.Is4In6() &&
		err == nil && key == r.WgPublicKey &&
		slices.EqualFunc(r.HostAddresses, apigen.CanonicalAddresses(r.HostAddresses),
			func(a, b apigen.IpAddress) bool { return a.Addr() == b.Addr() }) &&
		r.Architecture.Present && r.Capacity.Present && r.Agent.Present
}

// enrollmentForm reports whether the node is a request for enrolment in its
// normal form, as the invite states it: the status enrolment requested, the
// identifier as its name, the role of a worker alone, no time of enrolment,
// the invite that authors the write, no software wanted and no profile, and
// what the machine states of itself in its normal form (reportedForm).
func enrollmentForm(n *apigen.Node, invite uint64) bool {
	return n.Status == nodeEnrollmentRequested && !n.Software.Present && !n.Profile.Present &&
		n.Operator.Name == n.Reported.Identifier &&
		slices.Equal(n.Operator.Roles, []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_SECONDARY}) &&
		!n.Operator.EnrolledTime.Present &&
		n.Invite.Present && n.Invite.Value == invite &&
		reportedForm(&n.Reported)
}

// underlayFamilyFits reports whether the underlay address a node states is
// of the address family of every other member.
func underlayFamilyFits(ctx context.Context, q *pq.Queries, node uint64, underlay apigen.IpAddress) (bool, error) {
	members, err := q.ListNodeRows(ctx, pq.MemberNodeStatuses)
	if err != nil {
		return false, err
	}
	family := underlay.Addr().Unmap().BitLen()
	for _, member := range members {
		if member.Event.NodeID == node {
			continue
		}
		if addr := member.Event.Value.Reported.UnderlayAddress.Addr(); addr.IsValid() && addr.Unmap().BitLen() != family {
			return false, nil
		}
	}
	return true, nil
}

// inviteOpen reports whether the invite makes another node at now.
func inviteOpen(invite *apigen.NodeInvite, at int64) bool {
	return !invite.RevokedAt.Present &&
		(!invite.ExpiresAt.Present || at < invite.ExpiresAt.Value.UnixMilli()) &&
		(!invite.MaxUses.Present || invite.Uses < invite.MaxUses.Value)
}

// nodeEnrollmentRequest is the pathway of the operation group of the request
// of a machine for enrolment, which a node invite authors. The write is one
// create of a node:
//
//   - in the normal form of a request (enrollmentForm);
//   - by an invite that is open: not revoked, before its expiry, and with
//     fewer nodes made than it may make;
//   - with an identifier and a name that no node has, so a machine makes one
//     request, and a machine whose request was closed makes no other;
//   - with an underlay address of the address family of the members.
//
// The primary counts the node against the invite in its own event of the
// block (invitesUsed).
func (s *Engine) nodeEnrollmentRequest(op Operation) (pathway, error) {
	if len(op.Mutations) == 0 {
		return nil, refused(malformed(apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS))
	}
	m := &op.Mutations[0]
	c := &Change{Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
	if len(op.Mutations) != 1 || c.Type != nodeT || c.Kind != pq.Create {
		return nil, c.refuse(ErrNodeEnrollmentShape)
	}
	if c.ID != 0 || c.Version != 1 {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
	}
	if c.After == nil || c.After.Value.Node == nil || c.After.Value.Node.ID != 0 {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
	}
	if err := valueRefusal(c); err != nil {
		return nil, err
	}
	stated := *c.After.Value.Node
	if !enrollmentForm(&stated, op.Author.ID) {
		return nil, c.refuse(ErrNodeEnrollmentForm)
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		if op.Author.Kind != apigen.AuthorKind_AUTHOR_KIND_NODE_INVITE {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		invite, err := q.GetNodeInvite(ctx, op.Author.ID)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		if err != nil {
			return nil, err
		}
		if !inviteOpen(&invite.Invite, b.Now().UnixMilli()) {
			return nil, c.refuse(ErrNodeInviteClosed)
		}
		if _, err := q.GetNodeRowByIdentifier(ctx, stated.Reported.Identifier); err == nil {
			return nil, c.refuse(apigen.Breaks(apigen.LawNodeNodeIdentifier, ErrNodeIdentifierTaken, apigen.At{}.F(5).F(1)))
		} else if !errors.Is(err, sql.ErrNoRows) {
			return nil, err
		}
		named, err := q.CountNodesWithName(ctx, stated.Operator.Name, 0)
		if err != nil {
			return nil, err
		}
		if named > 0 {
			return nil, c.refuse(apigen.Breaks(apigen.LawNodeNodeName, laws.ErrDuplicateNodeName, apigen.At{}.F(4).F(1)))
		}
		if fits, err := underlayFamilyFits(ctx, q, 0, stated.Reported.UnderlayAddress); err != nil {
			return nil, err
		} else if !fits {
			return nil, c.refuse(ErrNodeUnderlayFamily)
		}
		row, err := q.NewNode(ctx, stated)
		if err != nil {
			return nil, err
		}
		return b.Apply(ctx, pq.NodeMutation(pq.Create, &row.Event.Value)), nil
	}, nil
}

// invitesUsed is the rule of the primary on the nodes and the agent
// sessions an operation created: one that an invite made is counted against
// the invite. It runs in the events of the primary, after the events of the
// operation.
func (s *Engine) invitesUsed(ctx context.Context, q *pq.Queries, b *Block, written []apigen.Applied) {
	for i := range written {
		m := &written[i].Mutation
		if m.Kind() != pq.Create {
			continue
		}
		switch v := &m.Entity().Value; {
		case v.Node != nil && v.Node.Invite.Present:
			id := v.Node.Invite.Value
			row, err := q.GetNodeInvite(ctx, id)
			if err != nil {
				s.fatal(ctx, fmt.Errorf("the invite %d of the node %d: %w", id, m.EntityID(), err))
			}
			row.Invite.Uses++
			b.Apply(ctx, pq.NodeInviteMutation(pq.Update, id, row.Invite))
		case v.AgentSession != nil && v.AgentSession.Invite.Present:
			id := v.AgentSession.Invite.Value
			row, err := q.GetAgentSessionInvite(ctx, id)
			if err != nil {
				s.fatal(ctx, fmt.Errorf("the invite %d of the agent session %d: %w", id, m.EntityID(), err))
			}
			row.Invite.Uses++
			b.Apply(ctx, pq.AgentSessionInviteMutation(pq.Update, id, row.Invite))
		}
	}
}
