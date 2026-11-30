package webuihandler

import (
	"net/http"
	"net/http/httptest"
	"regexp"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestAgentInstructionsNameRegisteredRoutes(t *testing.T) {
	mux := apigen.CreateApiServerMux(&Handler{}, &apigen.MuxConfig{})
	seen := map[string]bool{}
	for _, m := range regexp.MustCompile(`(GET|POST) (/v1/[a-z0-9/_-]*[a-z0-9])(/\*)?`).FindAllStringSubmatch(agentInstructionsMarkdown, -1) {
		method, path := m[1], m[2]
		if m[3] != "" {
			continue
		}
		if seen[method+" "+path] {
			continue
		}
		seen[method+" "+path] = true
		if _, pattern := mux.Handler(httptest.NewRequest(method, path, http.NoBody)); pattern == "" {
			t.Errorf("the manual names %s %s, which is not a route", method, path)
		}
	}
	if len(seen) < 40 {
		t.Fatalf("found %d routes in the manual, want at least 40", len(seen))
	}
}
