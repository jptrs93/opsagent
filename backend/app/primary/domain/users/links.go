package users

import (
	"context"
	"crypto/subtle"
	"database/sql"
	"errors"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// An invite makes users and a recovery sets the new credentials of one. The
// user of either is locked until a cluster admin approves it.

var (
	// ErrLinkInvalid covers every reason an invite or a recovery cannot be
	// followed, so a caller cannot tell which check failed.
	ErrLinkInvalid = errors.New("link cannot be followed")
	ErrUnapproved  = errors.New("user was never approved")
)

// CreateInvite writes a new invite, which states its link key, and returns
// its id.
func CreateInvite(store *state.Engine, author apigen.Author, invite apigen.UserInvite) (uint64, error) {
	ctx := context.Background()
	var id uint64
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		var err error
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER_INVITE); err != nil {
			return err
		}
		b.Apply(ctx, pq.UserInviteMutation(pq.Create, id, invite))
		return nil
	})
	return id, err
}

// keyOf reports whether key, which a token states and is never empty, is
// the key of a link. A link of a release up to v0.0.644 holds no key, and
// no token states its key.
func keyOf(linkKey, key string) bool {
	return subtle.ConstantTimeCompare([]byte(linkKey), []byte(key)) == 1
}

func inviteOpen(invite *apigen.UserInvite, key string, now time.Time) bool {
	return !invite.RevokedAt.Present && now.Before(invite.ExpiresAt) &&
		(!invite.MaxUses.Present || invite.Uses < invite.MaxUses.Value) &&
		keyOf(invite.LinkKey, key)
}

// InviteOpen reports whether the key is that of an invite that can still
// make a user.
func InviteOpen(q *pq.Queries, id uint64, key string, now time.Time) (bool, error) {
	row, err := q.GetUserInvite(context.Background(), id)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return inviteOpen(&row.Invite, key, now), nil
}

// AcceptInvite creates the user that follows an invite, locked until it is
// approved, and counts the use, as a write of the invite.
func AcceptInvite(store *state.Engine, inviteID uint64, key string, user *apigen.User) error {
	ctx := context.Background()
	return state.Write(store, apigen.UserInviteAuthor(inviteID), func(q *pq.Queries, b *state.Block) error {
		row, err := q.GetUserInvite(ctx, inviteID)
		if errors.Is(err, sql.ErrNoRows) {
			return ErrLinkInvalid
		}
		if err != nil {
			return err
		}
		if !inviteOpen(&row.Invite, key, b.Now()) {
			return ErrLinkInvalid
		}
		taken, err := nameTaken(ctx, q, user.Name.Value, 0)
		if err != nil {
			return err
		}
		if taken {
			return ErrNameTaken
		}
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER)
		if err != nil {
			return err
		}
		user.ID = id
		user.Status = apigen.UserStatus_USER_STATUS_UNAPPROVED_LOCKED
		user.Invite = apigen.Some(inviteID)
		row.Invite.Uses++
		b.Apply(ctx, pq.UserMutation(pq.Create, *user), pq.UserInviteMutation(pq.Update, inviteID, row.Invite))
		return nil
	})
}

// CreateRecovery writes a recovery for a user, which states its link key,
// and returns its id. A user who followed an invite and is not approved has
// nothing to recover.
func CreateRecovery(store *state.Engine, author apigen.Author, recovery apigen.UserRecovery) (uint64, error) {
	ctx := context.Background()
	var id uint64
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		user, err := found(ctx, q, recovery.UserID)
		if err != nil {
			return err
		}
		if user.Status == apigen.UserStatus_USER_STATUS_UNAPPROVED_LOCKED {
			return ErrUnapproved
		}
		if id, err = q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY); err != nil {
			return err
		}
		b.Apply(ctx, pq.UserRecoveryMutation(pq.Create, id, recovery))
		return nil
	})
	return id, err
}

func recoveryOpen(recovery *apigen.UserRecovery, key string, now time.Time) bool {
	return !recovery.RevokedAt.Present && !recovery.RedeemedAt.Present && now.Before(recovery.ExpiresAt) &&
		keyOf(recovery.LinkKey, key)
}

// RecoveryUser is the user an open recovery names, or ErrLinkInvalid.
func RecoveryUser(q *pq.Queries, id uint64, key string, now time.Time) (*apigen.User, error) {
	row, err := q.GetUserRecovery(context.Background(), id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, ErrLinkInvalid
	}
	if err != nil {
		return nil, err
	}
	if !recoveryOpen(&row.Recovery, key, now) {
		return nil, ErrLinkInvalid
	}
	user, err := ByID(q, row.Recovery.UserID)
	if errors.Is(err, ErrNotFound) {
		return nil, ErrLinkInvalid
	}
	return user, err
}

// replaceCredentials is the mutations that leave a user with the given
// password and passkeys, in the given status, end every session it holds
// and revoke every agent session invite of the user that is open.
func replaceCredentials(ctx context.Context, q *pq.Queries, user *apigen.User, passwordHash apigen.Maybe[string], credentials []apigen.WebAuthnCredential, status apigen.UserStatus, now time.Time) ([]pq.Mutation, error) {
	user.PasswordHash = passwordHash
	user.Authentication.Credentials = credentials
	user.Status = status
	ended, err := endSessions(ctx, q, user.ID, now)
	if err != nil {
		return nil, err
	}
	ms := append([]pq.Mutation{pq.UserMutation(pq.Update, *user)}, ended...)
	invites, err := q.ListAgentSessionInvitesForUser(ctx, user.ID)
	if err != nil {
		return nil, err
	}
	for _, row := range invites {
		if !row.Invite.Open(now) {
			continue
		}
		row.Invite.RevokedAt = apigen.Some(now)
		ms = append(ms, pq.AgentSessionInviteMutation(pq.Update, row.Invite.ID, row.Invite))
	}
	return ms, nil
}

// RedeemRecovery sets the new credentials of the user a recovery names, as a
// write of the recovery: every credential and session the user held is
// dropped, and the user is locked until it is approved. It returns the user.
func RedeemRecovery(store *state.Engine, recoveryID uint64, key string, passwordHash apigen.Maybe[string], credentials []apigen.WebAuthnCredential) (*apigen.User, error) {
	ctx := context.Background()
	var user *apigen.User
	err := state.Write(store, apigen.UserRecoveryAuthor(recoveryID), func(q *pq.Queries, b *state.Block) error {
		row, err := q.GetUserRecovery(ctx, recoveryID)
		if errors.Is(err, sql.ErrNoRows) {
			return ErrLinkInvalid
		}
		if err != nil {
			return err
		}
		if !recoveryOpen(&row.Recovery, key, b.Now()) {
			return ErrLinkInvalid
		}
		user, err = q.GetFullUser(ctx, row.Recovery.UserID)
		if errors.Is(err, sql.ErrNoRows) {
			return ErrLinkInvalid
		}
		if err != nil {
			return err
		}
		ms, err := replaceCredentials(ctx, q, user, passwordHash, credentials, apigen.UserStatus_USER_STATUS_RECOVERING_LOCKED, b.Now())
		if err != nil {
			return err
		}
		row.Recovery.RedeemedAt = apigen.Some(b.Now())
		b.Apply(ctx, append(ms, pq.UserRecoveryMutation(pq.Update, recoveryID, row.Recovery))...)
		return nil
	})
	return user, err
}

// RecoverWithRootKey sets the new credentials of a user as a write of the
// root key and leaves the user active: the root key approves what it sets.
func RecoverWithRootKey(store *state.Engine, userID uint64, passwordHash apigen.Maybe[string], author apigen.Author) (*apigen.User, error) {
	ctx := context.Background()
	var user *apigen.User
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		var err error
		if user, err = found(ctx, q, userID); err != nil {
			return err
		}
		ms, err := replaceCredentials(ctx, q, user, passwordHash, nil, apigen.UserStatus_USER_STATUS_ACTIVE, b.Now())
		if err != nil {
			return err
		}
		b.Apply(ctx, ms...)
		return nil
	})
	return user, err
}

// RevokeLinksWithoutKey revokes every invite and recovery that holds no
// link key and is not revoked, as one write of the primary, and returns how
// many it revoked. A link of a release up to v0.0.644 holds the hash of its
// token and no key, so it can no longer be followed. A recovery that was
// redeemed is closed and is left as it is.
func RevokeLinksWithoutKey(store *state.Engine) (int, error) {
	ctx := context.Background()
	var ms []pq.Mutation
	err := state.Write(store, store.Self(), func(q *pq.Queries, b *state.Block) error {
		now := apigen.Some(b.Now())
		userInvites, err := q.ListUserInvites(ctx)
		if err != nil {
			return err
		}
		for _, row := range userInvites {
			if i := row.Invite; i.LinkKey == "" && !i.RevokedAt.Present {
				i.RevokedAt = now
				ms = append(ms, pq.UserInviteMutation(pq.Update, i.ID, i))
			}
		}
		recoveries, err := q.ListUserRecoveries(ctx)
		if err != nil {
			return err
		}
		for _, row := range recoveries {
			if r := row.Recovery; r.LinkKey == "" && !r.RevokedAt.Present && !r.RedeemedAt.Present {
				r.RevokedAt = now
				ms = append(ms, pq.UserRecoveryMutation(pq.Update, r.ID, r))
			}
		}
		nodeInvites, err := q.ListNodeInvites(ctx)
		if err != nil {
			return err
		}
		for _, row := range nodeInvites {
			if i := row.Invite; i.LinkKey == "" && !i.RevokedAt.Present {
				i.RevokedAt = now
				ms = append(ms, pq.NodeInviteMutation(pq.Update, i.ID, i))
			}
		}
		agentInvites, err := q.ListAgentSessionInvites(ctx)
		if err != nil {
			return err
		}
		for _, row := range agentInvites {
			if i := row.Invite; i.LinkKey == "" && !i.RevokedAt.Present {
				i.RevokedAt = now
				ms = append(ms, pq.AgentSessionInviteMutation(pq.Update, i.ID, i))
			}
		}
		if len(ms) > 0 {
			b.Apply(ctx, ms...)
		}
		return nil
	})
	return len(ms), err
}
