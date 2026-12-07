package state

import (
	"context"
	"database/sql"
	"errors"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const agentSessionInviteT = apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE

// AgentSessionInviteMaxTTL is the longest an agent session invite may stay
// open from the time of the block that creates it. The dialog offers 365
// days, and the day beyond is for the clock of the browser.
const AgentSessionInviteMaxTTL = 366 * 24 * time.Hour

var (
	// ErrAgentSessionRequestShape refuses a write that is not one create of
	// an agent session.
	ErrAgentSessionRequestShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_SHAPE, errors.New("the write is not one create of an agent session"))
	// ErrAgentSessionRequestForm refuses an agent session that is not a
	// request in its normal form, of the user of the invite.
	ErrAgentSessionRequestForm = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_FORM, errors.New("the agent session is not a request of the user of the invite in its normal form"))
	// ErrAgentSessionInviteClosed refuses a request whose invite is revoked,
	// is past its expiry or has made as many requests as it may.
	ErrAgentSessionInviteClosed = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_INVITE_CLOSED, errors.New("the agent session invite is revoked, expired or used up"))
	// ErrAgentSessionRequestPending refuses a request while another request
	// of the user waits for an approval and has not expired.
	ErrAgentSessionRequestPending = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_PENDING, errors.New("a request for an agent session of the user waits for an approval"))
	// ErrAgentSessionIDTaken is the cause of a create of an agent session
	// whose session id another session has.
	ErrAgentSessionIDTaken = errors.New("an agent session with this session id exists")

	ErrAgentSessionInviteNotFound = errors.New("agent session invite not found")
)

// agentSessionInviteType is an agent session invite as a write takes it. A
// user creates an invite for itself, in the group of entity writes, and
// revokes one of its own. An agent session and a service account write
// none. The expiry a create states is at most AgentSessionInviteMaxTTL after
// the time of its block.
func agentSessionInviteType() *Type {
	return &Type{
		Kinds: []apigen.MutationKind{pq.Create},
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.AgentSessionInvite == nil {
				return 0, false
			}
			return e.Value.AgentSessionInvite.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetAgentSessionInvite(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AgentSessionInvite: &row.Invite}}, nil
		},
		Authorize: func(v *View, _ Access, c *Change) error {
			if c.Kind == pq.Create {
				if !v.owns(c.After.Value.AgentSessionInvite.UserID) {
					return apigen.NoAccess(create, kUser, ErrDenied)
				}
				return nil
			}
			if c.Before == nil {
				return apigen.NoAccess(view, kUser, ErrAgentSessionInviteNotFound)
			}
			user := c.Before.Value.AgentSessionInvite.UserID
			if v.owns(user) {
				return nil
			}
			if v.author.User() != user {
				return apigen.NoAccess(view, kUser, ErrAgentSessionInviteNotFound)
			}
			return apigen.NoAccess(update, kUser, ErrDenied)
		},
		Context: func(v *View, c *Change) error {
			if c.Kind == pq.Create && c.After.Value.AgentSessionInvite.ExpiresAt.After(v.now.Add(AgentSessionInviteMaxTTL)) {
				return apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_AGENT_SESSION_INVITE_FORM, laws.ErrAgentSessionInviteForm)
			}
			return nil
		},
	}
}

// requestForm reports whether the agent session is a request in its normal
// form, as the invite states it: the status pending, a session id, an
// approval code, no approval time, no token, a user and the invite that
// authors the write.
func requestForm(s *apigen.AgentSession, invite uint64) bool {
	return s.Status == agentPending && s.SessionID != "" && s.UserID != 0 &&
		s.ApprovalCode.Present && s.ApprovalCode.Value != "" &&
		!s.ApprovedAt.Present && !s.Token.Present &&
		s.Invite.Present && s.Invite.Value == invite
}

// requestExpired reports whether a pending request made at createdAt can no
// longer be approved at at.
func requestExpired(createdAt, at int64) bool {
	return at-createdAt >= AgentSessionPendingTTL.Milliseconds()
}

// agentSessionRequest is the pathway of the operation group of the request
// of an agent for a session, which an agent session invite authors. The
// write is one create of an agent session:
//
//   - in the normal form of a request (requestForm), of the user of the
//     invite;
//   - by an invite that is open: not revoked, before its expiry, and with
//     fewer requests made than it may make;
//   - with a session id that no session has;
//   - while no other request of the user waits for an approval, where a
//     request that has expired does not count.
//
// The primary counts the request against the invite (invitesUsed) in its
// own event of the block. A request that has expired stays as it was
// written: its time says that it is closed.
func (s *Engine) agentSessionRequest(op Operation) (pathway, error) {
	if len(op.Mutations) == 0 {
		return nil, refused(malformed(apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS))
	}
	m := &op.Mutations[0]
	c := &Change{Type: m.Type(), Kind: m.Kind(), ID: m.EntityID(), After: m.Entity(), Version: m.Header.Version}
	if len(op.Mutations) != 1 || c.Type != agentSessionT || c.Kind != pq.Create {
		return nil, c.refuse(ErrAgentSessionRequestShape)
	}
	if c.ID != 0 || c.Version != 1 {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_HEADER))
	}
	if c.After == nil || c.After.Value.AgentSession == nil || c.After.Value.AgentSession.ID != 0 {
		return nil, c.refuse(malformed(apigen.MalformedReason_MALFORMED_REASON_BODY))
	}
	stated := *c.After.Value.AgentSession
	if !requestForm(&stated, op.Author.ID) {
		return nil, c.refuse(ErrAgentSessionRequestForm)
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		if op.Author.Kind != apigen.AuthorKind_AUTHOR_KIND_AGENT_SESSION_INVITE {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		invite, err := q.GetAgentSessionInvite(ctx, op.Author.ID)
		if errors.Is(err, sql.ErrNoRows) {
			return nil, refused(apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor))
		}
		if err != nil {
			return nil, err
		}
		if stated.UserID != invite.Invite.UserID {
			return nil, c.refuse(ErrAgentSessionRequestForm)
		}
		if !invite.Invite.Open(b.Now()) {
			return nil, c.refuse(ErrAgentSessionInviteClosed)
		}
		at := b.Now().UnixMilli()
		if _, err := q.GetAgentSession(ctx, stated.SessionID); err == nil {
			return nil, c.refuse(apigen.Breaks(apigen.LawAgentSessionAgentSessionId, ErrAgentSessionIDTaken, apigen.At{}.F(2)))
		} else if !errors.Is(err, sql.ErrNoRows) {
			return nil, err
		}
		pending, err := q.ListPendingAgentSessionsForUser(ctx, stated.UserID)
		if err != nil {
			return nil, err
		}
		for _, row := range pending {
			if !requestExpired(row.CreatedAt, at) {
				return nil, c.refuse(ErrAgentSessionRequestPending)
			}
		}
		id, err := q.PeekEntityID(ctx, agentSessionT)
		if err != nil {
			return nil, err
		}
		return b.Apply(ctx, pq.AgentSessionMutation(pq.Create, id, &stated)), nil
	}, nil
}
