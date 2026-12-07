package opendeployrelease

import (
	"context"
	"crypto/sha256"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/lib/repo/github"
)

// releaseServer serves one release whose asset for this architecture is
// content.
func releaseServer(t *testing.T, content string) (*Preparer, *int) {
	t.Helper()
	downloads := new(int)
	var server *httptest.Server
	server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch {
		case strings.HasSuffix(r.URL.Path, "/releases/tags/v1.0.0"):
			fmt.Fprintf(w, `{"tag_name":"v1.0.0","assets":[{"name":%q,"url":%q,"size":%d}]}`, nodesoftware.ReleaseAsset, server.URL+"/asset", len(content))
		case r.URL.Path == "/asset":
			*downloads++
			_, _ = w.Write([]byte(content))
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(server.Close)
	return New(filepath.Join(t.TempDir(), "releases"), github.NewClient(github.WithAPIBaseURL(server.URL))), downloads
}

func sum(s string) []byte { h := sha256.Sum256([]byte(s)); return h[:] }

func nolog(string, ...any) {}

func TestABinaryIsFetchedOnceWithTheHashTheReleaseStates(t *testing.T) {
	p, downloads := releaseServer(t, "binary")
	path, err := p.FetchBinary(context.Background(), "v1.0.0", sum("binary"), nolog)
	if err != nil {
		t.Fatal(err)
	}
	if info, err := os.Stat(path); err != nil || info.Mode().Perm()&0o111 == 0 {
		t.Fatalf("the binary at %s is not executable: %v", path, err)
	}
	if _, err := p.FetchBinary(context.Background(), "v1.0.0", sum("binary"), nolog); err != nil || *downloads != 1 {
		t.Fatalf("a held binary with the hash was downloaded again: downloads = %d, err = %v", *downloads, err)
	}
	if _, err := p.FetchBinary(context.Background(), "v1.0.0", nil, nolog); err != nil {
		t.Fatalf("a release that states no hash uses the binary held: %v", err)
	}
}

func TestABinaryWithAnotherHashIsRefusedAndNotKept(t *testing.T) {
	p, _ := releaseServer(t, "tampered")
	if _, err := p.FetchBinary(context.Background(), "v1.0.0", sum("binary"), nolog); err == nil || !strings.Contains(err.Error(), "the release states") {
		t.Fatalf("a binary with another hash = %v, want a refusal", err)
	}
	path, _ := p.BinaryPath("v1.0.0")
	for _, file := range []string{path, path + ".staged"} {
		if _, err := os.Stat(file); !os.IsNotExist(err) {
			t.Fatalf("%s is kept after a refusal", file)
		}
	}
	if _, err := p.FetchBinary(context.Background(), "v1.0.0", nil, nolog); err == nil {
		t.Fatal("a release that states no hash took a binary the node does not hold")
	}
}
