package webuihandler

import (
	"crypto/rand"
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
	"github.com/jptrs93/opsagent/backend/app/primary/domain/agentsessions"
	"github.com/jptrs93/opsagent/backend/lib/middleware/clientaddr"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// agentSessionTTL is how long an agent session stays valid once its token is
// collected. Kept shorter than the 2-day browser session because these tokens
// are pasted into shells and end up in history files and CI logs.
const agentSessionTTL = 6 * time.Hour

// agentSessionPickupTTL is how long an approved session waits to be
// collected. A request waits for approval for state.AgentSessionPendingTTL.
// Both keep the one-open-request-per-user rule from becoming a denial of
// service: without an expiry a single request would occupy an operator's
// only slot indefinitely.
//
// A variable rather than a constant so tests can shorten it; nothing else
// writes to it.
var agentSessionPickupTTL = 15 * time.Minute

// approvalCodeAlphabet is Crockford base32: no I, L, O, or U, so a code cannot
// be misread between the agent's output and the operator's screen. 32 divides
// 256, which is what keeps the modulo below unbiased.
const approvalCodeAlphabet = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"

var (
	AgentSessionNotFoundErr       = apigen.NewApiErr("Session not found", "agent_session_not_found", http.StatusNotFound)
	AgentSessionInviteInvalidErr  = apigen.NewApiErr("This agent session link is not valid", "agent_session_invite_invalid", http.StatusUnauthorized)
	AgentSessionInviteClosedErr   = apigen.NewApiErr("This agent session link is no longer valid", "agent_session_invite_closed", http.StatusGone)
	AgentSessionRequestPendingErr = apigen.NewApiErr("A session request is already awaiting approval", "agent_session_request_pending", http.StatusConflict)
)

func generateApprovalCode() (string, error) {
	buf := make([]byte, 7)
	if _, err := rand.Read(buf); err != nil {
		return "", fmt.Errorf("generating approval code: %w", err)
	}
	out := make([]byte, 0, len(buf)+1)
	for i, b := range buf {
		if i == 3 {
			out = append(out, '-')
		}
		out = append(out, approvalCodeAlphabet[int(b)%len(approvalCodeAlphabet)])
	}
	return string(out), nil
}

// PostV1AgentSessionsCreate starts an agent session and returns its bearer
// token immediately, for non-interactive callers with no agent waiting on an
// approval. What the token may do is bounded by the authz layer, which treats
// every a_ token as delegated.
//
// Only the token's SHA-256 is stored. The plaintext is returned here and never
// again, so a copy of primary.db — including an off-box backup — carries no
// usable credential.
func (h *Handler) PostV1AgentSessionsCreate(ctx apigen.Context) (*apigen.AgentSessionCreated, error) {
	if err := requireHuman(ctx); err != nil {
		return nil, err
	}
	sessionID, err := authu.GenerateRandomToken(32)
	if err != nil {
		return nil, fmt.Errorf("generating agent session id: %w", err)
	}
	now := time.Now()
	expiry := now.Add(agentSessionTTL)
	token, err := mintToken(agentTokenKind, sessionID)
	if err != nil {
		return nil, fmt.Errorf("generating agent session token: %w", err)
	}
	user := ctx.User
	rec := agentsessions.Record{
		ID:                sessionID,
		UserID:            user.ID,
		CreatedAt:         now,
		ExpiresAt:         expiry,
		TokenHash:         hashToken(token),
		TokenPrefix:       tokenDisplayPrefix(token),
		Status:            apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED,
		RequestingAddress: clientaddr.From(ctx),
		ApprovedAt:        now,
	}
	if err := h.agentSessions().InsertAgentSession(rec, ctx.Author()); err != nil {
		return nil, fmt.Errorf("storing agent session: %w", err)
	}
	slog.InfoContext(ctx, fmt.Sprintf("started agent session ttl=%s", agentSessionTTL), "session", sessionID)
	return &apigen.AgentSessionCreated{
		Token:   token,
		Session: *agentsessions.ToProto(rec),
	}, nil
}

// agentSessionInviteOf is the invite whose token this is. The token is
// ai_<id>.<secret>, and the invite holds the SHA-256 of the secret, which
// the user who made the invite stated. Whether the invite still makes a
// request is a rule of the write, which the engine checks.
func (h *Handler) agentSessionInviteOf(ctx apigen.Context, token string) (*apigen.AgentSessionInvite, error) {
	id, ok := splitLinkToken(token, agentInviteTokenKind)
	_, secret, _ := strings.Cut(token, ".")
	if !ok || secret == "" {
		return nil, AgentSessionInviteInvalidErr
	}
	row, err := h.Store.Queries().GetAgentSessionInvite(ctx, id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, AgentSessionInviteInvalidErr
	}
	if err != nil {
		return nil, err
	}
	if subtle.ConstantTimeCompare(row.Invite.TokenHash.Value, hashToken(secret)) != 1 {
		return nil, AgentSessionInviteInvalidErr
	}
	return &row.Invite, nil
}

// PostV1AgentSessionsRequestStart opens a session request for an operator to
// approve. It carries the token of an agent session invite and no session,
// and grants nothing on its own: the session it creates carries no token
// until its user approves it and the agent collects. The write is submitted
// with the invite as its author.
//
// Only one request may be open per user at a time, so an operator is never
// asked to choose between two identical-looking requests. A request that has
// expired does not count, and the primary rejects it in the same block.
func (h *Handler) PostV1AgentSessionsRequestStart(ctx apigen.Context, req *apigen.AgentSessionRequestStartRequest) (*apigen.AgentSessionRequest, error) {
	invite, err := h.agentSessionInviteOf(ctx, strings.TrimSpace(req.Invite))
	if err != nil {
		return nil, err
	}
	// The id is the pickup secret: whoever holds it collects the token once the
	// request is approved, so it is full-length random and never displayed.
	sessionID, err := authu.GenerateRandomToken(32)
	if err != nil {
		return nil, fmt.Errorf("generating agent session id: %w", err)
	}
	code, err := generateApprovalCode()
	if err != nil {
		return nil, err
	}
	address := clientaddr.From(ctx)
	session := apigen.AgentSession{
		SessionID:         sessionID,
		UserID:            invite.UserID,
		Status:            apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING,
		RequestingAddress: address,
		ApprovalCode:      apigen.Some(code),
		Invite:            apigen.Some(invite.ID),
	}
	m := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{AgentSession: &session}})
	m.Header.Version = 1
	_, err = h.submit(ctx, state.Operation{
		Author:    apigen.AgentSessionInviteAuthor(invite.ID),
		Group:     apigen.OperationGroup_OPERATION_GROUP_AGENT_SESSION_REQUEST,
		Mutations: []apigen.Mutation{m},
	})
	switch {
	case errors.Is(err, state.ErrAgentSessionInviteClosed):
		return nil, AgentSessionInviteClosedErr
	case errors.Is(err, state.ErrAgentSessionRequestPending):
		return nil, AgentSessionRequestPendingErr
	case errors.Is(err, state.ErrAuthor):
		return nil, AgentSessionInviteInvalidErr
	case err != nil:
		return nil, fmt.Errorf("storing agent session request: %w", err)
	}
	slog.InfoContext(ctx, fmt.Sprintf("agent session requested address=%s invite=%d", address, invite.ID), "session", sessionID, "user", invite.UserID)
	return &apigen.AgentSessionRequest{
		SessionID:        sessionID,
		ApprovalCode:     code,
		Status:           session.Status,
		RequestExpiresAt: time.Now().Add(state.AgentSessionPendingTTL),
	}, nil
}

// PostV1AgentSessionsGetSession polls a request and, on the first call after
// approval, mints and returns the token. Minting here rather than at approval
// is deliberate: the plaintext token never has to sit in the database waiting
// to be collected, so a backup snapshot taken at any moment carries no usable
// credential. It also starts the 6-hour clock when the agent actually picks
// the token up.
func (h *Handler) PostV1AgentSessionsGetSession(ctx apigen.Context, req *apigen.AgentSessionGetRequest) (*apigen.AgentSessionPickup, error) {
	if strings.TrimSpace(req.SessionID) == "" {
		return nil, AgentSessionNotFoundErr
	}
	rec, err := h.agentSessions().FetchAgentSession(req.SessionID)
	if errors.Is(err, agentsessions.ErrNotFound) {
		return nil, AgentSessionNotFoundErr
	}
	if err != nil {
		return nil, fmt.Errorf("fetching agent session: %w", err)
	}
	now := time.Now()
	switch rec.Status {
	case apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING:
		if now.Sub(rec.CreatedAt) >= state.AgentSessionPendingTTL {
			return &apigen.AgentSessionPickup{Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED}, nil
		}
		return &apigen.AgentSessionPickup{Status: rec.Status}, nil
	case apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED:
		if rec.Collected() {
			// The token was handed over on an earlier call and is not
			// recoverable. Reporting the status alone is the whole point.
			return &apigen.AgentSessionPickup{Status: rec.Status, ExpiresAt: apigen.TimeOf(rec.ExpiresAt)}, nil
		}
		if now.Sub(rec.ApprovedAt) >= agentSessionPickupTTL {
			return &apigen.AgentSessionPickup{Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED}, nil
		}
		return h.mintApprovedAgentSession(ctx, rec, now)
	default:
		return &apigen.AgentSessionPickup{Status: rec.Status}, nil
	}
}

func (h *Handler) mintApprovedAgentSession(ctx apigen.Context, rec agentsessions.Record, now time.Time) (*apigen.AgentSessionPickup, error) {
	expiry := now.Add(agentSessionTTL)
	token, err := mintToken(agentTokenKind, rec.ID)
	if err != nil {
		return nil, fmt.Errorf("generating agent session token: %w", err)
	}
	claimed, err := h.agentSessions().ClaimAgentSessionToken(rec.ID, hashToken(token), tokenDisplayPrefix(token), expiry)
	if err != nil {
		return nil, fmt.Errorf("claiming agent session token: %w", err)
	}
	if !claimed {
		// Another pickup won the race and its token is the one that works.
		// Discarding this one is what keeps a session to a single credential.
		slog.WarnContext(ctx, "discarded agent session token lost to a concurrent pickup", "session", rec.ID)
		return &apigen.AgentSessionPickup{Status: apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED}, nil
	}
	slog.InfoContext(ctx, fmt.Sprintf("agent session collected ttl=%s", agentSessionTTL), "session", rec.ID)
	return &apigen.AgentSessionPickup{
		Status:    apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED,
		Token:     token,
		ExpiresAt: apigen.TimeOf(expiry),
	}, nil
}

// PostV1AgentSessionsRevoke stops a session immediately: a pending request is
// rejected, anything else is revoked. VerifyAuth turns the token away on its
// next request, so this is real revocation rather than a display change.
func (h *Handler) PostV1AgentSessionsRevoke(ctx apigen.Context, req *apigen.AgentSessionRevokeRequest) error {
	if ctx.User == nil {
		return InvalidAuthTokenErr
	}
	if ctx.Delegated && strings.TrimSpace(req.SessionID) != ctx.SessionID {
		return AgentSessionNotFoundErr
	}
	rec, err := h.fetchOwnAgentSession(ctx, req.SessionID)
	if err != nil {
		return err
	}
	status := apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REVOKED
	switch rec.Status {
	case apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING:
		status = apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED
	case apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED, apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REVOKED:
		return nil
	}
	row, err := h.Store.Queries().GetAgentSession(ctx, rec.ID)
	if err != nil {
		return fmt.Errorf("fetching agent session: %w", err)
	}
	session := row.Entity()
	session.Status = status
	if _, err := h.viewedUpdate(ctx, apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, row.ID, apigen.CoreEntityValueOneof{AgentSession: session}); err != nil {
		return fmt.Errorf("revoking agent session: %w", err)
	}
	slog.InfoContext(ctx, fmt.Sprintf("stopped agent session status=%v", status), "session", req.SessionID)
	return nil
}

// fetchOwnAgentSession resolves a session the caller owns. Someone else's id
// and a made-up one are both reported as not found, so a guessed id reveals
// nothing about whether it exists.
func (h *Handler) fetchOwnAgentSession(ctx apigen.Context, id string) (agentsessions.Record, error) {
	if strings.TrimSpace(id) == "" {
		return agentsessions.Record{}, AgentSessionNotFoundErr
	}
	rec, err := h.agentSessions().FetchAgentSession(id)
	if errors.Is(err, agentsessions.ErrNotFound) || (err == nil && rec.UserID != ctx.User.ID) {
		return agentsessions.Record{}, AgentSessionNotFoundErr
	}
	if err != nil {
		return agentsessions.Record{}, fmt.Errorf("fetching agent session: %w", err)
	}
	return rec, nil
}
