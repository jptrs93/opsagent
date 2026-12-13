#!/usr/bin/env python3
"""Bounded reproductions of four findings, via Go overlays; no source edits.

Each test logs REPRODUCED when the behaviour its finding describes is present
(PASS = the finding stands; FAIL = it no longer reproduces, and the finding
needs a rewrite or a removal).

Only temporary databases, temporary directories and loopback HTTP servers are
used. No workload is started and nothing outside the test process is contacted.

Run: python3 docs/security-reviews/evidence/reproduce.py
The results are written beside this file as reproduction-results.txt.
"""
import json
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]

TESTS = {
    "lib/engine/versionprovider": r'''
package versionprovider
import (
 "context"
 "fmt"
 "net/http"
 "net/http/httptest"
 "strings"
 "testing"
 "github.com/jptrs93/opsagent/backend/lib/engine/imageref"
)
func TestSecurityRegistryRealmCallsLoopback(t *testing.T) {
 calls:=0
 target:=httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter,r *http.Request){calls++;fmt.Fprint(w,`{"token":"synthetic-token"}`)}));defer target.Close()
 _,err:=registryBearerToken(context.Background(),target.Client(),`Bearer realm="`+target.URL+`/audit"`)
 if err!=nil || calls!=1 { t.Fatalf("calls=%d err=%v",calls,err) }
 t.Log("REPRODUCED: registry bearer realm triggers a GET to a loopback HTTP URL (SEC-20).")
}
func TestSecurityRegistryPaginationForwardsBearerToAnotherOrigin(t *testing.T) {
 gotAuth:=""
 sink:=httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter,r *http.Request){gotAuth=r.Header.Get("Authorization");fmt.Fprint(w,`{"tags":["audit"]}`)}));defer sink.Close()
 var registry *httptest.Server
 registry=httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter,r *http.Request){
  if r.URL.Path=="/token" { fmt.Fprint(w,`{"token":"synthetic-registry-token"}`);return }
  if r.Header.Get("Authorization")=="" { w.Header().Set("WWW-Authenticate",`Bearer realm="`+registry.URL+`/token"`);w.WriteHeader(401);return }
  w.Header().Set("Link","<"+sink.URL+`/audit>; rel="next"`);fmt.Fprint(w,`{"tags":[]}`)
 }));defer registry.Close()
 _,err:=listImageTags(context.Background(),registry.Client(),imageref.Repository{Registry:strings.TrimPrefix(registry.URL,"https://"),Name:"audit"})
 if err!=nil {t.Fatal(err)}
 if gotAuth!="Bearer synthetic-registry-token" {t.Fatalf("unexpected header: %q",gotAuth)}
 t.Log("REPRODUCED: non-GHCR registry pagination sends bearer token to another origin over HTTP. All traffic stayed on loopback (SEC-20).")
}
''',
    "lib/engine/runner": r'''
package runner

import (
	"context"
	"os"
	"path/filepath"
	"testing"
)

// The resume path of a warming rollover candidate listens again inside a
// directory a live container holds read-write, then changes the mode of the
// socket by path. This test plays the container: it waits for the socket to
// appear and renames a symlink over it. Both sides are the test process; no
// container is started and the symlink points at a file in a temp directory.
func TestSecurityReadinessResumeChmodFollowsASwappedSymlink(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	r := &containerRunner{ctx: ctx}
	// A short path: a unix socket path is limited to about 100 bytes.
	dir, err := os.MkdirTemp("", "sec01-")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.RemoveAll(dir) })
	if err := os.Chmod(dir, 0o777); err != nil {
		t.Fatal(err)
	}
	target := filepath.Join(t.TempDir(), "host-file")
	sock := filepath.Join(dir, containerReadinessSocketName)
	planted := filepath.Join(dir, "planted")

	const trials = 30000
	won, refused, ran := 0, 0, 0
	var lastErr error
	for i := 0; i < trials && won < 3; i++ {
		ran++
		if err := os.WriteFile(target, []byte("synthetic"), 0o600); err != nil {
			t.Fatal(err)
		}
		if err := os.Chmod(target, 0o600); err != nil {
			t.Fatal(err)
		}
		_ = os.Remove(planted)
		if err := os.Symlink(target, planted); err != nil {
			t.Fatal(err)
		}
		stop, done := make(chan struct{}), make(chan struct{})
		go func() {
			defer close(done)
			for {
				select {
				case <-stop:
					return
				default:
				}
				if fi, err := os.Lstat(sock); err == nil && fi.Mode()&os.ModeSocket != 0 {
					_ = os.Rename(planted, sock)
					return
				}
			}
		}()
		// What resumeReadinessListener does after its Stat of the directory.
		if err := os.Remove(sock); err != nil && !os.IsNotExist(err) {
			t.Fatal(err)
		}
		listener, err := r.listenForReadiness(dir)
		close(stop)
		<-done
		if err != nil {
			refused++
			lastErr = err
		} else {
			listener.close()
		}
		fi, statErr := os.Stat(target)
		if statErr != nil {
			t.Fatal(statErr)
		}
		if fi.Mode().Perm() == 0o666 {
			won++
		}
		_ = os.Remove(sock)
	}
	if won == 0 {
		t.Fatalf("the swap never landed between the bind and the chmod in %d resumes (%d resumes failed, last error %v)", ran, refused, lastErr)
	}
	t.Logf("REPRODUCED: in %d of %d resumes a symlink renamed over readiness.sock after the bind made the agent's chmod set mode 0666 on the file it points at, which started at 0600 outside the run directory (%d resumes failed instead). The loop stops at the third hit. Run as one user on the test machine with a polling goroutine as the container; no container, no root (SEC-01).", won, ran, refused)
}
''',
    "app/primary/domain/chunks": r'''
package chunks

import (
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestSecurityANodeListsAnyNumberOfChunkRecordsOverSeveralRequests(t *testing.T) {
	e := newEnv(t, false)
	const requests = 3
	for day := uint32(20_000); day < 20_000+requests; day++ {
		chunks := make([]apigen.LogChunk, 0, maxSyncChunks)
		for i := 0; i < maxSyncChunks; i++ {
			chunks = append(chunks, logChunk(uint64(1+i%7), day, int64(i), byte(i)))
		}
		resp := e.sync(t, 5, &apigen.ClusterChunksSyncRequest{FromDay: day, ToDay: day, Logs: apigen.Some(apigen.LogChunkSet{Chunks: chunks})})
		if int(resp.Created) != maxSyncChunks {
			t.Fatalf("day %d: created %d records, want %d", day, resp.Created, maxSyncChunks)
		}
	}
	if got := len(e.rows(t, logKind)); got != requests*maxSyncChunks {
		t.Fatalf("%d records, want %d", got, requests*maxSyncChunks)
	}
	t.Logf("REPRODUCED: %d requests of %d chunks each, for %d days, left %d records of one node, with the archive off. Nothing bounds the records of a node, the days it lists or the rate of its requests (SEC-11).", requests, maxSyncChunks, requests, requests*maxSyncChunks)
}
''',
}


def main():
    with tempfile.TemporaryDirectory(prefix="opendeploy-security-overlay-") as temp:
        temp = pathlib.Path(temp)
        replacements = {}
        for index, (package, source) in enumerate(TESTS.items()):
            testfile = temp / f"security_report_{index}_test.go"
            testfile.write_text(source)
            replacements[str(ROOT / "backend" / package / "security_report_test.go")] = str(testfile)
        overlay = temp / "overlay.json"
        overlay.write_text(json.dumps({"Replace": replacements}))
        cmd = ["go", "test", "-overlay", str(overlay), "-count=1", "-run", "^TestSecurity", "-v"]
        cmd.extend("./" + package for package in TESTS)
        result = subprocess.run(cmd, cwd=ROOT / "backend", text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        text = result.stdout.replace(str(temp) + "/", "")
    (HERE / "reproduction-results.txt").write_text(text)
    print(text)


if __name__ == "__main__":
    main()
