package state

import (
	"context"
	"errors"
	"slices"
	"strings"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const (
	userInviteT   = apigen.CoreEntityType_CORE_ENTITY_USER_INVITE
	userRecoveryT = apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY
	userSessionT  = apigen.CoreEntityType_CORE_ENTITY_USER_SESSION
	agentSessionT = apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION

	userActive     = apigen.UserStatus_USER_STATUS_ACTIVE
	userUnapproved = apigen.UserStatus_USER_STATUS_UNAPPROVED_LOCKED
	userRecovering = apigen.UserStatus_USER_STATUS_RECOVERING_LOCKED
	userRejected   = apigen.UserStatus_USER_STATUS_REJECTED

	agentPending  = apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING
	agentApproved = apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED
	agentRejected = apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED
	agentRevoked  = apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REVOKED
)

// AgentSessionPendingTTL is how long the request of an agent for a session
// can be approved.
const AgentSessionPendingTTL = 10 * time.Minute

var (
	// ErrViewedUpdatesShape refuses a write of the group of viewed updates
	// that is not updates of the types it takes, each stated without the
	// fields no viewer receives.
	ErrViewedUpdatesShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_VIEWED_UPDATES_SHAPE, errors.New("the write is not updates of entities stated as a viewer holds them"))
	// ErrViewedUpdateChangesMore refuses an update that is not the one
	// change its type takes.
	ErrViewedUpdateChangesMore = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_VIEWED_UPDATE_CHANGES_MORE, errors.New("the update is not the change its type takes"))
	// ErrViewedUpdateForm refuses a user with no name or a name with space
	// around it, and a session that states a time with a part of a second.
	ErrViewedUpdateForm = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_VIEWED_UPDATE_FORM, errors.New("the entity is not in its normal form"))
	// ErrAgentSessionRequestExpired refuses the approval of a request for an
	// agent session that is older than AgentSessionPendingTTL.
	ErrAgentSessionRequestExpired = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_AGENT_SESSION_REQUEST_EXPIRED, errors.New("the request for the agent session has expired"))
	// ErrUserApprovalShape refuses a write of the group of user approval
	// that is not the update of one user and then creates of grants.
	ErrUserApprovalShape = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_USER_APPROVAL_SHAPE, errors.New("the write is not the update of one user and then creates of grants"))
	// ErrUserApprovalChangesMore refuses a write that does more than make a
	// locked user active and give that user grants, or reject a user who
	// was not approved.
	ErrUserApprovalChangesMore = apigen.AgainstGroup(apigen.GroupRule_GROUP_RULE_USER_APPROVAL_CHANGES_MORE, errors.New("the write does more than make a locked user active and give that user grants, or reject a user who was not approved"))

	ErrUserNotFound       = errors.New("user not found")
	ErrLinkNotFound       = errors.New("link not found")
	ErrNodeInviteNotFound = errors.New("node invite not found")
	ErrSessionNotFound    = errors.New("session not found")
)

// agentSession is the agent session the author writes in, or 0.
func (v *View) agentSession() uint64 {
	if s := v.author.Session; s.Present && s.Value.Value.AgentSession != nil {
		return *s.Value.Value.AgentSession
	}
	return 0
}

// owns reports whether the author is the user, outside an agent session, or
// the node of the primary.
func (v *View) owns(userID uint64) bool {
	return v.byPrimary() || userID != 0 && v.author.User() == userID && v.agentSession() == 0
}

// admin reports whether the author is a cluster admin signed in as itself:
// a user who may give grants, outside an agent session. An agent session
// and a service account do not act as a cluster admin on users, invites and
// recoveries.
func (v *View) admin(a Access) bool {
	return v.byPrimary() || v.author.User() != 0 && a.Can(create, kAccess, 0, 0) && v.agentSession() == 0
}

// userType is a user as a write takes it. A user and a cluster admin write
// a user: the user its own name, in the group of viewed updates, and a
// cluster admin its approval or its rejection, in the group of user
// approval. A user who is not active is seen by itself and by a cluster
// admin.
func userType() *Type {
	return &Type{
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.User == nil {
				return 0, false
			}
			return e.Value.User.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			user, err := q.GetFullUser(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{User: user}}, nil
		},
		Authorize: func(v *View, a Access, c *Change) error {
			if c.Before == nil || !v.owns(c.ID) && !v.admin(a) &&
				!(c.Before.Value.User.Status == userActive && a.Can(view, kUser, 0, c.ID)) {
				return apigen.NoAccess(view, kUser, ErrUserNotFound)
			}
			if !v.owns(c.ID) && !v.admin(a) {
				return apigen.NoAccess(update, kUser, ErrDenied)
			}
			return nil
		},
	}
}

// adminsLink is the permissions of an invite or a recovery of a user: a
// cluster admin sees them and writes them, and no other author does.
func adminsLink(v *View, a Access, c *Change) error {
	if c.Before == nil || !v.admin(a) {
		return apigen.NoAccess(view, kAccess, ErrLinkNotFound)
	}
	return nil
}

func userInviteType() *Type {
	return &Type{
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.UserInvite == nil {
				return 0, false
			}
			return e.Value.UserInvite.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetUserInvite(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{UserInvite: &row.Invite}}, nil
		},
		Authorize: adminsLink,
	}
}

func userRecoveryType() *Type {
	return &Type{
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.UserRecovery == nil {
				return 0, false
			}
			return e.Value.UserRecovery.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetUserRecovery(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{UserRecovery: &row.Recovery}}, nil
		},
		Authorize: adminsLink,
	}
}

// nodeInviteType is a node invite as a write takes it. An author that may
// create a node creates an invite, in the group of entity writes, and
// revokes one.
func nodeInviteType() *Type {
	return &Type{
		Kinds: []apigen.MutationKind{pq.Create},
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.NodeInvite == nil {
				return 0, false
			}
			return e.Value.NodeInvite.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetNodeInvite(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{NodeInvite: &row.Invite}}, nil
		},
		Authorize: func(_ *View, a Access, c *Change) error {
			if c.Kind != pq.Create && (c.Before == nil || !a.Can(view, kNode, 0, 0)) {
				return apigen.NoAccess(view, kNode, ErrNodeInviteNotFound)
			}
			if !a.Can(create, kNode, 0, 0) {
				return apigen.NoAccess(create, kNode, ErrDenied)
			}
			return nil
		},
	}
}

// userSessionType is a user session as a write takes it. A user writes its
// own sessions.
func userSessionType() *Type {
	return &Type{
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.UserSession == nil {
				return 0, false
			}
			return e.Value.UserSession.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetUserSessionByID(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{UserSession: row.Entity()}}, nil
		},
		Authorize: func(v *View, _ Access, c *Change) error {
			if c.Before == nil || !v.owns(c.Before.Value.UserSession.UserID) {
				return apigen.NoAccess(view, kUser, ErrSessionNotFound)
			}
			return nil
		},
	}
}

// agentSessionType is an agent session as a write takes it. A user writes
// its own agent sessions. An agent session revokes itself and writes no
// other.
func agentSessionType() *Type {
	return &Type{
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.AgentSession == nil {
				return 0, false
			}
			return e.Value.AgentSession.ID, true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			row, err := q.GetAgentSessionByID(ctx, id)
			if err != nil {
				return entityFound(nil, err)
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AgentSession: row.Entity()}}, nil
		},
		Authorize: func(v *View, _ Access, c *Change) error {
			if c.Before == nil {
				return apigen.NoAccess(view, kUser, ErrSessionNotFound)
			}
			user := c.Before.Value.AgentSession.UserID
			if v.owns(user) {
				return nil
			}
			if v.author.User() != user || v.agentSession() != c.ID {
				return apigen.NoAccess(view, kUser, ErrSessionNotFound)
			}
			if c.After.Value.AgentSession.Status != agentRevoked {
				return apigen.NoAccess(update, kUser, ErrDenied)
			}
			return nil
		},
	}
}

var viewedTypes = []apigen.CoreEntityType{userT, userInviteT, userRecoveryT, nodeInviteT, userSessionT, agentSessionT, agentSessionInviteT}

func wholeSeconds(t apigen.Maybe[time.Time]) bool {
	return !t.Present || t.Value.Nanosecond() == 0
}

// viewedForm is the normal form of an entity that an update of the group of
// viewed updates states.
func viewedForm(e *apigen.CoreEntity) bool {
	switch v := &e.Value; {
	case v.User != nil:
		name := v.User.Name
		return name.Present && name.Value != "" && name.Value == strings.TrimSpace(name.Value)
	case v.UserSession != nil:
		return wholeSeconds(v.UserSession.RevokedAt)
	case v.AgentSession != nil:
		return wholeSeconds(v.AgentSession.ApprovedAt)
	}
	return true
}

func revokes(before, after apigen.Maybe[time.Time]) bool {
	return !before.Present && after.Present
}

// viewedChange reports whether the update is the one change its type takes
// and changes nothing else: the name of a user; the revocation of an invite,
// of a recovery that is not redeemed, or of a user session; an agent session
// from pending to approved or rejected, or from approved to revoked.
func viewedChange(c *Change) bool {
	var fixed apigen.CoreEntityValueOneof
	ok := true
	switch before, after := &c.Before.Value, &c.After.Value; {
	case after.User != nil:
		u := *before.User
		u.Name = after.User.Name
		fixed.User = &u
	case after.UserInvite != nil:
		i := *before.UserInvite
		ok = revokes(i.RevokedAt, after.UserInvite.RevokedAt)
		i.RevokedAt = after.UserInvite.RevokedAt
		fixed.UserInvite = &i
	case after.UserRecovery != nil:
		r := *before.UserRecovery
		ok = revokes(r.RevokedAt, after.UserRecovery.RevokedAt) && !r.RedeemedAt.Present
		r.RevokedAt = after.UserRecovery.RevokedAt
		fixed.UserRecovery = &r
	case after.NodeInvite != nil:
		i := *before.NodeInvite
		ok = revokes(i.RevokedAt, after.NodeInvite.RevokedAt)
		i.RevokedAt = after.NodeInvite.RevokedAt
		fixed.NodeInvite = &i
	case after.AgentSessionInvite != nil:
		i := *before.AgentSessionInvite
		ok = revokes(i.RevokedAt, after.AgentSessionInvite.RevokedAt)
		i.RevokedAt = after.AgentSessionInvite.RevokedAt
		fixed.AgentSessionInvite = &i
	case after.UserSession != nil:
		s := *before.UserSession
		ok = revokes(s.RevokedAt, after.UserSession.RevokedAt)
		s.RevokedAt = after.UserSession.RevokedAt
		fixed.UserSession = &s
	case after.AgentSession != nil:
		s, to := *before.AgentSession, after.AgentSession
		switch {
		case s.Status == agentPending && to.Status == agentApproved:
			ok = !s.ApprovedAt.Present && to.ApprovedAt.Present
		case s.Status == agentPending && to.Status == agentRejected:
			ok = !to.ApprovedAt.Present
		case s.Status == agentApproved && to.Status == agentRevoked:
			ok = s.ApprovedAt.Present == to.ApprovedAt.Present && s.ApprovedAt.Value.Equal(to.ApprovedAt.Value)
		default:
			ok = false
		}
		s.Status, s.ApprovedAt = to.Status, to.ApprovedAt
		fixed.AgentSession = &s
	}
	return ok && equal(&apigen.CoreEntity{Value: fixed}, c.After)
}

// carryHidden gives each stated entity the fields no viewer receives, as
// the state holds them.
func carryHidden(_ *View, changes []*Change) error {
	for _, c := range changes {
		if c.Before != nil && c.After != nil && c.Kind == pq.Update {
			c.After.CarryHidden(c.Before)
		}
	}
	return nil
}

// viewedUpdates is the pathway of the operation group of viewed updates:
// updates of entities whose type has fields that no viewer receives, each
// stated without them, and the revoke of an invite or a recovery, which
// holds no such field. An author never holds those fields, so the pathway
// gives each stated entity the ones the state holds. Each update is the one
// change its type takes, and a user changes its own name alone. Everything
// else is the pathway of entity writes.
func (s *Engine) viewedUpdates(op Operation) (pathway, error) {
	changes, err := s.shape(op.Mutations, func(t apigen.CoreEntityType, k apigen.MutationKind) bool {
		return k == pq.Update && slices.Contains(viewedTypes, t)
	}, ErrViewedUpdatesShape)
	if err != nil {
		return nil, err
	}
	for _, c := range changes {
		if c.After.StatesHidden() {
			return nil, c.refuse(ErrViewedUpdatesShape)
		}
		if !viewedForm(c.After) {
			return nil, c.refuse(ErrViewedUpdateForm)
		}
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		return s.writeEntities(ctx, q, b, op.Author, changes, forms{read: carryHidden, identified: func(v *View, _ []*Change) error {
			for _, c := range changes {
				if c.Type == userT && !v.owns(c.ID) {
					return c.refuse(apigen.NoAccess(update, kUser, ErrDenied))
				}
				if !viewedChange(c) {
					return c.refuse(ErrViewedUpdateChangesMore)
				}
				if to := c.After.Value.AgentSession; to != nil && to.Status == agentApproved {
					row, err := q.GetAgentSessionByID(ctx, c.ID)
					if err != nil {
						return err
					}
					if b.Now().UnixMilli()-row.CreatedAt >= AgentSessionPendingTTL.Milliseconds() {
						return c.refuse(ErrAgentSessionRequestExpired)
					}
				}
			}
			return nil
		}})
	}, nil
}

// userApproval is the pathway of the operation group of user approval: the
// update of one user, stated as a viewer holds it, that makes a locked user
// active, and creates of the grants given with the approval, each of which
// selects that user alone. A user in recovery kept its grants and is given
// none. The update that makes a user who followed an invite and was not
// approved rejected is the other write of the group, and it states no
// grant. Everything else is the pathway of entity writes, which holds the
// rules of a grant and the permissions of the author.
func (s *Engine) userApproval(op Operation) (pathway, error) {
	changes, err := s.shape(op.Mutations, func(t apigen.CoreEntityType, k apigen.MutationKind) bool {
		return t == userT && k == pq.Update || t == grantT && k == pq.Create
	}, ErrUserApprovalShape)
	if err != nil {
		return nil, err
	}
	first := changes[0]
	if first.Type != userT || first.After.StatesHidden() {
		return nil, first.refuse(ErrUserApprovalShape)
	}
	for _, c := range changes[1:] {
		if c.Type != grantT {
			return nil, c.refuse(ErrUserApprovalShape)
		}
		if users := c.After.Value.AuthzGrant.Users; users.AllUsersExcluding.Present || !slices.Equal(users.ExactUsers.Value.Values, []uint64{first.ID}) {
			return nil, c.refuse(ErrUserApprovalChangesMore)
		}
	}
	to := first.After.Value.User.Status
	if to != userActive && !(to == userRejected && len(changes) == 1) {
		return nil, first.refuse(ErrUserApprovalChangesMore)
	}
	return func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error) {
		return s.writeEntities(ctx, q, b, op.Author, changes, forms{read: carryHidden, identified: func(v *View, _ []*Change) error {
			access, err := s.accessOf(v, op.Author)
			if err != nil {
				return err
			}
			if !v.admin(access) {
				return first.refuse(apigen.NoAccess(create, kAccess, ErrDenied))
			}
			before := *first.Before.Value.User
			if before.Status != userUnapproved && !(before.Status == userRecovering && to == userActive && len(changes) == 1) {
				return first.refuse(ErrUserApprovalChangesMore)
			}
			before.Status = to
			if !equal(&apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{User: &before}}, first.After) {
				return first.refuse(ErrUserApprovalChangesMore)
			}
			return nil
		}})
	}, nil
}
