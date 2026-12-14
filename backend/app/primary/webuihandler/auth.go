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
	"github.com/jptrs93/opsagent/backend/app/primary/domain/serviceaccounts"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
)

var InvalidAuthTokenErr = apigen.InvalidAuthTokenErr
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

// resolveInstanceSession turns an s_ token into its service account and the
// id of the session of an instance it was made in (serviceaccounts.Session).
func (h *Handler) resolveInstanceSession(sessionID, token string, now time.Time) (*apigen.ServiceAccount, uint64, time.Time, error) {
	id, err := strconv.ParseUint(sessionID, 10, 64)
	if err != nil || id == 0 {
		return nil, 0, time.Time{}, InvalidAuthTokenErr
	}
	_, secret, _ := strings.Cut(token, ".")
	account, expires, err := serviceaccounts.Session(context.Background(), h.Store.Queries(), id, secret, now)
	if errors.Is(err, serviceaccounts.ErrInvalidSession) {
		return nil, 0, time.Time{}, InvalidAuthTokenErr
	}
	if err != nil {
		return nil, 0, time.Time{}, fmt.Errorf("reading the session of an instance: %w", err)
	}
	return account, id, expires, nil
}

// VerifyAuth is the package-level function expected by the generated mux. A
// bearer token is looked up by its session id, checked against the stored
// hash, and rejected if the session is revoked or expired; there is no
// signature to verify and nothing to trust in the token itself. The token of
// the session of an instance resolves to a service account and no user. The token of
// an invite or a recovery is never a bearer and fails before any lookup.
// Both user and delegated sessions require an active owner on every request.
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
	case instanceTokenKind:
		account, session, expires, err := h.resolveInstanceSession(sessionID, tokenString, now)
		if err != nil {
			return res, err
		}
		res.Account, res.SessionExpiresAt, res.SessionEntityID = account, expires, session
	default:
		return res, InvalidAuthTokenErr
	}
	if res.User != nil && res.User.Status != apigen.UserStatus_USER_STATUS_ACTIVE {
		return apigen.Context{}, InvalidAuthTokenErr
	}
	res.SessionID = sessionID
	res.Token = tokenString
	if res.Account != nil {
		res.Ctx = logu.AddKV(res.Ctx, "service_account", strconv.FormatUint(res.Account.ID, 10))
	} else {
		res.Ctx = logu.AddKV(res.Ctx, "user", strconv.FormatUint(res.User.ID, 10))
	}
	if err := policy.CanAccess(res.PolicyLabel()); err != nil {
		return res, err
	}
	return res, nil
}
