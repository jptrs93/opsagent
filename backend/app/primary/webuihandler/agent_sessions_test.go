package webuihandler

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func bg() apigen.Context { return apigen.Context{Ctx: context.Background()} }

func (h *Handler) operatorCtx(t *testing.T, user *apigen.User) apigen.Context {
	t.Helper()
	ctx, err := h.verifyToken(h.mustToken(t, user.ID, 48*time.Hour))
	if err != nil {
		t.Fatalf("VerifyAuth on a fresh session: %v", err)
	}
	return ctx
}

// mustAgentInvite creates an agent session invite of the user as its browser
// does.
func (h *Handler) mustAgentInvite(t *testing.T, user *apigen.User, invite apigen.AgentSessionInvite) *agentInviteCreated {
	t.Helper()
	invite.UserID = user.ID
	created, err := h.postAgentInvite(h.operatorCtx(t, user), invite)
	if err != nil {
		t.Fatalf("the create of an agent session invite: %v", err)
	}
	return created
}

// mustRequestStart asks for a session of the user with a new invite of the
// user.
func (h *Handler) mustRequestStart(t *testing.T, user *apigen.User) *apigen.AgentSessionRequest {
	t.Helper()
	req, err := h.PostV1AgentSessionsRequestStart(bg(), &apigen.AgentSessionRequestStartRequest{Invite: h.mustAgentInvite(t, user, apigen.AgentSessionInvite{}).Token})
	if err != nil {
		t.Fatalf("PostV1AgentSessionsRequestStart: %v", err)
	}
	return req
}

// The whole point of the flow: an agent with no credential ends up holding a
// working one, but only after a real user approved it.
func TestAgentSessionRequestApprovePickup(t *testing.T) {
	h, user := newAuthTestHandler(t)
	invite := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{Label: "laptop"})
	req, err := h.PostV1AgentSessionsRequestStart(bg(), &apigen.AgentSessionRequestStartRequest{Invite: invite.Token})
	if err != nil {
		t.Fatalf("PostV1AgentSessionsRequestStart: %v", err)
	}
	session, err := h.Store.Queries().GetAgentSession(context.Background(), req.SessionID)
	if err != nil {
		t.Fatal(err)
	}
	link, err := h.Store.Queries().GetAgentSessionInvite(context.Background(), invite.ID)
	if err != nil {
		t.Fatal(err)
	}
	if session.Invite != invite.ID || session.UserID != user.ID || link.Invite.Uses != 1 || link.Meta.BlockSeq() != session.Meta.BlockSeq() {
		t.Fatalf("session = %+v, invite = %+v in block %d, want the session of the invite and its use counted in block %d", session, link.Invite, link.Meta.BlockSeq(), session.Meta.BlockSeq())
	}
	if a := session.Meta.Authorship; a.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_AGENT_SESSION_INVITE || a.Author != invite.ID {
		t.Fatalf("the request is authored by %v %d, want the invite %d", a.AuthorKind, a.Author, invite.ID)
	}

	if req.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING {
		t.Fatalf("status = %v, want PENDING", req.Status)
	}
	if req.ApprovalCode == "" || !strings.Contains(req.ApprovalCode, "-") {
		t.Fatalf("approval code = %q, want a grouped code", req.ApprovalCode)
	}

	before, err := h.PostV1AgentSessionsGetSession(bg(), &apigen.AgentSessionGetRequest{SessionID: req.SessionID})
	if err != nil {
		t.Fatalf("PostV1AgentSessionsGetSession: %v", err)
	}
	if before.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING || before.Token != "" {
		t.Fatalf("pickup before approval = %#v, want PENDING with no token", before)
	}

	if err := h.agentSessionsApprove(h.operatorCtx(t, user), req.SessionID); err != nil {
		t.Fatalf("the approval of an agent session: %v", err)
	}

	got, err := h.PostV1AgentSessionsGetSession(bg(), &apigen.AgentSessionGetRequest{SessionID: req.SessionID})
	if err != nil {
		t.Fatalf("PostV1AgentSessionsGetSession after approval: %v", err)
	}
	if got.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED || got.Token == "" {
		t.Fatalf("pickup = %#v, want APPROVED with a token", got)
	}

	r := httptest.NewRequest(http.MethodGet, "/v1/anything", nil)
	r.Header.Set("Authorization", "Bearer "+got.Token)
	policy := fullSessionPolicy
	if _, err := h.VerifyAuth(context.Background(), httptest.NewRecorder(), r, policy); err != nil {
		t.Fatalf("collected token failed VerifyAuth: %v", err)
	}
}

// The token is delivered once. A second pickup must not hand out another one,
// or a leaked request id would keep minting credentials.
func TestAgentSessionTokenIsDeliveredOnce(t *testing.T) {
	h, user := newAuthTestHandler(t)
	req := h.mustRequestStart(t, user)
	if err := h.agentSessionsApprove(h.operatorCtx(t, user), req.SessionID); err != nil {
		t.Fatalf("the approval of an agent session: %v", err)
	}

	first, err := h.PostV1AgentSessionsGetSession(bg(), &apigen.AgentSessionGetRequest{SessionID: req.SessionID})
	if err != nil || first.Token == "" {
		t.Fatalf("first pickup = %#v, err = %v", first, err)
	}
	second, err := h.PostV1AgentSessionsGetSession(bg(), &apigen.AgentSessionGetRequest{SessionID: req.SessionID})
	if err != nil {
		t.Fatalf("second pickup: %v", err)
	}
	if second.Token != "" {
		t.Fatal("second pickup returned a token")
	}
	if second.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED {
		t.Fatalf("second pickup status = %v, want APPROVED", second.Status)
	}
}

// Two agents polling at once must not both walk away with a working token.
func TestConcurrentPickupMintsExactlyOneToken(t *testing.T) {
	h, user := newAuthTestHandler(t)
	req := h.mustRequestStart(t, user)
	if err := h.agentSessionsApprove(h.operatorCtx(t, user), req.SessionID); err != nil {
		t.Fatalf("the approval of an agent session: %v", err)
	}

	const callers = 8
	var wg sync.WaitGroup
	tokens := make([]string, callers)
	for i := range callers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			res, err := h.PostV1AgentSessionsGetSession(bg(), &apigen.AgentSessionGetRequest{SessionID: req.SessionID})
			if err == nil {
				tokens[i] = res.Token
			}
		}()
	}
	wg.Wait()

	issued := 0
	for _, token := range tokens {
		if token != "" {
			issued++
		}
	}
	if issued != 1 {
		t.Fatalf("issued %d tokens, want exactly 1", issued)
	}
}

// Only one request may be open per user, so an operator is never asked to
// choose between two identical-looking approvals.
func TestSecondRequestWhileOnePendingIsRejected(t *testing.T) {
	h, user := newAuthTestHandler(t)
	invite := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{})
	if _, err := h.PostV1AgentSessionsRequestStart(bg(), &apigen.AgentSessionRequestStartRequest{Invite: invite.Token}); err != nil {
		t.Fatalf("PostV1AgentSessionsRequestStart: %v", err)
	}

	for _, token := range []string{invite.Token, h.mustAgentInvite(t, user, apigen.AgentSessionInvite{}).Token} {
		_, err := h.PostV1AgentSessionsRequestStart(bg(), &apigen.AgentSessionRequestStartRequest{Invite: token})
		if !errors.Is(err, AgentSessionRequestPendingErr) {
			t.Fatalf("a second request: %v, want AgentSessionRequestPendingErr", err)
		}
		var apiErr apigen.ApiErr
		if !errors.As(err, &apiErr) || apiErr.Code != http.StatusConflict {
			t.Fatalf("err = %v, want a 409", err)
		}
	}
	link, err := h.Store.Queries().GetAgentSessionInvite(context.Background(), invite.ID)
	if err != nil || link.Invite.Uses != 1 {
		t.Fatalf("invite = %+v, %v, want one request counted", link.Invite, err)
	}
}

// A request names a link a user made. Nothing else opens one: not a user id,
// not a token of another kind, not a secret the link does not hold.
func TestRequestStartNeedsTheTokenOfAnAgentSessionInvite(t *testing.T) {
	h, user := newAuthTestHandler(t)
	invite := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{})
	other := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{})
	_, secret, _ := strings.Cut(other.Token, ".")
	for name, token := range map[string]string{
		"no token":                    "",
		"a user id":                   fmt.Sprint(user.ID),
		"a token of no kind":          "nonsense",
		"the secret of another link":  fmt.Sprintf("%s%d.%s", agentInviteTokenKind, invite.ID, secret),
		"a link that does not exist":  fmt.Sprintf("%s%d.%s", agentInviteTokenKind, invite.ID+9, secret),
		"the token of a user session": h.mustToken(t, user.ID, time.Hour),
		"a node invite token":         fmt.Sprintf("%s%d.%s", nodeInviteTokenKind, other.ID, secret),
	} {
		if _, err := h.PostV1AgentSessionsRequestStart(bg(), &apigen.AgentSessionRequestStartRequest{Invite: token}); !errors.Is(err, AgentSessionInviteInvalidErr) {
			t.Fatalf("%s: %v, want AgentSessionInviteInvalidErr", name, err)
		}
	}
	rows, err := h.Store.Queries().ListAllAgentSessions(context.Background())
	if err != nil || len(rows) != 0 {
		t.Fatalf("refused requests left the sessions %+v, %v", rows, err)
	}
}

// A link that is revoked, past its expiry or used up opens no request, and
// says so apart from a link the server does not know.
func TestRequestStartWithAClosedLinkIsRefused(t *testing.T) {
	h, user := newAuthTestHandler(t)
	ctx := h.operatorCtx(t, user)
	start := func(token string) (*apigen.AgentSessionRequest, error) {
		return h.PostV1AgentSessionsRequestStart(bg(), &apigen.AgentSessionRequestStartRequest{Invite: token})
	}

	revoked := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{})
	if _, err := h.agentInvitesRevoke(ctx, revoked.ID); err != nil {
		t.Fatalf("the revoke of an agent session invite: %v", err)
	}
	expired := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{ExpiresAt: time.Now().Add(-time.Minute).Truncate(time.Second)})
	once := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{MaxUses: apigen.Some(uint32(1))})
	first, err := start(once.Token)
	if err != nil {
		t.Fatalf("the one request of a link: %v", err)
	}
	if err := h.PostV1AgentSessionsRevoke(ctx, &apigen.AgentSessionRevokeRequest{SessionID: first.SessionID}); err != nil {
		t.Fatalf("PostV1AgentSessionsRevoke: %v", err)
	}
	for name, token := range map[string]string{"a revoked link": revoked.Token, "an expired link": expired.Token, "a used up link": once.Token} {
		_, err := start(token)
		if !errors.Is(err, AgentSessionInviteClosedErr) {
			t.Fatalf("%s: %v, want AgentSessionInviteClosedErr", name, err)
		}
	}
	if _, err := start(h.mustAgentInvite(t, user, apigen.AgentSessionInvite{}).Token); err != nil {
		t.Fatalf("a request with an open link: %v", err)
	}
}

// A user makes links for itself alone, and nobody else sees or revokes them.
// The hash of the token reaches no viewer.
func TestAnAgentSessionInviteBelongsToItsUser(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	admin, owner, viewer, agent := enforceCtx(1, false), enforceCtx(2, false), enforceCtx(3, false), enforceCtx(2, true)
	agent.SessionEntityID = 7

	for name, ctx := range map[string]apigen.Context{"a cluster admin": admin, "another user": viewer, "an agent session of the user": agent} {
		if _, err := h.postAgentInvite(ctx, apigen.AgentSessionInvite{UserID: 2}); !errors.Is(err, state.ErrDenied) {
			t.Fatalf("%s created an agent session invite of user 2: %v, want ErrDenied", name, err)
		}
	}
	created, err := h.postAgentInvite(owner, apigen.AgentSessionInvite{UserID: 2, Label: "laptop"})
	if err != nil {
		t.Fatalf("a user creates an agent session invite for itself: %v", err)
	}
	row, err := h.Store.Queries().GetAgentSessionInvite(context.Background(), created.ID)
	_, secret, _ := strings.Cut(created.Token, ".")
	if err != nil || string(row.Invite.TokenHash.Value) != string(hashToken(secret)) {
		t.Fatalf("invite = %+v, %v, want the hash of the secret its author made", row.Invite, err)
	}

	seen := visibleOpening(t, h, owner)[agentInviteEntityT][created.ID]
	if seen == nil || seen.Value.AgentSessionInvite.Label != "laptop" {
		t.Fatalf("the user sees %+v, want its invite %d", seen, created.ID)
	}
	if seen.Value.AgentSessionInvite.TokenHash.Present {
		t.Fatal("a viewer was sent the hash of the token of an agent session invite")
	}
	if seen := visibleOpening(t, h, agent)[agentInviteEntityT][created.ID]; seen == nil || seen.Value.AgentSessionInvite.TokenHash.Present {
		t.Fatalf("an agent session of the user sees %+v, want the invite without its hash", seen)
	}
	for name, ctx := range map[string]apigen.Context{"a cluster admin": admin, "another user": viewer} {
		if seen := visibleOpening(t, h, ctx)[agentInviteEntityT]; len(seen) != 0 {
			t.Fatalf("%s sees the agent session invites %+v of user 2", name, seen)
		}
		if _, err := h.agentInvitesRevoke(ctx, created.ID); !errors.Is(err, state.ErrAgentSessionInviteNotFound) {
			t.Fatalf("%s revoked an agent session invite of user 2: %v, want ErrAgentSessionInviteNotFound", name, err)
		}
	}
	if _, err := h.agentInvitesRevoke(agent, created.ID); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("an agent session of the user revoked its invite: %v, want ErrDenied", err)
	}
	frame, err := h.agentInvitesRevoke(owner, created.ID)
	if err != nil || frame == nil {
		t.Fatalf("the revoke of an agent session invite = %+v, %v", frame, err)
	}
	if got := writtenEntity(frame, agentInviteEntityT).entity.Value.AgentSessionInvite; !got.RevokedAt.Present || got.TokenHash.Present {
		t.Fatalf("the receipt of the revoke = %+v, want it revoked and without its hash", got)
	}
	row, err = h.Store.Queries().GetAgentSessionInvite(context.Background(), created.ID)
	if err != nil || !row.Invite.RevokedAt.Present || string(row.Invite.TokenHash.Value) != string(hashToken(secret)) {
		t.Fatalf("revoked invite = %+v, %v, want it revoked with the hash of its token", row.Invite, err)
	}
}

// The token of a link opens a request and nothing else.
func TestAnAgentSessionInviteTokenIsNoBearer(t *testing.T) {
	h, user := newAuthTestHandler(t)
	invite := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{})
	r := httptest.NewRequest(http.MethodGet, "/v1/anything", nil)
	r.Header.Set("Authorization", "Bearer "+invite.Token)
	if _, err := h.VerifyAuth(context.Background(), httptest.NewRecorder(), r, fullSessionPolicy); err == nil {
		t.Fatal("the token of an agent session invite authenticated")
	}
}

// An approval nobody collects must expire rather than sitting open forever.
func TestApprovedSessionExpiresUncollected(t *testing.T) {
	h, user := newAuthTestHandler(t)
	req := h.mustRequestStart(t, user)
	if err := h.agentSessionsApprove(h.operatorCtx(t, user), req.SessionID); err != nil {
		t.Fatalf("the approval of an agent session: %v", err)
	}
	shrinkTTL(t, &agentSessionPickupTTL)

	got, err := h.PostV1AgentSessionsGetSession(bg(), &apigen.AgentSessionGetRequest{SessionID: req.SessionID})
	if err != nil {
		t.Fatalf("PostV1AgentSessionsGetSession: %v", err)
	}
	if got.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED || got.Token != "" {
		t.Fatalf("pickup = %#v, want REJECTED with no token", got)
	}
	rec, err := h.agentSessions().FetchAgentSession(req.SessionID)
	if err != nil {
		t.Fatalf("FetchAgentSession: %v", err)
	}
	if rec.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED {
		t.Fatalf("the poll wrote the status %v, want the session left as it was approved", rec.Status)
	}
}

// Approval is the step that turns an anonymous request into access, so it must
// be the request's own user doing it.
func TestApproveIsScopedToTheRequestedUser(t *testing.T) {
	h, user := newAuthTestHandler(t)
	other := &apigen.User{ID: 2, Authentication: apigen.UserAuthentication{WebAuthnID: user.Authentication.WebAuthnID}, Name: apigen.Some("other")}
	statetest.WriteUser(h.Store, other)
	req := h.mustRequestStart(t, user)

	row, err := h.Store.Queries().GetAgentSession(context.Background(), req.SessionID)
	if err != nil {
		t.Fatal(err)
	}
	approve := func(v *apigen.CoreEntityValueOneof) {
		v.AgentSession.Status, v.AgentSession.ApprovedAt = apigen.AgentSessionStatus_AGENT_SESSION_STATUS_APPROVED, revokedNow()
	}
	if _, err := statetest.ViewedUpdateBy(h.Store, apigen.UserAuthor(other.ID), agentSessionEntityT, row.ID, approve); !errors.Is(err, state.ErrSessionNotFound) {
		t.Fatalf("the approval by another user: %v, want ErrSessionNotFound", err)
	}
	if _, err := statetest.ViewedUpdateBy(h.Store, apigen.UserAuthor(user.ID).InAgentSession(row.ID), agentSessionEntityT, row.ID, approve); !errors.Is(err, state.ErrSessionNotFound) && !errors.Is(err, state.ErrDenied) {
		t.Fatalf("the approval by an agent session: %v, want a refusal of access", err)
	}
	rec, err := h.agentSessions().FetchAgentSession(req.SessionID)
	if err != nil {
		t.Fatalf("FetchAgentSession: %v", err)
	}
	if rec.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING {
		t.Fatalf("status = %v, want the request still PENDING", rec.Status)
	}
}

// Approving twice must not re-issue or re-scope a session.
func TestApproveTwiceIsRejected(t *testing.T) {
	h, user := newAuthTestHandler(t)
	req := h.mustRequestStart(t, user)
	ctx := h.operatorCtx(t, user)
	if err := h.agentSessionsApprove(ctx, req.SessionID); err != nil {
		t.Fatalf("the approval of an agent session: %v", err)
	}
	if err := h.agentSessionsApprove(ctx, req.SessionID); err == nil {
		t.Fatal("expected a second approval to fail")
	}
}

// Rejecting a pending request must close it, not revoke a session that never
// existed.
func TestRevokeOnAPendingRequestRejectsIt(t *testing.T) {
	h, user := newAuthTestHandler(t)
	req := h.mustRequestStart(t, user)

	if err := h.PostV1AgentSessionsRevoke(h.operatorCtx(t, user), &apigen.AgentSessionRevokeRequest{SessionID: req.SessionID}); err != nil {
		t.Fatalf("PostV1AgentSessionsRevoke: %v", err)
	}
	rec, err := h.agentSessions().FetchAgentSession(req.SessionID)
	if err != nil {
		t.Fatalf("FetchAgentSession: %v", err)
	}
	if rec.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_REJECTED {
		t.Fatalf("status = %v, want REJECTED", rec.Status)
	}
	got, err := h.PostV1AgentSessionsGetSession(bg(), &apigen.AgentSessionGetRequest{SessionID: req.SessionID})
	if err != nil {
		t.Fatalf("PostV1AgentSessionsGetSession: %v", err)
	}
	if got.Token != "" {
		t.Fatal("a rejected request handed out a token")
	}
}

// A pending row exists in the table but backs no credential, so nothing that
// carries its id as a jti may authenticate.
func TestPendingSessionIDDoesNotAuthenticate(t *testing.T) {
	h, user := newAuthTestHandler(t)
	req := h.mustRequestStart(t, user)

	token, err := mintToken(agentTokenKind, req.SessionID)
	if err != nil {
		t.Fatalf("mintToken: %v", err)
	}
	r := httptest.NewRequest(http.MethodGet, "/v1/anything", nil)
	r.Header.Set("Authorization", "Bearer "+token)
	policy := fullSessionPolicy
	if _, err := h.VerifyAuth(context.Background(), httptest.NewRecorder(), r, policy); err == nil {
		t.Fatal("a token minted against a pending request authenticated")
	}
}

// The instructions are the one unauthenticated page an operator hands out, so
// they must render for a real user and refuse a made-up one.
func TestAgentInstructionsRender(t *testing.T) {
	h, user := newAuthTestHandler(t)
	mux := apigen.CreateApiServerMux(h, &apigen.MuxConfig{VerifyAuth: h.VerifyAuth})

	invite := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{})
	url := "/v1/agent-sessions/instructions?invite=" + invite.Token
	w := httptest.NewRecorder()
	mux.ServeHTTP(w, httptest.NewRequest(http.MethodGet, url, nil))
	if w.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200 (body %s)", w.Code, w.Body.String())
	}
	body := w.Body.String()
	if !strings.Contains(body, "/v1/agent-sessions/request-start") {
		t.Fatal("instructions omit the request-start endpoint")
	}
	if !strings.Contains(body, fmt.Sprintf(`'{"invite": "%s"}'`, invite.Token)) {
		t.Fatalf("instructions did not carry the token of the link: %s", body)
	}
	if strings.Contains(body, "user_id\":") {
		t.Fatal("instructions still ask for a session by user id")
	}
	// The page is an agent's only map of the API, so it has to name the
	// shapes the server actually serves: the frame of leaves and the
	// log/metrics endpoints an operator may grant.
	for _, want := range []string{"/v1/global/events", "`block`", "`core`", "`reported`", "`write_seq`", "`changes`", "`leaf`", "`metadata`", "`acceptance.block_seq`", "`removed`", "`entity_type`", "`entity_id`", "`secrets_status`", "`scheduling.restart_generation`", "/v1/write", "`operation_group_id`", "dedicated_nodes", "/v1/deployments/log-query", "/v1/deployments/run-report", "/v1/metrics/query", "/v1/metrics/latest", "/v1/metrics/nodes/query", "/v1/metrics/nodes/latest", "/v1/user-sessions/*"} {
		if !strings.Contains(body, want) {
			t.Fatalf("instructions omit %s", want)
		}
	}
	for _, retired := range []string{"deployment_configs", "/v1/global/snapshot", "deployment_events", "after_seq", "/v1/nodes/list", "/v1/network-policies/list", "/v1/personal-sessions", "SecretEvent", "DeploymentEvent", "`reset`", "`mutations`", "`meta`", "updated_seq", "value_version", "/v1/deployments/get", "/v1/secrets/status", "/list"} {
		if strings.Contains(body, retired) {
			t.Fatalf("instructions still describe the retired %s shape", retired)
		}
	}
	if ct := w.Header().Get("Content-Type"); !strings.HasPrefix(ct, "text/markdown") {
		t.Fatalf("content type = %q, want markdown", ct)
	}

	status := func(query string) int {
		w := httptest.NewRecorder()
		mux.ServeHTTP(w, httptest.NewRequest(http.MethodGet, "/v1/agent-sessions/instructions"+query, nil))
		return w.Code
	}
	if got := status(""); got != http.StatusBadRequest {
		t.Fatalf("no link status = %d, want 400", got)
	}
	for name, query := range map[string]string{
		"a user id":      fmt.Sprintf("?user_id=%d", user.ID),
		"a wrong secret": "?invite=" + invite.Token + "x",
		"no such link":   fmt.Sprintf("?invite=%s%d.secret", agentInviteTokenKind, invite.ID+9),
	} {
		want := http.StatusUnauthorized
		if name == "a user id" {
			want = http.StatusBadRequest
		}
		if got := status(query); got != want {
			t.Fatalf("%s: status = %d, want %d", name, got, want)
		}
	}
	if _, err := h.agentInvitesRevoke(h.operatorCtx(t, user), invite.ID); err != nil {
		t.Fatalf("the revoke of an agent session invite: %v", err)
	}
	if got := status("?invite=" + invite.Token); got != http.StatusGone {
		t.Fatalf("revoked link status = %d, want 410", got)
	}
}

// A browser following the link should get something readable rather than a
// download prompt.
func TestAgentInstructionsServeHTMLToBrowsers(t *testing.T) {
	h, user := newAuthTestHandler(t)
	mux := apigen.CreateApiServerMux(h, &apigen.MuxConfig{VerifyAuth: h.VerifyAuth})

	r := httptest.NewRequest(http.MethodGet, "/v1/agent-sessions/instructions?invite="+h.mustAgentInvite(t, user, apigen.AgentSessionInvite{}).Token, nil)
	r.Header.Set("Accept", "text/html,application/xhtml+xml")
	w := httptest.NewRecorder()
	mux.ServeHTTP(w, r)

	if ct := w.Header().Get("Content-Type"); !strings.HasPrefix(ct, "text/html") {
		t.Fatalf("content type = %q, want html", ct)
	}
	if !strings.Contains(w.Body.String(), "<pre>") {
		t.Fatal("html wrapper missing")
	}
}

// Approval codes exist to be read aloud, so they must avoid the glyphs that get
// misread between the agent's output and the operator's screen.
func TestApprovalCodesAvoidAmbiguousCharacters(t *testing.T) {
	for range 200 {
		code, err := generateApprovalCode()
		if err != nil {
			t.Fatalf("generateApprovalCode: %v", err)
		}
		if len(code) != 8 || code[3] != '-' {
			t.Fatalf("code = %q, want XXX-XXXX", code)
		}
		if strings.ContainsAny(code, "ILOU") {
			t.Fatalf("code %q contains an ambiguous character", code)
		}
	}
}

// shrinkTTL makes an already-created session count as expired, which is how the
// TTL branches get exercised without sleeping or rewriting stored timestamps.
func shrinkTTL(t *testing.T, ttl *time.Duration) {
	t.Helper()
	original := *ttl
	*ttl = time.Nanosecond
	t.Cleanup(func() { *ttl = original })
}
