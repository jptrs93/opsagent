package webuihandler

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const generatorSymbols = "!@#$%^&*()-_=+[]{}"

func generateSecret(t *testing.T, h *Handler, user *apigen.User, req *apigen.SecretGenerateRequest) (*pq.SecretEvent, error) {
	t.Helper()
	return h.secretsGenerate(apigen.Context{Ctx: context.Background(), User: user}, req)
}

func TestGenerateSecretStoresAValueTheCallerNeverSees(t *testing.T) {
	h, user := newAuthTestHandler(t)

	meta, err := generateSecret(t, h, user, &apigen.SecretGenerateRequest{
		Key:  "db-password",
		Spec: apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{}},
	})
	if err != nil {
		t.Fatalf("PostV1SecretsGenerate: %v", err)
	}
	if meta.Value.Fs.Key != "db-password" || meta.SecretID == 0 || len(statetest.ValueVersions(h.Store, meta)) != 1 {
		t.Fatalf("secret = %+v, want a named secret with an id and one version", meta)
	}
	if statetest.ValueVersions(h.Store, meta)[0].Author != user.ID {
		t.Fatalf("Author = %d, want the approving operator %d", statetest.ValueVersions(h.Store, meta)[0].Author, user.ID)
	}

	// The response type has no value field at all, so the only way to confirm
	// something real was stored is to go and reveal it.
	revealed, err := h.PostV1SecretsReveal(apigen.Context{Ctx: context.Background(), User: user},
		&apigen.SecretRevealRequest{SecretID: meta.SecretID, Version: statetest.ValueVersions(h.Store, meta)[0].Version})
	if err != nil {
		t.Fatalf("PostV1SecretsReveal: %v", err)
	}
	if len(revealed.Value) != secrets.DefaultPasswordLength {
		t.Fatalf("stored value is %d bytes, want the %d-byte default", len(revealed.Value), secrets.DefaultPasswordLength)
	}
	if strings.ContainsAny(string(revealed.Value), generatorSymbols) {
		t.Fatalf("value %q contains symbols, which were not requested", revealed.Value)
	}
}

func TestGenerateSecretHonoursTheSpecification(t *testing.T) {
	h, user := newAuthTestHandler(t)

	meta, err := generateSecret(t, h, user, &apigen.SecretGenerateRequest{
		Key:     "api-key",
		SpaceID: 1,
		Spec:    apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{Length: 64, IncludeSymbols: true}},
	})
	if err != nil {
		t.Fatalf("PostV1SecretsGenerate: %v", err)
	}
	revealed, err := h.PostV1SecretsReveal(apigen.Context{Ctx: context.Background(), User: user},
		&apigen.SecretRevealRequest{SecretID: meta.SecretID, Version: statetest.ValueVersions(h.Store, meta)[0].Version})
	if err != nil {
		t.Fatalf("PostV1SecretsReveal: %v", err)
	}
	if len(revealed.Value) != 64 {
		t.Fatalf("value is %d bytes, want the 64 requested", len(revealed.Value))
	}
}

func TestGenerateSecretIsCreateOnly(t *testing.T) {
	h, user := newAuthTestHandler(t)

	req := &apigen.SecretGenerateRequest{Key: "db-password", Spec: apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{}}}
	generated, err := generateSecret(t, h, user, req)
	if err != nil {
		t.Fatalf("first generate: %v", err)
	}
	// Without this guard a caller could append a version over an operator's
	// credential and neither of them could read the result back.
	if _, err := generateSecret(t, h, user, req); !errors.Is(err, SecretAlreadyExistsErr) {
		t.Fatalf("second generate err = %v, want SecretAlreadyExistsErr", err)
	}

	// The same secret set explicitly still rotates, so the guard is on this
	// route and not on the store.
	if _, err := h.secretsSet(apigen.Context{Ctx: context.Background(), User: user},
		&apigen.SecretSetRequest{SecretID: generated.SecretID, Value: []byte("manual")}); err != nil {
		t.Fatalf("PostV1SecretsSet over a generated secret: %v", err)
	}
}

func TestGenerateSecretRejectsBadRequests(t *testing.T) {
	h, user := newAuthTestHandler(t)

	cases := []struct {
		name string
		req  *apigen.SecretGenerateRequest
		want error
	}{
		{"no name", &apigen.SecretGenerateRequest{Spec: apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{}}}, SecretNameRequiredErr},
		{"blank name", &apigen.SecretGenerateRequest{Key: "   ", Spec: apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{}}}, SecretNameRequiredErr},
		{"no specification", &apigen.SecretGenerateRequest{Key: "a"}, SecretGeneratorRequiredErr},
		{"too short", &apigen.SecretGenerateRequest{Key: "a", Spec: apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{Length: 15}}}, SecretPasswordLengthErr},
		{"too long", &apigen.SecretGenerateRequest{Key: "a", Spec: apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{Length: 4097}}}, SecretPasswordLengthErr},
		{"negative", &apigen.SecretGenerateRequest{Key: "a", Spec: apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{Length: -1}}}, SecretPasswordLengthErr},
		{"reserved name", &apigen.SecretGenerateRequest{Key: "internal.mine", SystemSpace: true, Spec: apigen.SecretGenerateRequestSpecOneof{Password: &apigen.SecretPasswordSpec{}}}, SecretReservedNameErr},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if _, err := generateSecret(t, h, user, tc.req); !errors.Is(err, tc.want) {
				t.Fatalf("err = %v, want %v", err, tc.want)
			}
			if _, exists := secrets.IDByName(h.Store.Queries(), 1, strings.TrimSpace(tc.req.Key)); exists {
				t.Fatalf("a rejected request still stored %q", tc.req.Key)
			}
		})
	}
}

// The point of the whole route: what it mints never comes back over the wire,
// only its metadata. Driven through the real mux so the response body is the
// encoded one a caller actually receives, not the handler's return value.
// Whether a given caller may reach the route at all is an authz question and is
// covered in TestEnforcementDelegated.
func TestGenerateSecretNeverEchoesTheValue(t *testing.T) {
	h, user := newAuthTestHandler(t)
	server := httptest.NewServer(apigen.CreateApiServerMux(h, &apigen.MuxConfig{
		VerifyAuth:         h.VerifyAuth,
		MaxRequestBodySize: 1 << 20,
	}))
	t.Cleanup(server.Close)

	token := h.mustToken(t, user.ID, time.Hour)

	post := func(t *testing.T, path, token, body string) (int, map[string]any) {
		t.Helper()
		req, err := http.NewRequest(http.MethodPost, server.URL+path, strings.NewReader(body))
		if err != nil {
			t.Fatalf("building request: %v", err)
		}
		req.Header.Set("Authorization", "Bearer "+token)
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		res, err := server.Client().Do(req)
		if err != nil {
			t.Fatalf("POST %s: %v", path, err)
		}
		defer res.Body.Close()
		var out map[string]any
		_ = json.NewDecoder(res.Body).Decode(&out)
		return res.StatusCode, out
	}

	status, generated := post(t, "/v1/secrets/generate", token,
		`{"key": "db-password", "spec": {"password": {"length": 32}}}`)
	if status != http.StatusOK {
		t.Fatalf("generate: status %d, want 200", status)
	}
	// The receipt states the secret as a typed leaf under its version.
	core, _ := generated["core"].(map[string]any)
	changes, _ := core["changes"].([]any)
	var id, valueVersion float64
	var secret map[string]any
	for _, c := range changes {
		change := c.(map[string]any)
		leaf, _ := change["leaf"].(map[string]any)
		wrapper, ok := leaf["secret"].(map[string]any)
		if !ok {
			continue
		}
		if secret != nil {
			t.Fatalf("generate returned more than the secret: %#v", generated)
		}
		id, _ = change["entity_id"].(float64)
		valueVersion, _ = change["version"].(float64)
		secret, _ = wrapper["secret"].(map[string]any)
	}
	if id == 0 || secret == nil {
		t.Fatalf("generate returned no secret: %#v", generated)
	}
	for _, key := range []string{"sealed", "ciphertext", "nonce", "value"} {
		if v, ok := secret[key]; ok && v != nil && v != "" {
			t.Fatalf("generate exposed secret bytes under %s: %#v", key, generated)
		}
	}
	if valueVersion == 0 {
		t.Fatalf("generate returned no value version: %#v", generated)
	}
	revealBody := fmt.Sprintf(`{"secret_id": %d, "version": %d}`, int(id), int(valueVersion))

	// The value exists and is intact — it was simply never returned by generate.
	status, revealed := post(t, "/v1/secrets/reveal", token, revealBody)
	if status != http.StatusOK {
		t.Fatalf("reveal: status %d, want 200", status)
	}
	value, err := base64.StdEncoding.DecodeString(revealed["value"].(string))
	if err != nil {
		t.Fatalf("decoding revealed value: %v", err)
	}
	if len(value) != 32 {
		t.Fatalf("revealed %d bytes, want the 32 that were requested", len(value))
	}
}
