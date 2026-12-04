package webuihandler

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
)

func newGlobalStateTestHandler(t *testing.T) *Handler {
	t.Helper()
	dir := t.TempDir()
	store := statetest.Open(filepath.Join(dir, "primary.db"))
	secretManager, err := secrets.Initialize(dir, store)
	if err != nil {
		t.Fatalf("secrets.Initialize: %v", err)
	}
	t.Cleanup(func() { store.Close() })
	return &Handler{Store: store, Queries: store.Queries(), Secrets: secretManager}
}

func TestPostV1GlobalEventsReturnsEachSection(t *testing.T) {
	h := newGlobalStateTestHandler(t)
	space, err := nodes.CreateSpace(h.Store, "prod", h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	if _, err := values.CreatePlainValue(h.Store, "log_level", space.ID, 0, h.Store.Self(), "debug"); err != nil {
		t.Fatalf("CreatePlainValueWithVersion: %v", err)
	}
	cfg := createTestDeployment(h.Store, "node-a", space.ID, "api", ptr(remoteDeploymentSpec("nginx", hostNetworking())))

	res, err := h.PostV1GlobalEvents(apigen.Context{Ctx: context.Background()}, &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatalf("PostV1GlobalEvents: %v", err)
	}
	if res.BlockSeq == 0 || !hasFrames(res) || sentOf(frameOf(res)).Len() == 0 || !res.NodeAccess.Present {
		t.Fatalf("expected a snapshot with leaves and the node access list, got %+v", res)
	}
	fold := foldOpening(res)
	if len(fold[apigen.CoreEntityType_CORE_ENTITY_SPACE]) == 0 {
		t.Error("expected at least the created space")
	}
	var foundPlainValue bool
	for _, c := range fold[apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE] {
		if c.Value.PlainValue.Fs.Key == "log_level" && c.Value.PlainValue.Value == "debug" {
			foundPlainValue = true
		}
	}
	if !foundPlainValue {
		t.Errorf("expected log_level config, got %+v", fold[apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE])
	}
	if fold[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT][cfg.Deployment.ID] == nil {
		t.Errorf("expected deployment %d in the bootstrap", cfg.Deployment.ID)
	}
}

func TestPostV1GlobalEventsExcludesDeletedDeployments(t *testing.T) {
	h := newGlobalStateTestHandler(t)
	cfg := createTestDeployment(h.Store, "node-a", 0, "gone", ptr(remoteDeploymentSpec("nginx", hostNetworking())))
	markDeleted(t, h, cfg)

	res, err := h.PostV1GlobalEvents(apigen.Context{Ctx: context.Background()}, &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatalf("PostV1GlobalEvents: %v", err)
	}
	if foldOpening(res)[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT][cfg.Deployment.ID] != nil {
		t.Fatalf("deleted deployment %d must not appear", cfg.Deployment.ID)
	}
}

// A deployment whose delete leaves a version an instance pins stays in the
// tree as that version and the version that deletes it.
func TestPostV1GlobalEventsHoldsTheVersionsOfADeletedDeployment(t *testing.T) {
	h := newGlobalStateTestHandler(t)
	cfg := createTestDeployment(h.Store, "node-a", 0, "pinned", ptr(remoteDeploymentSpec("nginx", hostNetworking())))
	node := ensureTestNode(h.Store, "node-a", "node-a")
	statetest.CreateInstance(h.Store, cfg.Deployment.ID, cfg.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	markDeleted(t, h, cfg)

	res, err := h.PostV1GlobalEvents(apigen.Context{Ctx: context.Background()}, &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatalf("PostV1GlobalEvents: %v", err)
	}
	var versions []uint32
	var deleted bool
	for _, leaf := range leavesOfFrame(frameOf(res)) {
		if leaf.place.EntityType != apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT || leaf.place.EntityID != cfg.Deployment.ID {
			continue
		}
		versions = append(versions, leaf.place.Version)
		deleted = leaf.entity.Value.Deployment == nil
	}
	if len(versions) != 2 || versions[0] != cfg.Version() || versions[1] != cfg.Version()+1 || !deleted {
		t.Fatalf("a deleted deployment with a pinned version is held as versions %v (last deletes = %v)", versions, deleted)
	}
	if foldOpening(res)[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT][cfg.Deployment.ID] != nil {
		t.Fatal("a deleted deployment folds to a live one")
	}
}

func TestGlobalStateRoutesSpeakJSON(t *testing.T) {
	h := newGlobalStateTestHandler(t)
	if _, err := nodes.CreateSpace(h.Store, "prod", h.Store.Self()); err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	cfg := createTestDeployment(h.Store, "node-a", 0, "api", ptr(remoteDeploymentSpec("nginx", hostNetworking())))
	mux := apigen.CreateApiServerMux(h, &apigen.MuxConfig{
		VerifyAuth: func(ctx context.Context, _ http.ResponseWriter, _ *http.Request, _ apigen.AccessPolicy) (apigen.Context, error) {
			return apigen.Context{Ctx: ctx}, nil
		},
	})

	t.Run("global-events", func(t *testing.T) {
		r := httptest.NewRequest(http.MethodPost, "/v1/global/events", strings.NewReader(`{}`))
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set("Accept", "application/json")
		w := httptest.NewRecorder()
		mux.ServeHTTP(w, r)
		if w.Code != http.StatusOK {
			t.Fatalf("status = %d (body %s)", w.Code, w.Body.String())
		}
		if ct := w.Header().Get("Content-Type"); ct != "application/json" {
			t.Fatalf("Content-Type = %q", ct)
		}
		var body map[string]any
		if err := json.Unmarshal(w.Body.Bytes(), &body); err != nil {
			t.Fatalf("body is not JSON: %v (%s)", err, w.Body.String())
		}
		for _, key := range []string{"block", "block_seq", "node_access"} {
			if _, ok := body[key]; !ok {
				t.Errorf("missing %q in JSON body, got keys %v", key, keysOf(body))
			}
		}
		frame, _ := body["block"].(map[string]any)
		core, _ := frame["core"].(map[string]any)
		reported, _ := frame["reported"].(map[string]any)
		changes, _ := core["changes"].([]any)
		var found bool
		for _, c := range changes {
			change := c.(map[string]any)
			if change["entity_type"] != float64(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT) || change["entity_id"] != float64(cfg.Deployment.ID) || change["version"] == nil {
				continue
			}
			leaf, _ := change["leaf"].(map[string]any)
			wrapper, _ := leaf["deployment"].(map[string]any)
			deployment, _ := wrapper["deployment"].(map[string]any)
			metadata, _ := wrapper["metadata"].(map[string]any)
			acceptance, _ := metadata["acceptance"].(map[string]any)
			if deployment == nil || deployment["name"] != "api" || acceptance == nil || acceptance["block_seq"] != float64(cfg.BlockSeq()) {
				t.Errorf("the JSON leaf of the deployment is %v", leaf)
			}
			found = true
		}
		if _, stated := reported["changes"].([]any); !stated || !found || frame["block_seq"] != body["block_seq"] || frame["time"] == float64(0) || core["write_seq"] == float64(0) {
			t.Errorf("the JSON block frame does not state its block, its time and both trees with the deployment as a typed leaf of core: %v", frame)
		}
	})

	t.Run("protobuf stays the default", func(t *testing.T) {
		r := httptest.NewRequest(http.MethodPost, "/v1/global/events", bytes.NewReader((&apigen.EventStreamRequest{}).Encode()))
		w := httptest.NewRecorder()
		mux.ServeHTTP(w, r)
		if ct := w.Header().Get("Content-Type"); ct != "application/protobuf" {
			t.Fatalf("Content-Type = %q, want application/protobuf", ct)
		}
		if _, err := apigen.DecodeEventStreamMsg(w.Body.Bytes()); err != nil {
			t.Fatalf("body did not decode as protobuf: %v", err)
		}
	})
}

func markDeleted(t *testing.T, h *Handler, cfg *apigen.DeploymentRecord) {
	t.Helper()
	statetest.DeleteDeployment(h.Store, apigen.Context{}, cfg.Deployment.ID)
}

func keysOf(m map[string]any) []string {
	out := make([]string, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	return out
}

func ptr[T any](v T) *T {
	return &v
}
