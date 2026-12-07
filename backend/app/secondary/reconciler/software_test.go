package reconciler

import (
	"context"
	"crypto/sha256"
	"fmt"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"slices"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/opendeployrelease"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/lib/repo/github"
)

func testReleases(t *testing.T, content string) *opendeployrelease.Preparer {
	t.Helper()
	var server *httptest.Server
	server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch {
		case strings.Contains(r.URL.Path, "/releases/tags/"):
			fmt.Fprintf(w, `{"tag_name":"v1.0.0","assets":[{"name":%q,"url":%q,"size":%d}]}`, nodesoftware.ReleaseAsset, server.URL+"/asset", len(content))
		case r.URL.Path == "/asset":
			_, _ = w.Write([]byte(content))
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(server.Close)
	return opendeployrelease.New(filepath.Join(t.TempDir(), "releases"), github.NewClient(github.WithAPIBaseURL(server.URL)))
}

func wantAgent(version string, content string) apigen.NodeSoftware {
	h := sha256.Sum256([]byte(content))
	release := apigen.SoftwareRelease{Version: version, Sha256: apigen.Some(h[:])}
	return apigen.NodeSoftware{Agent: release, Net: release}
}

// waitFor polls the software until done holds, as an install runs on a
// goroutine of its own.
func waitFor(t *testing.T, done func() bool) {
	t.Helper()
	deadline := time.Now().Add(5 * time.Second)
	for !done() {
		if time.Now().After(deadline) {
			t.Fatal("the install did not finish")
		}
		time.Sleep(10 * time.Millisecond)
	}
}

func TestTheWantedAgentIsInstalledFromABinaryWithItsHash(t *testing.T) {
	installed := make(chan string, 1)
	s := &software{releases: testReleases(t, "agent v1"), agent: apigen.RunningRelease{Version: "v0.9.0"}, changed: func() {},
		install: func(_ context.Context, binary string) error { installed <- binary; return nil }}
	s.want(context.Background(), wantAgent("v1.0.0", "agent v1"))
	select {
	case binary := <-installed:
		if sum, _ := opendeployrelease.FileSHA256(binary); fmt.Sprintf("%x", sum) != fmt.Sprintf("%x", sha256.Sum256([]byte("agent v1"))) {
			t.Fatalf("installed %s with another content", binary)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("the wanted agent was not installed")
	}
	s.want(context.Background(), apigen.NodeSoftware{Agent: apigen.SoftwareRelease{Version: "v0.9.0"}})
	select {
	case binary := <-installed:
		t.Fatalf("the agent that runs was installed again from %s", binary)
	case <-time.After(50 * time.Millisecond):
	}
}

func agentFailure(s *software) (string, bool) {
	_, failures, settled := s.outcome()
	for _, f := range failures {
		if f.Part == apigen.ReconcilePart_RECONCILE_PART_AGENT {
			return f.Reason, settled
		}
	}
	return "", false
}

func TestAnAgentThatFailsIsStatedAndNotTriedAgainAtOnce(t *testing.T) {
	var calls, changed atomic.Int32
	s := &software{releases: testReleases(t, "tampered"), agent: apigen.RunningRelease{Version: "v0.9.0"}, changed: func() { changed.Add(1) },
		install: func(context.Context, string) error { calls.Add(1); return nil }}
	wanted := wantAgent("v1.0.0", "agent v1")
	s.proxy = apigen.Some(apigen.ProxyStatus{Version: "v1.0.0", Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING})})
	s.want(context.Background(), wanted)
	waitFor(t, func() bool { _, ok := agentFailure(s); return ok })
	reason, _ := agentFailure(s)
	waitFor(t, func() bool { return changed.Load() > 0 })
	if !strings.Contains(reason, "the release states") || calls.Load() != 0 {
		t.Fatalf("failure = %q, installs = %d, want v1.0.0 refused for its hash and nothing installed", reason, calls.Load())
	}
	s.upgradeAgent(context.Background())
	s.mu.Lock()
	installing := s.installing
	s.mu.Unlock()
	if installing != "" {
		t.Fatalf("a release that failed was tried again within %s", agentRetry)
	}

	other := wanted
	other.Agent.Version = "v0.9.0"
	s.mu.Lock()
	s.wanted = apigen.Some(other)
	s.mu.Unlock()
	if _, failures, settled := s.outcome(); !settled || len(failures) != 0 {
		t.Fatalf("the failure of a release that is not wanted any more is stated: settled = %v, failures = %+v", settled, failures)
	}
}

func TestTheSoftwareHasAnOutcomeOnceTheAgentAndTheProxyHaveOne(t *testing.T) {
	release := func(version string) apigen.SoftwareRelease { return apigen.SoftwareRelease{Version: version} }
	runner := func(status apigen.RunningStatus) apigen.Maybe[apigen.RunnerStatus] {
		return apigen.Some(apigen.RunnerStatus{Status: status})
	}
	failedImage := apigen.Some(apigen.PreparerStatus{Inputs: apigen.InputsStatus_INPUTS_STATUS_READY, Image: apigen.Some(apigen.ImageStatus_IMAGE_STATUS_FAILED)})
	for _, tc := range []struct {
		name     string
		agent    string
		proxy    apigen.Maybe[apigen.ProxyStatus]
		settled  bool
		failures []apigen.ReconcilePart
	}{
		{"no status of the proxy", "v2", apigen.Maybe[apigen.ProxyStatus]{}, false, nil},
		{"the agent of another release", "v1", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_RUNNING)}), false, nil},
		{"the proxy of another release", "v2", apigen.Some(apigen.ProxyStatus{Version: "v1", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_RUNNING)}), false, nil},
		{"the proxy starting", "v2", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_STARTING)}), false, nil},
		{"both run", "v2", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_RUNNING)}), true, nil},
		{"the proxy crashed", "v2", apigen.Some(apigen.ProxyStatus{Version: "v2", Runner: runner(apigen.RunningStatus_RUNNING_STATUS_CRASHED)}), true, []apigen.ReconcilePart{apigen.ReconcilePart_RECONCILE_PART_PROXY}},
		{"the image failed", "v2", apigen.Some(apigen.ProxyStatus{Version: "v2", Preparer: failedImage}), true, []apigen.ReconcilePart{apigen.ReconcilePart_RECONCILE_PART_PROXY}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			s := &software{agent: apigen.RunningRelease{Version: tc.agent}, proxy: tc.proxy,
				wanted: apigen.Some(apigen.NodeSoftware{Agent: release("v2"), Net: release("v2")})}
			status, failures, settled := s.outcome()
			var parts []apigen.ReconcilePart
			for _, f := range failures {
				parts = append(parts, f.Part)
			}
			if settled != tc.settled || !slices.Equal(parts, tc.failures) || settled && !status.Present {
				t.Fatalf("settled = %v with the failures %v and the proxy %+v, want settled = %v with the failures %v", settled, parts, status, tc.settled, tc.failures)
			}
		})
	}
	if _, failures, settled := (&software{agent: apigen.RunningRelease{Version: "v1"}}).outcome(); !settled || len(failures) != 0 {
		t.Fatal("a node that is told no software has no outcome")
	}
}
