package users

import (
	"context"
	"database/sql"
	"errors"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// UserSession is a session row in handler form.
type UserSession struct {
	ID                string
	EntityID          uint64
	UserID            uint64
	CreatedAt         time.Time
	ExpiresAt         time.Time
	TokenHash         []byte
	RevokedAt         time.Time
	RequestingAddress string
	UserAgent         string
}

func timeOrZero(unix int64) time.Time {
	if unix <= 0 {
		return time.Time{}
	}
	return time.Unix(unix, 0)
}

func userSessionFromRow(row pq.UserSession) UserSession {
	return UserSession{
		ID: row.SessionID, EntityID: row.ID, UserID: row.UserID, CreatedAt: time.UnixMilli(row.CreatedAt), ExpiresAt: timeOrZero(row.ExpiresAt),
		TokenHash: row.TokenHash, RevokedAt: timeOrZero(row.RevokedAt), RequestingAddress: row.RequestingAddress, UserAgent: row.UserAgent,
	}
}

func (rec UserSession) entity() *apigen.UserSession {
	return &apigen.UserSession{SessionID: rec.ID, UserID: rec.UserID, ExpiresAt: rec.ExpiresAt, TokenHash: apigen.Some(rec.TokenHash),
		RequestingAddress: rec.RequestingAddress, UserAgent: rec.UserAgent}
}

// InsertUserSession writes the session row as its user, who opens it.
func InsertUserSession(store *state.Engine, rec UserSession) error {
	ctx := context.Background()
	return state.Write(store, apigen.UserAuthor(rec.UserID), func(q *pq.Queries, b *state.Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION)
		if err != nil {
			return err
		}
		b.Apply(ctx, pq.UserSessionMutation(pq.Create, id, rec.entity()))
		return nil
	})
}

func UserSessionByID(q *pq.Queries, id string) (UserSession, error) {
	row, err := q.GetUserSession(context.Background(), id)
	if errors.Is(err, sql.ErrNoRows) {
		return UserSession{}, ErrNotFound
	}
	if err != nil {
		return UserSession{}, err
	}
	return userSessionFromRow(row), nil
}

func ListUserSessions(q *pq.Queries, userID uint64) ([]UserSession, error) {
	rows, err := q.ListUserSessionsForUser(context.Background(), userID)
	if err != nil {
		return nil, err
	}
	out := make([]UserSession, 0, len(rows))
	for _, row := range rows {
		out = append(out, userSessionFromRow(row))
	}
	return out, nil
}

// RevokeUserSession revokes the row when it belongs to the user. It reports
// false when nothing changed.
func RevokeUserSession(store *state.Engine, author apigen.Author, id string, userID uint64, at time.Time) (bool, error) {
	ctx := context.Background()
	var revoked bool
	err := state.Write(store, author, func(q *pq.Queries, b *state.Block) error {
		row, err := q.GetUserSession(ctx, id)
		if errors.Is(err, sql.ErrNoRows) {
			return nil
		}
		if err != nil {
			return err
		}
		if row.UserID != userID || row.RevokedAt != 0 {
			return nil
		}
		row.RevokedAt = at.Unix()
		revoked = true
		b.Apply(ctx, pq.UserSessionMutation(pq.Update, row.ID, row.Entity()))
		return nil
	})
	return revoked, err
}

// endSessions is the mutations that end every session the user holds: a
// live user session is revoked, an approved agent session is revoked, and a
// pending request for one is rejected.
func endSessions(ctx context.Context, q *pq.Queries, userID uint64, now time.Time) ([]pq.Mutation, error) {
	var ms []pq.Mutation
	sessions, err := q.ListUserSessionsForUser(ctx, userID)
	if err != nil {
		return nil, err
	}
	for _, row := range sessions {
		if row.RevokedAt != 0 || row.ExpiresAt <= now.Unix() {
			continue
		}
		row.RevokedAt = now.Unix()
		ms = append(ms, pq.UserSessionMutation(pq.Update, row.ID, row.Entity()))
	}
	agents, err := q.ListAgentSessionsForUser(ctx, userID)
	if err != nil {
		return nil, err
	}
	for _, row := range agents {
		switch apigen.AgentSessionStatus(row.Status) {
		case apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING:
			row.Status = int64(apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED)
		case apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED:
			row.Status = int64(apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REVOKED)
		default:
			continue
		}
		ms = append(ms, pq.AgentSessionMutation(pq.Update, row.ID, row.Entity()))
	}
	return ms, nil
}
