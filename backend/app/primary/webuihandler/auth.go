package webuihandler

import (
	"context"
	"crypto/subtle"
	"errors"
	"fmt"
	"net/http"
	"strconv"
	"strings"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
)

var InvalidAuthTokenErr = apigen.NewApiErr("Unauthorized", "auth_invalid_token", http.StatusUnauthorized)
var UsernameRequiredErr = apigen.NewApiErr("Username is required", "username_required", http.StatusBadRequest)

// newLoginResponse describes a session to its holder.
func newLoginResponse(user *apigen.User, token string, expiry time.Time, sessionID string) *apigen.LoginResponse {
	return &apigen.LoginResponse{Token: token, UserID: user.ID, Name: user.DisplayName(), Status: user.Status, Expiry: expiry, SessionID: sessionID}
}

// GetV1AuthCurrentSession returns the caller's own session, including the
// bearer token they presented — the web UI relies on that to restore a stored
// session. It hands back only what the caller already holds, but any client
// that must not expose its credential (agents in particular) should not echo
// the response.
func (h *Handler) GetV1AuthCurrentSession(ctx apigen.Context) (*apigen.LoginResponse, error) {
	if ctx.User == nil {
		return nil, InvalidAuthTokenErr
	}
	return newLoginResponse(ctx.User, ctx.Token, ctx.SessionExpiresAt, ctx.SessionID), nil
}

// resolveAgentSession turns an a_ token into its user and session. Only an
// approved-and-collected session carries a working token: pending, rejected,
// revoked, and expired rows all fail here, and the hash check ties the token
// to the exact row so a reused id cannot ride another session.
func (h *Handler) resolveAgentSession(sessionID, token string, now time.Time) (*apigen.User, agentsessions.Record, error) {
	rec, err := h.agentSessions().FetchAgentSession(sessionID)
	if errors.Is(err, agentsessions.ErrNotFound) {
		return nil, rec, InvalidAuthTokenErr
	}
	if err != nil {
		return nil, rec, fmt.Errorf("fetching agent session: %w", err)
	}
	if rec.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED || !rec.Collected() || !now.Before(rec.ExpiresAt) {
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

// VerifyAuth is the package-level function expected by the generated mux. A
// bearer token is looked up by its session id, checked against the stored
// hash, and rejected if the session is revoked or expired; there is no
// signature to verify and nothing to trust in the token itself. The token of
// an invite or a recovery is never a bearer and fails before any lookup. The
// route policy then only asks whether a locked user may use the route; what
// an active user may do is the authz layer's decision.
func (h *Handler) VerifyAuth(ctx context.Context, _ http.ResponseWriter, r *http.Request, policy apigen.AccessPolicy) (apigen.Context, error) {
	res := apigen.Context{Ctx: ctx}
	if policy.PolicyType == apigen.AccessPolicyType_NO_AUTH {
		return res, nil
	}
	tokenString, ok := strings.CutPrefix(strings.TrimSpace(r.Header.Get("Authorization")), "Bearer ")
	tokenString = strings.TrimSpace(tokenString)
	if !ok || tokenString == "" {
		return res, InvalidAuthTokenErr
	}
	kind, sessionID, ok := splitToken(tokenString)
	if !ok {
		return res, InvalidAuthTokenErr
	}
	now := time.Now()
	switch kind {
	case userTokenKind:
		user, rec, err := h.resolveUserSession(sessionID, tokenString, now)
		if err != nil {
			return res, err
		}
		res.User, res.SessionExpiresAt, res.SessionEntityID = user, rec.ExpiresAt, rec.EntityID
	case agentTokenKind:
		user, rec, err := h.resolveAgentSession(sessionID, tokenString, now)
		if err != nil {
			return res, err
		}
		// Agent-session tokens act with delegated authority: authz rules without
		// DelegationAllowed will not match them.
		res.User, res.Delegated, res.SessionExpiresAt, res.SessionEntityID = user, true, rec.ExpiresAt, rec.EntityID
	default:
		return res, InvalidAuthTokenErr
	}
	res.SessionID = sessionID
	res.Token = tokenString
	res.Ctx = logu.AddKV(res.Ctx, "user", strconv.FormatUint(res.User.ID, 10))
	if err := policy.CanAccess(res.Locked()); err != nil {
		return res, err
	}
	return res, nil
}
