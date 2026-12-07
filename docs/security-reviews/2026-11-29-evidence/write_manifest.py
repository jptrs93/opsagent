#!/usr/bin/env python3
"""Write manifest.json: commit, commands, headline results and sha256 of every evidence file."""
import hashlib, json, pathlib, platform, re
HERE = pathlib.Path(__file__).resolve().parent
repro = (HERE / "reproduction-results.txt").read_text()
gotests = (HERE / "go-tests.txt").read_text()
fe = (HERE / "frontend-tests.txt").read_text()
scans = {t: json.loads((HERE / f"govulncheck-{t}-summary.json").read_text()) for t in ["host", "linux-amd64", "linux-arm64"]}
audit = json.loads((HERE / "pnpm-audit.json").read_text())
findings = json.loads((HERE / "findings.json").read_text())
files = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(HERE.iterdir()) if p.is_file() and p.name != "manifest.json"}
manifest = {
    "report": "2026-11-29-opendeploy-security-re-review.html",
    "previous_report": "2026-09-13-opendeploy-security-re-review.html",
    "review_date": findings["date"],
    "timezone": "Australia/Sydney",
    "commit": findings["commit"],
    "release": findings["release"],
    "previous_recheck_commit": findings["previous_recheck_commit"],
    "fix_commit": findings["fix_commit"],
    "fix_release": findings["fix_release"],
    "tree_note": "The re-check ran in a separate git worktree at v0.0.633. v0.0.634 was not reviewed. The fix of RR-16 is v0.0.635; its closure check and the VM harness volume checks were run on that commit. RR-11 was closed on 1 December 2026 in v0.0.637 (dbb3741), by a fix and under methodology version 2 of security-severity.md; its checks were run on that commit. RR-23 was closed on 6 December 2026; the fix is in f404d9e, a local commit of 7 December that is not pushed or released and that replaced 25ad872; its checks and the backend tests were run in a worktree at f404d9e on 7 December, only the enrolment paths of the commit were read, and no run of the VM harness is recorded with the re-check.",
    "release_binary_toolchain": "go1.27.4",
    "release_binary_sha256_linux_amd64": "866b2785ffbd3d2de4bba891c18bcb85605a95a94228fe662bc21cb42ae2d1ba",
    "platform": platform.platform(),
    "go": "go1.27.4",
    "vulnerability_database": "https://vuln.go.dev, last modified 2026-11-24T15:56:00Z",
    "commands": {
        "worktree": "git worktree add --detach <dir> v0.0.633; pnpm install --frozen-lockfile (frontend/); go generate ./... (backend/)",
        "go_tests": "go test -count=1 ./... (backend/)",
        "frontend_tests": "pnpm test (frontend/)",
        "frontend_audit": "pnpm audit --json; pnpm audit --prod --json (frontend/)",
        "scans": "govulncheck -json ./... for host, GOOS=linux GOARCH=amd64 and GOOS=linux GOARCH=arm64 (backend/; govulncheck v1.8.0, the version the release workflow pins, built with go1.27.4 into a scratch GOBIN)",
        "scan_summaries": "python3 docs/security-reviews/2026-11-29-evidence/summarize_govulncheck.py <raw.json> <summary.json>",
        "release_toolchain": "gh release download v0.0.633 (linux-amd64 asset and sha256sums.txt); shasum -a 256; go version -m <binary>",
        "reproductions": "python3 docs/security-reviews/2026-11-29-evidence/reproduce.py",
        "fix_closure_check": "python3 docs/security-reviews/2026-11-29-evidence/reproduce_fix.py (in a checkout of the fix)",
        "rr11_checks": "python3 docs/security-reviews/2026-11-29-evidence/reproduce_rr11.py (in a checkout that holds the ACME work)",
        "rr23_checks": "python3 docs/security-reviews/2026-11-29-evidence/reproduce_rr23.py (in a checkout of f404d9e: git worktree add --detach <dir> f404d9ef)",
        "rr23_go_tests": "go test -count=1 ./... (backend/, in the same worktree, with backend/web/dist copied from a built checkout)",
        "fix_vm_harness": "bash testing-vms/run.sh (full wipe); test-results/volume-owner-checks/*.txt",
        "report": "python3 docs/security-reviews/2026-11-29-evidence/build_report.py",
        "validation": "node docs/security-reviews/2026-11-29-evidence/validate_report.cjs",
    },
    "results": {
        "open_findings": len(findings["findings"]),
        "closed_since_audit": len(findings["closed"]),
        "accepted_by_design": len(findings["accepted"]),
        "go_packages_passed": len(re.findall(r"^ok\s", gotests, re.M)),
        "go_packages_failed": len(re.findall(r"^FAIL\t\S+", gotests, re.M)),
        "go_tests_failed": re.findall(r"^--- FAIL: (\S+)", gotests, re.M),
        "frontend_tests_passed": int(re.search(r"^ℹ pass (\d+)", fe, re.M).group(1)),
        "frontend_tests_failed": int(re.search(r"^ℹ fail (\d+)", fe, re.M).group(1)),
        "audit_reproductions_still_passing": len(re.findall(r"^--- PASS: TestAudit", repro, re.M)),
        "audit_reproductions_no_longer_passing": len(re.findall(r"^--- FAIL: TestAudit", repro, re.M)),
        "recheck_checks_passing": len(re.findall(r"^--- PASS: TestRecheck", repro, re.M)),
        "recheck_checks_failing": len(re.findall(r"^--- FAIL: TestRecheck", repro, re.M)),
        "frontend_advisories": len(audit["advisories"]),
        "go_advisories": {t: {"symbol": len(s["symbol_findings"]), "module": len(s["module_findings"])} for t, s in scans.items()},
    },
    "files": files,
}
(HERE / "manifest.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n")
print(json.dumps(manifest["results"], indent=1))
