#!/usr/bin/env python3
"""Closure check for RR-16, run against the tree this file sits in, via a Go overlay; no source edits.

RR-16 was fixed in v0.0.635, after the re-check of 29 November 2026. The other
reproductions in this directory were run against v0.0.633 by reproduce.py and
are not repeated here.

The test logs CLOSED when an agent start leaves the volume, asset cache and
Nix store roots at mode 0700, including roots that an earlier release created
at 0755. PASS = closed. Against v0.0.634 or earlier the test fails.

Only a temporary directory is used.
Run from a checkout of v0.0.635 or later:
  python3 docs/security-reviews/2026-11-29-evidence/reproduce_fix.py
"""
import json
import pathlib
import subprocess
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]

TEST = r'''
package ainit

import (
	"os"
	"path/filepath"
	"testing"
)

func TestRecheckDataRootsAreClosedToLocalUsers(t *testing.T) {
	dataDir := filepath.Join(t.TempDir(), "opendeploy")
	for _, suffix := range []string{"-volumes", "-assets", "-nix"} {
		if err := os.MkdirAll(dataDir+suffix, 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.Chmod(dataDir+suffix, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	var cfg StaticConfiguration
	ensureStaticDirs(CommandSecondary, &cfg, dataDir)
	for name, path := range map[string]string{"volumes": cfg.VolumesDir, "asset cache": cfg.AssetCacheDir, "Nix stores": cfg.NixStoresDir} {
		info, err := os.Stat(path)
		if err != nil {
			t.Fatal(err)
		}
		if got := info.Mode().Perm(); got != 0o700 {
			t.Fatalf("NOT CLOSED: the %s root is mode %o after an agent start, so a local user can enter it (RR-16)", name, got)
		}
	}
	t.Logf("CLOSED: an agent start sets the volume, asset cache and Nix store roots to 0700, including roots an earlier release left at 0755, so a local user cannot list the asset cache or enter a volume directory (RR-16)")
}
'''


def main():
    head = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain", "--", "backend"], cwd=ROOT, text=True).strip()
    if dirty:
        head += " plus uncommitted changes under backend/"
    with tempfile.TemporaryDirectory(prefix="opendeploy-recheck-overlay-") as temp:
        temp = pathlib.Path(temp)
        testfile = temp / "security_recheck_20261129_fix_test.go"
        testfile.write_text(TEST)
        overlay = temp / "overlay.json"
        overlay.write_text(json.dumps({"Replace": {str(ROOT / "backend/ainit/security_recheck_20261129_fix_test.go"): str(testfile)}}))
        result = subprocess.run(
            ["go", "test", "-overlay", str(overlay), "-count=1", "-run", "^TestRecheckDataRootsAreClosedToLocalUsers$", "-v", "./ainit"],
            cwd=ROOT / "backend", text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    text = f"# RR-16 closure check against {head} (PASS = closed)\n{result.stdout}"
    (HERE / "rr16-closure-check.txt").write_text(text)
    print(text)


if __name__ == "__main__":
    main()
