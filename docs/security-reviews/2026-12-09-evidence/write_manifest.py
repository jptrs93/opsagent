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
    "report": "2026-12-09-opendeploy-security-re-review.html",
    "previous_report": findings["previous_report"],
    "review_date": findings["date"],
    "timezone": "Australia/Sydney",
    "commit": findings["commit"],
    "release": findings["release"],
    "tested_commit": findings["tested_commit"],
    "previous_report_commit": findings["previous_report_commit"],
    "methodology_version": findings["methodology_version"],
    "closed_on_this_date": findings["closed_on_this_date"],
    "retired_on_this_date": findings["retired_on_this_date"],
    "narrowed_after": findings["narrowed_after"],
    "tree_note": "A re-check of the findings and closures of the report of 29 November 2026, read at v0.0.650 (b193377f). It is not an audit of the features added since v0.0.633. The tests and scans ran in a separate git worktree at 955bed54, which is v0.0.650 plus one commit that changes a document. Five reproductions were executed; the other tests of earlier dates no longer compile against the engine and were not run. The VM harness was not run. The changes of rating of 9 December (RR-01, RR-08, RR-29, RR-38) are the reviewer's and are not confirmed by the owner. RR-38 was narrowed the same day by a fix released in v0.0.651; its checks were run at the tree of that release, and the finding is back at Medium. v0.0.651 is one commit on v0.0.650, so 955bed54 is not in the repository; it held one document more than v0.0.650. v0.0.651 also holds work this re-check did not read.",
    "release_binary_toolchain": "go1.27.4",
    "release_binary_revision": "b193377ff3f5bcd2400d0a085413ba0cdcab5d01",
    "release_binary_sha256_linux_amd64": "5f909b2751f5154a29b6488abd97de2a90d47b793e1150e1424815152e870aab",
    "platform": platform.platform(),
    "go": "go1.27.4",
    "vulnerability_database": "https://vuln.go.dev, last modified 2026-12-04T21:12:45Z",
    "commands": {
        "worktree": "git worktree add --detach <dir> 955bed54; pnpm install --frozen-lockfile (frontend/); go generate ./... (backend/)",
        "go_tests": "go test -count=1 ./... (backend/)",
        "frontend_tests": "pnpm test (frontend/)",
        "frontend_audit": "pnpm audit --json; pnpm audit --prod --json (frontend/)",
        "scans": "govulncheck -json ./... for host, GOOS=linux GOARCH=amd64 and GOOS=linux GOARCH=arm64 (backend/; govulncheck v1.8.0, the version the release workflow pins, built with go1.27.4 into a scratch GOBIN)",
        "scan_summaries": "python3 docs/security-reviews/2026-12-09-evidence/summarize_govulncheck.py <raw.json> <summary.json>",
        "release_toolchain": "gh release download v0.0.650 (linux-amd64 asset and sha256sums.txt); shasum -a 256; go version -m <binary>",
        "reproductions": "python3 docs/security-reviews/2026-12-09-evidence/reproduce.py --tree <the worktree>",
        "rr38_fix_checks": "python3 docs/security-reviews/2026-12-09-evidence/reproduce_rr38_fix.py --tree <a checkout at v0.0.651>",
        "report": "python3 docs/security-reviews/2026-12-09-evidence/build_report.py",
        "validation": "node docs/security-reviews/2026-12-09-evidence/validate_report.cjs",
    },
    "results": {
        "open_findings": len(findings["findings"]),
        "closed_or_retired_since_audit": len(findings["closed"]),
        "open_by_severity": {sev: sum(1 for f in findings["findings"] if f["severity"] == sev) for sev in ["Critical", "High", "Medium", "Low"]},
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
