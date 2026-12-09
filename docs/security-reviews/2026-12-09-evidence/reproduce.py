#!/usr/bin/env python3
"""Bounded checks against a tree of the repository, via Go overlays; no source edits.

9 December 2026 re-check at v0.0.650. The engine of v0.0.639 to v0.0.644
replaced the internals that most of the earlier tests were written against, so
those no longer compile and are not run here. Three groups of tests run:

- the two registry reproductions of 11 September (OD-11), imported unchanged
  from 2026-09-11-evidence/reproduce.py;
- the reproduction of RR-39 written on 29 November, imported unchanged from
  2026-11-29-evidence/reproduce.py;
- one reproduction written on 9 December, below: RR-38 as it stands since a
  storage error stops the primary.

Each test logs REPRODUCED when the described behaviour is still present
(PASS = still open; FAIL = it no longer reproduces).

Only temporary databases, temporary directories and loopback HTTP servers are
used. No workload is started and nothing outside the test process is contacted.
The test of RR-38 replaces the engine's stop of the process with a hook that
records the call, as the repository's own tests do.

Run: python3 docs/security-reviews/2026-12-09-evidence/reproduce.py [--tree <checkout>]
The tree defaults to the checkout this file sits in. The results are written
beside this file.
"""
import argparse
import importlib.util
import json
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent


def _load(name, directory):
    spec = importlib.util.spec_from_file_location(name, HERE.parent / directory / "reproduce.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


AUDIT_TESTS = {pkg: src for pkg, src in _load("audit_reproduce", "2026-09-11-evidence").TESTS.items() if pkg == "lib/engine/versionprovider"}
NOV29_TESTS = {pkg: src for pkg, src in _load("nov29_reproduce", "2026-11-29-evidence").NOV29_TESTS.items() if pkg == "lib/engine/runner"}

DEC9_TESTS = {
    "app/primary/domain/chunks": r'''
package chunks

import (
	"context"
	"math"
	"sync"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

type recheckStops struct {
	mu   sync.Mutex
	errs []error
}

func (s *recheckStops) hook(_ context.Context, err error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.errs = append(s.errs, err)
}

func (s *recheckStops) last() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if len(s.errs) == 0 {
		return nil
	}
	return s.errs[len(s.errs)-1]
}

func TestRecheckChunkListingIsUnboundedAndAnOversizedRecordStopsThePrimary(t *testing.T) {
	e := newEnv(t, false)
	stops := &recheckStops{}
	e.DB.OnFatal = stops.hook
	ctx := context.Background()
	if _, err := e.Status(ctx); err != nil || stops.last() != nil {
		t.Fatalf("negative control: the archive status must answer before the listing: err=%v stop=%v", err, stops.last())
	}
	const n = 20000
	chunks := make([]apigen.LogChunk, 0, n)
	for i := 0; i < n; i++ {
		chunks = append(chunks, logChunk(uint64(1+i%7), uint32(i), int64(i), byte(i)))
	}
	wire := len((&apigen.ClusterChunksSyncRequest{FromDay: 0, ToDay: math.MaxUint32, Logs: apigen.Some(apigen.LogChunkSet{Chunks: chunks})}).Encode())
	before := e.lastBlock(t)
	resp := e.sync(t, 5, everything(sets{logs: chunks}))
	if int(resp.Created) != n || len(e.rows(t, logKind)) != n {
		t.Fatalf("created %d records, %d rows, want %d", resp.Created, len(e.rows(t, logKind)), n)
	}
	if got := e.lastBlock(t) - before; got != 1 {
		t.Fatalf("the listing took %d blocks, want 1", got)
	}
	if stops.last() != nil {
		t.Fatalf("the listing of %d records stopped the process: %v", n, stops.last())
	}
	huge := []apigen.LogChunk{logChunk(1, 1, 1, 1), logChunk(1, 1, 2, 2)}
	huge[0].SizeBytes, huge[1].SizeBytes = math.MaxInt64, math.MaxInt64
	e.sync(t, 5, &apigen.ClusterChunksSyncRequest{FromDay: 1, ToDay: 1, Logs: apigen.Some(apigen.LogChunkSet{Chunks: huge})})
	if stops.last() != nil {
		t.Fatalf("the two records of 2^63-1 bytes were refused with a stop, want them accepted: %v", stops.last())
	}
	_, statusErr := e.Status(ctx)
	stop := stops.last()
	if stop == nil {
		t.Fatalf("the archive status did not reach the stop of the process after two records whose sizes sum past the 64-bit range (err=%v)", statusErr)
	}
	t.Logf("REPRODUCED: with the archive off, one listing of %d bytes from one node created %d chunk records in a single block, with no limit on count or day range; two further records with a size of 2^63-1 were accepted, and the next read of the archive status called the engine's stop of the process (os.Exit(1) outside a test) with: %v (RR-38).", wire, n, stop)
}

func TestRecheckAChunkSizeOfTwoToThe63StopsThePrimaryOnTheListing(t *testing.T) {
	e := newEnv(t, false)
	stops := &recheckStops{}
	e.DB.OnFatal = stops.hook
	ctx := context.Background()
	if resp := e.sync(t, 5, everything(sets{logs: []apigen.LogChunk{logChunk(1, 1, 1, 1)}})); resp.Created != 1 || stops.last() != nil {
		t.Fatalf("negative control: a listing of one ordinary record must be accepted: created=%d stop=%v", resp.Created, stops.last())
	}
	big := logChunk(1, 2, 1, 2)
	big.SizeBytes = 1 << 63
	_, err := e.Sync(ctx, 5, &apigen.ClusterChunksSyncRequest{FromDay: 2, ToDay: 2, Logs: apigen.Some(apigen.LogChunkSet{Chunks: []apigen.LogChunk{big}})})
	stop := stops.last()
	if stop == nil {
		t.Fatalf("a listing of one record with a size of 2^63 did not reach the stop of the process (err=%v)", err)
	}
	t.Logf("REPRODUCED: a listing from one node that holds one record with a size of 2^63 bytes called the engine's stop of the process (os.Exit(1) outside a test) inside the write, with: %v. The listing returned: %v (RR-38).", stop, err)
}
''',
}


def run(root, tests, name_prefix, pattern):
    with tempfile.TemporaryDirectory(prefix="opendeploy-recheck-overlay-") as temp:
        temp = pathlib.Path(temp)
        replacements = {}
        for index, (package, source) in enumerate(tests.items()):
            testfile = temp / f"{name_prefix}_{index}_test.go"
            testfile.write_text(source)
            replacements[str(root / "backend" / package / f"{name_prefix}_test.go")] = str(testfile)
        overlay = temp / "overlay.json"
        overlay.write_text(json.dumps({"Replace": replacements}))
        cmd = ["go", "test", "-overlay", str(overlay), "-count=1", "-run", pattern, "-v"]
        cmd.extend("./" + package for package in tests)
        result = subprocess.run(cmd, cwd=root / "backend", text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return result.stdout.replace(str(temp) + "/", "")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tree", default=str(HERE.parents[2]))
    root = pathlib.Path(parser.parse_args().tree).resolve()
    head = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=root, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain", "--", "backend"], cwd=root, text=True).strip()
    if dirty:
        head += " plus uncommitted changes under backend/"
    out = [f"# 11 September registry reproductions rerun unchanged against {head} (PASS = behaviour still present)"]
    out.append(run(root, AUDIT_TESTS, "security_audit_20260911", "^TestAudit"))
    out.append(f"# Reproduction of RR-39 written on 29 November, rerun unchanged against {head}")
    out.append(run(root, NOV29_TESTS, "security_recheck_20261129", "^TestRecheckReadinessResume"))
    out.append(f"# Reproduction of RR-38 written on 9 December against {head}")
    out.append(run(root, DEC9_TESTS, "security_recheck_20261209", "^TestRecheck(ChunkListing|AChunkSize)"))
    text = "\n".join(out)
    (HERE / "reproduction-results.txt").write_text(text)
    print(text)


if __name__ == "__main__":
    main()
