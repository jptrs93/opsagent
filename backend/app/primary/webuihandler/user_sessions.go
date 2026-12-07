package webuihandler

import (
	"crypto/subtle"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"strings"
	"time"

	"github.com/jptrs93/goutil/authu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/lib/middleware/clientaddr"
)

var UserSessionNotFoundErr = apigen.NewApiErr("Session not found", "user_session_not_found", http.StatusNotFound)

// startUserSession opens a session of the user, as the user, and hands back
// its token.
func (h *Handler) startUserSession(ctx apigen.Context, user *apigen.User) (*apigen.LoginResponse, error) {
	return h.openUserSession(ctx, user, defaultSessionTokenTTL)
}

func (h *Handler) openUserSession(ctx apigen.Context, user *apigen.User, ttl time.Duration) (*apigen.LoginResponse, error) {
	sessionID, err := authu.GenerateRandomToken(32)
	if err != nil {
		return nil, fmt.Errorf("generating user session id: %w", err)
	}
	token, err := mintToken(userTokenKind, sessionID)
	if err != nil {
		return nil, fmt.Errorf("generating user session token: %w", err)
	}
	now := time.Now()
	rec := users.UserSession{
		ID:                sessionID,
		UserID:            user.ID,
		CreatedAt:         now,
		ExpiresAt:         now.Add(ttl),
		TokenHash:         hashToken(token),
		RequestingAddress: clientaddr.From(ctx),
		UserAgent:         clientaddr.UserAgentFrom(ctx),
	}
	if err := users.InsertUserSession(h.Store, rec); err != nil {
		return nil, fmt.Errorf("storing user session: %w", err)
	}
	slog.InfoContext(ctx, fmt.Sprintf("started user session address=%s", rec.RequestingAddress), "session", rec.ID, "user", rec.UserID)
	return newLoginResponse(user, token, rec.ExpiresAt, rec.ID), nil
}

// resolveUserSession turns a u_ token into its user and session, rejecting a
// missing, revoked, expired or mismatched one.
func (h *Handler) resolveUserSession(sessionID, token string, now time.Time) (*apigen.User, users.UserSession, error) {
	rec, err := users.UserSessionByID(h.Store.Queries(), sessionID)
	if errors.Is(err, users.ErrNotFound) {
		return nil, rec, InvalidAuthTokenErr
	}
	if err != nil {
		return nil, rec, fmt.Errorf("fetching user session: %w", err)
	}
	if !rec.RevokedAt.IsZero() || !now.Before(rec.ExpiresAt) {
		return nil, rec, InvalidAuthTokenErr
	}
	if subtle.ConstantTimeCompare(rec.TokenHash, hashToken(token)) != 1 {
		return nil, rec, InvalidAuthTokenErr
	}
	user, err := users.ByID(h.Store.Queries(), rec.UserID)
	if errors.Is(err, users.ErrNotFound) {
		return nil, rec, InvalidAuthTokenErr
	}
	if err != nil {
		return nil, rec, fmt.Errorf("fetching session user: %w", err)
	}
	return user, rec, nil
}

func (h *Handler) PostV1UserSessionsRevoke(ctx apigen.Context, req *apigen.UserSessionRevokeRequest) error {
	if err := requireHuman(ctx); err != nil {
		return err
	}
	if strings.TrimSpace(req.SessionID) == "" {
		return UserSessionNotFoundErr
	}
	row, err := h.Store.Queries().GetUserSession(ctx, req.SessionID)
	if errors.Is(err, sql.ErrNoRows) || err == nil && row.UserID != ctx.User.ID {
		return UserSessionNotFoundErr
	}
	if err != nil {
		return fmt.Errorf("fetching user session: %w", err)
	}
	if row.RevokedAt != 0 {
		return nil
	}
	session := row.Entity()
	session.RevokedAt = apigen.Some(time.Now().Truncate(time.Second))
	if _, err := h.viewedUpdate(ctx, apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, row.ID, apigen.CoreEntityValueOneof{UserSession: session}); err != nil {
		return fmt.Errorf("revoking user session: %w", err)
	}
	slog.InfoContext(ctx, "revoked user session", "session", req.SessionID, "user", ctx.User.ID)
	return nil
}
