#!/usr/bin/env python3
"""Checks of the fix of RR-38 (v0.0.651), via a Go overlay; no source edits.

Three groups run against the tree named with --tree:

- the two reproductions of 9 December, imported unchanged from reproduce.py.
  A FAIL means the behaviour no longer reproduces;
- one check of what the fix leaves, below: a node can still list any number of
  records over several requests. A PASS means it is still present;
- the tests the fix added to the repository. A PASS means the closure holds.

Run: python3 docs/security-reviews/2026-12-09-evidence/reproduce_rr38_fix.py [--tree <checkout>]
The results are written beside this file as rr38-fix-checks.txt.
"""
import argparse
import importlib.util
import pathlib
import subprocess

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("dec9_reproduce", HERE / "reproduce.py")
dec9 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(dec9)

LEFT_TESTS = {
    "app/primary/domain/chunks": r'''
package chunks

import (
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestFixCheckANodeStillListsAnyNumberOfRecordsOverSeveralRequests(t *testing.T) {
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
	t.Logf("REMAINS: %d requests of %d chunks each, for %d days, left %d records of one node, with the archive off. Nothing bounds the records of a node, the days it lists or the rate of its requests (RR-38).", requests, maxSyncChunks, requests, requests*maxSyncChunks)
}
''',
}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tree", default=str(HERE.parents[2]))
    root = pathlib.Path(parser.parse_args().tree).resolve()
    tag = subprocess.run(["git", "describe", "--tags", "--exact-match", "HEAD"], cwd=root, text=True, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout.strip()
    head = tag or subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=root, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain", "--", "backend"], cwd=root, text=True).strip()
    if dirty:
        head += " plus uncommitted changes under backend/"
    out = [f"# The two reproductions of RR-38 of 9 December, run unchanged against {head} (FAIL = the behaviour no longer reproduces)"]
    out.append(dec9.run(root, dec9.DEC9_TESTS, "security_recheck_20261209", "^TestRecheck(ChunkListing|AChunkSize)"))
    out.append(f"# What the fix leaves, against {head} (PASS = still present)")
    out.append(dec9.run(root, LEFT_TESTS, "security_fix_check_rr38", "^TestFixCheck"))
    out.append(f"# The tests the fix added, at {head} (PASS = the closure holds)")
    cmd = ["go", "test", "-count=1", "-v", "-run", "^(TestValueLawsOfTheChunks|TestSyncRefusesAChunkThatBreaksAValueLaw|TestSyncRefusesAListingAboveTheLimitOfOneRequest|TestStatusSumsSizesPastTheRangeOfAnInteger)$", "./apigen/", "./app/primary/domain/chunks/"]
    out.append(subprocess.run(cmd, cwd=root / "backend", text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT).stdout)
    text = "\n".join(out)
    (HERE / "rr38-fix-checks.txt").write_text(text)
    print(text)


if __name__ == "__main__":
    main()
