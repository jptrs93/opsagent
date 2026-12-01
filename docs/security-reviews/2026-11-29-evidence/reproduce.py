#!/usr/bin/env python3
"""Bounded checks against the tree this file sits in, via Go overlays; no source edits.

29 November 2026 re-check at v0.0.633. Three groups of tests run:

- the two registry reproductions of 11 September, imported unchanged from
  2026-09-11-evidence/reproduce.py;
- the re-check tests of 22 and 23 November, imported unchanged from
  2026-09-13-evidence/reproduce.py. One of them, the reproduction of RR-27,
  is expected to FAIL since the fix of 23 November;
- two reproductions written on 29 November, below: RR-38 and RR-39.

Each test logs one of:
  REPRODUCED  the described behaviour is still present (PASS = still open;
              FAIL = it no longer reproduces)
  CLOSED      the closure criterion is met (PASS = closed)
  HOLDS       an earlier closure still holds (PASS = still closed)

Only temporary databases, temporary directories and loopback HTTP servers are
used. No workload is started and nothing outside the test process is contacted.
Run: python3 docs/security-reviews/2026-11-29-evidence/reproduce.py
"""
import importlib.util
import json
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]


def _load(name, directory):
    spec = importlib.util.spec_from_file_location(name, HERE.parent / directory / "reproduce.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


AUDIT_TESTS = {pkg: src for pkg, src in _load("audit_reproduce", "2026-09-11-evidence").TESTS.items() if pkg == "lib/engine/versionprovider"}
RECHECK_TESTS = _load("recheck_reproduce", "2026-09-13-evidence").RECHECK_TESTS

NOV29_TESTS = {
    "app/primary/domain/chunks": r'''
package chunks

import (
	"context"
	"math"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestRecheckChunkSyncIsUnboundedAndAnOversizedRecordBreaksArchiveStatus(t *testing.T) {
	e := newEnv(t, false)
	ctx := context.Background()
	if _, err := e.Status(ctx); err != nil {
		t.Fatalf("negative control: archive status must answer before the listing: %v", err)
	}
	const n = 20000
	chunks := make([]apigen.LogChunk, 0, n)
	for i := 0; i < n; i++ {
		chunks = append(chunks, logChunk(uint64(1+i%7), uint32(i), int64(i), byte(i)))
	}
	wire := len((&apigen.ClusterChunksSyncRequest{FromDay: 0, ToDay: math.MaxUint32, Logs: apigen.Some(apigen.LogChunkSet{Chunks: chunks})}).Encode())
	before := e.seq(t)
	resp := e.sync(t, 5, everything(sets{logs: chunks}))
	if int(resp.Created) != n || len(e.rows(t, logKind)) != n {
		t.Fatalf("created %d records, %d rows, want %d", resp.Created, len(e.rows(t, logKind)), n)
	}
	if got := e.seq(t) - before; got != 1 {
		t.Fatalf("the listing took %d commits, want 1", got)
	}
	huge := []apigen.LogChunk{logChunk(1, 1, 1, 1), logChunk(1, 1, 2, 2)}
	huge[0].SizeBytes, huge[1].SizeBytes = math.MaxInt64, math.MaxInt64
	e.sync(t, 5, &apigen.ClusterChunksSyncRequest{FromDay: 1, ToDay: 1, Logs: apigen.Some(apigen.LogChunkSet{Chunks: huge})})
	_, err := e.Status(ctx)
	if err == nil {
		t.Fatal("archive status still answers after two records whose sizes sum past the 64-bit range")
	}
	t.Logf("REPRODUCED: with the archive off, one sync request of %d bytes from one node created %d chunk records in a single commit, with no limit on count or day range; two further records with a size of 2^63-1 then make the archive status fail for every node: %v (RR-30).", wire, n, err)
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
func TestRecheckReadinessResumeChmodFollowsASwappedSymlink(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	r := &containerRunner{ctx: ctx}
	// A short path: a unix socket path is limited to about 100 bytes.
	dir, err := os.MkdirTemp("", "rr39-")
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
	t.Logf("REPRODUCED: in %d of %d resumes a symlink renamed over readiness.sock after the bind made the agent's chmod set mode 0666 on the file it points at, which started at 0600 outside the run directory (%d resumes failed instead). The loop stops at the third hit. Run as one user on the test machine with a polling goroutine as the container; no container, no root (RR-39).", won, ran, refused)
}
''',
}


def run(tests, name_prefix, pattern):
    with tempfile.TemporaryDirectory(prefix="opendeploy-recheck-overlay-") as temp:
        temp = pathlib.Path(temp)
        replacements = {}
        for index, (package, source) in enumerate(tests.items()):
            testfile = temp / f"{name_prefix}_{index}_test.go"
            testfile.write_text(source)
            replacements[str(ROOT / "backend" / package / f"{name_prefix}_test.go")] = str(testfile)
        overlay = temp / "overlay.json"
        overlay.write_text(json.dumps({"Replace": replacements}))
        cmd = ["go", "test", "-overlay", str(overlay), "-count=1", "-run", pattern, "-v"]
        cmd.extend("./" + package for package in tests)
        result = subprocess.run(cmd, cwd=ROOT / "backend", text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return result.stdout


def main():
    head = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain", "--", "backend"], cwd=ROOT, text=True).strip()
    if dirty:
        head += " plus uncommitted changes under backend/"
    out = [f"# 11 September registry reproductions rerun unchanged against {head} (PASS = behaviour still present)"]
    out.append(run(AUDIT_TESTS, "security_audit_20260911", "^TestAudit"))
    out.append(f"# Re-check tests of 22 and 23 November rerun unchanged against {head} (see each log line: REPRODUCED, CLOSED or HOLDS)")
    out.append(run(RECHECK_TESTS, "security_recheck_20261122", "^TestRecheck"))
    out.append(f"# Reproductions written on 29 November against {head}")
    out.append(run(NOV29_TESTS, "security_recheck_20261129", "^TestRecheck(ChunkSync|ReadinessResume)"))
    text = "\n".join(out)
    (HERE / "reproduction-results.txt").write_text(text)
    print(text)


if __name__ == "__main__":
    main()
