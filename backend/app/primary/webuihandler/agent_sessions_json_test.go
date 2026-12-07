package webuihandler

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// The instructions document hand-writes curl calls against this API, so the
// JSON field names and status numbers it tells an agent to expect are verified
// here over real HTTP rather than through the Go handler signatures.
func TestAgentSessionHandshakeOverJSON(t *testing.T) {
	h, user := newAuthTestHandler(t)
	server := httptest.NewServer(apigen.CreateApiServerMux(h, &apigen.MuxConfig{
		VerifyAuth:         h.VerifyAuth,
		MaxRequestBodySize: 1 << 20,
	}))
	t.Cleanup(server.Close)

	post := func(t *testing.T, path, body string) map[string]any {
		t.Helper()
		req, err := http.NewRequest(http.MethodPost, server.URL+path, strings.NewReader(body))
		if err != nil {
			t.Fatalf("building request: %v", err)
		}
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		res, err := server.Client().Do(req)
		if err != nil {
			t.Fatalf("POST %s: %v", path, err)
		}
		defer res.Body.Close()
		if res.StatusCode != http.StatusOK {
			t.Fatalf("POST %s: status %d", path, res.StatusCode)
		}
		if ct := res.Header.Get("Content-Type"); !strings.HasPrefix(ct, "application/json") {
			t.Fatalf("POST %s: content type %q, want JSON", path, ct)
		}
		var out map[string]any
		if err := json.NewDecoder(res.Body).Decode(&out); err != nil {
			t.Fatalf("decoding %s: %v", path, err)
		}
		return out
	}

	invite := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{})
	refused := func(t *testing.T, body string) int {
		t.Helper()
		req, err := http.NewRequest(http.MethodPost, server.URL+"/v1/agent-sessions/request-start", strings.NewReader(body))
		if err != nil {
			t.Fatalf("building request: %v", err)
		}
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		res, err := server.Client().Do(req)
		if err != nil {
			t.Fatalf("POST request-start: %v", err)
		}
		defer res.Body.Close()
		return res.StatusCode
	}
	if got := refused(t, `{"user_id": 1}`); got != http.StatusUnauthorized {
		t.Fatalf("a request by user id: status %d, want 401", got)
	}
	if got := refused(t, `{"invite": "`+invite.Token+`x"}`); got != http.StatusUnauthorized {
		t.Fatalf("a request with a wrong secret: status %d, want 401", got)
	}

	// Step 1, exactly as the instructions spell it.
	started := post(t, "/v1/agent-sessions/request-start", `{"invite": "`+invite.Token+`"}`)
	id, _ := started["session_id"].(string)
	if id == "" {
		t.Fatalf("request-start returned no id: %#v", started)
	}
	if code, _ := started["approval_code"].(string); code == "" {
		t.Fatalf("request-start returned no approval_code: %#v", started)
	}
	if status, _ := started["status"].(float64); int(status) != 1 {
		t.Fatalf("status = %v, want 1 (PENDING) as documented", started["status"])
	}

	// Step 2 before approval: pending, and pointedly no token.
	pending := post(t, "/v1/agent-sessions/get-session", `{"session_id": "`+id+`"}`)
	if status, _ := pending["status"].(float64); int(status) != 1 {
		t.Fatalf("status = %v, want 1 (PENDING)", pending["status"])
	}
	if token, _ := pending["token"].(string); token != "" {
		t.Fatal("a pending get-session handed out a token")
	}

	if err := h.agentSessionsApprove(h.operatorCtx(t, user), id); err != nil {
		t.Fatalf("the approval of an agent session: %v", err)
	}

	collected := post(t, "/v1/agent-sessions/get-session", `{"session_id": "`+id+`"}`)
	if status, _ := collected["status"].(float64); int(status) != 2 {
		t.Fatalf("status = %v, want 2 (APPROVED) as documented", collected["status"])
	}
	token, _ := collected["token"].(string)
	if token == "" {
		t.Fatalf("approved get-session returned no token: %#v", collected)
	}

	// Step 3: the collected token authenticates a scoped endpoint, and stops
	// doing so the moment the operator revokes it.
	authed := func(t *testing.T) int {
		t.Helper()
		req, err := http.NewRequest(http.MethodPost, server.URL+"/v1/global/events", strings.NewReader(`{}`))
		if err != nil {
			t.Fatalf("building request: %v", err)
		}
		req.Header.Set("Authorization", "Bearer "+token)
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		res, err := server.Client().Do(req)
		if err != nil {
			t.Fatalf("authenticated request: %v", err)
		}
		defer res.Body.Close()
		return res.StatusCode
	}

	if got := authed(t); got != http.StatusOK {
		t.Fatalf("collected token status = %d, want 200", got)
	}
	if err := h.PostV1AgentSessionsRevoke(h.operatorCtx(t, user), &apigen.AgentSessionRevokeRequest{SessionID: id}); err != nil {
		t.Fatalf("PostV1AgentSessionsRevoke: %v", err)
	}
	if got := authed(t); got != http.StatusUnauthorized {
		t.Fatalf("status after revoke = %d, want 401", got)
	}
}

// The browser and the worker speak binary protobuf, and so may an agent.
func TestAgentSessionRequestStartOverProtobuf(t *testing.T) {
	h, user := newAuthTestHandler(t)
	server := httptest.NewServer(apigen.CreateApiServerMux(h, &apigen.MuxConfig{
		VerifyAuth:         h.VerifyAuth,
		MaxRequestBodySize: 1 << 20,
	}))
	t.Cleanup(server.Close)
	invite := h.mustAgentInvite(t, user, apigen.AgentSessionInvite{})

	res, err := server.Client().Post(server.URL+"/v1/agent-sessions/request-start", "application/x-protobuf",
		bytes.NewReader((&apigen.AgentSessionRequestStartRequest{Invite: invite.Token}).Encode()))
	if err != nil {
		t.Fatalf("POST request-start: %v", err)
	}
	defer res.Body.Close()
	body, err := io.ReadAll(res.Body)
	if err != nil || res.StatusCode != http.StatusOK {
		t.Fatalf("status %d, %v: %s", res.StatusCode, err, body)
	}
	started, err := apigen.DecodeAgentSessionRequest(body)
	if err != nil {
		t.Fatalf("decoding the answer: %v", err)
	}
	if started.SessionID == "" || started.ApprovalCode == "" || started.Status != apigen.AgentSessionStatus_AGENT_SESSION_STATUS_PENDING {
		t.Fatalf("request-start = %+v, want a pending request with its code", started)
	}
	if err := h.agentSessionsApprove(h.operatorCtx(t, user), started.SessionID); err != nil {
		t.Fatalf("the approval of an agent session: %v", err)
	}
	got, err := h.PostV1AgentSessionsGetSession(bg(), &apigen.AgentSessionGetRequest{SessionID: started.SessionID})
	if err != nil || got.Token == "" {
		t.Fatalf("pickup = %#v, %v, want a token", got, err)
	}
}
