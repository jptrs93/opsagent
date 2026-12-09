#!/usr/bin/env python3
"""Build the security re-review HTML of 9 December 2026 from finding data and source excerpts.

This report continues 2026-11-29-opendeploy-security-re-review.html, which
described v0.0.633 (5738fcdc) with later fixes layered on it up to 7 December.
That page is kept as it stood. Here every open finding was read again at
v0.0.650 (b193377f), and excerpts of open findings are read from that commit.
Closed rows link to the commit they were recorded against, and the rows closed
on 9 December and the accepted position link to v0.0.650. A finding with a
"commit" of its own, RR-38 after its fix of the same day, is read from that
commit.
"""
import collections
import html
import json
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[3]
EVIDENCE = pathlib.Path(__file__).resolve().parent
COMMIT = "2ea3af1e8f141b0fff85012d1ed766af6c35b16f"
BASELINE = "8e28a9f1b79e850ea773811448089616cc48fb24"
SEPT16 = "60d73bcb152cf52a4650b394d9ff505dc71f63cc"
UPDATED_ISO = "2026-12-09"
PREVIOUS_REPORT = "2026-11-29-opendeploy-security-re-review.html"
EARLIER_REPORT = "2026-09-13-opendeploy-security-re-review.html"
REPO = "https://github.com/jptrs93/opsagent/blob/"
OUT = EVIDENCE.parent / "2026-12-09-opendeploy-security-re-review.html"
RELEASE_BINARY_SHA256 = "5f909b2751f5154a29b6488abd97de2a90d47b793e1150e1424815152e870aab"
e = html.escape

from findings_data import (  # noqa: E402
    FINDINGS, CLOSED, ACCEPTED, DEC9_COMMIT as RECHECK, DEC9_TAG as RELEASE, DEC9_DATE as RECHECK_DATE, DEC9_TESTED_COMMIT as TESTED,
    DEC9_KEPT_SOURCES, DEC9_CLOSED, DEC9_CLOSED_SUMMARY, RECHECK_COMMIT as NOV29, RECHECK_TAG as NOV29_TAG, RECHECK_DATE as NOV29_DATE,
    PREVIOUS_RECHECK_COMMIT as NOV22, FIX_COMMIT, FIX2_COMMIT, FIX2_TAG, FIX2_DATE, FIX3_COMMIT, FIX3_TAG, FIX4_DATE, FIX5_TAG, FIX5_DATE,
)

SEVERITY_ORDER = {"Critical": 0, "High": 1, "Medium": 2, "Low": 3}
ORIGIN_LABEL = {
    "audit": "11 Sep audit",
    "review": "12 Sep assessment",
    "new": "13 Sep re-review",
    "recheck": "Raised 22 Nov",
    "nov29": "Raised 29 Nov",
}
NOTE_LABEL = {"23 November 2026": "Update", FIX2_DATE: "Update", FIX4_DATE: "Update", FIX5_DATE: "Update"}

for _f in FINDINGS:
    if _f["id"] in DEC9_KEPT_SOURCES:
        for _path, _first, _last in _f["sources"]:
            assert subprocess.run(["git", "diff", "--quiet", NOV29, RECHECK, "--", _path], cwd=ROOT).returncode == 0, f"{_f['id']} keeps its source ranges, and {_path} changed between the two commits"


def source_link(path, line, commit=None):
    base = REPO + (commit or RECHECK) + "/"
    return f'<a href="{e(base+path)}#L{line}" target="_blank" rel="noopener noreferrer">{e(path)}:{line}</a>'


def excerpt(path, first, last, commit=None):
    lines = subprocess.check_output(["git", "show", f"{commit or RECHECK}:{path}"], cwd=ROOT, text=True).splitlines()
    assert first <= last <= len(lines), (path, first, last, len(lines))
    code = "\n".join(f"{i:4}  {lines[i-1]}" for i in range(first, last + 1))
    return f'<div class="excerpt">{source_link(path, first, commit)}<pre><code>{e(code)}</code></pre></div>'


def refs(items):
    return " · ".join(f'<a href="{e(url)}" target="_blank" rel="noopener noreferrer">{e(title)}</a>' for title, url in items)


def badge(sev):
    return f'<span class="badge {sev.lower()}">{e(sev)}</span>'


ROADMAP_IDS = []


def ids(*wanted):
    open_ids = {f["id"] for f in FINDINGS}
    missing = [i for i in wanted if i not in open_ids]
    assert not missing, f"roadmap names findings that are not open: {missing}"
    ROADMAP_IDS.extend(wanted)
    return ", ".join(wanted)


ordered = sorted(FINDINGS, key=lambda f: (SEVERITY_ORDER[f["severity"]], f["id"]))
counts = collections.Counter(f["severity"] for f in FINDINGS)
by_origin = collections.Counter(f["origin"] for f in FINDINGS)

cards = []
for f in ordered:
    sections = "".join(
        f'<div><h4>{label}</h4><p>{e(f[key])}</p></div>'
        for key, label in [
            ("trigger", "Prerequisites"),
            ("evidence", "Why it happens"),
            ("validation", "Validation and limits"),
            ("fix", "Recommended fix"),
            ("close", "Closure criteria"),
        ]
    )
    prior = f'<span class="prior">Previously {e(f["prior"])}</span>' if f.get("prior") else ""
    notes = "".join(
        f'<p class="recheck"><strong>{NOTE_LABEL.get(date, "Re-check")}, {e(date)}.</strong> {e(text)}</p>'
        for date, text in reversed(f["history"])
    )
    if f.get("rating"):
        notes = f'<p class="recheck"><strong>Rating.</strong> {e(f["rating"])}</p>' + notes
    cards.append(f'''<article class="finding" id="{f['id']}" data-severity="{f['severity'].lower()}" data-origin="{f['origin']}">
    <div class="finding-meta">{badge(f['severity'])}<span>{f['id']} · {e(f['area'])}</span><span class="origin">{e(ORIGIN_LABEL[f['origin']])}</span>{prior}<span class="verification">{e(f['status'])}</span></div>
    <h3>{e(f['title'])}</h3><p class="impact">{e(f['impact'])}</p>{notes}
    <div class="finding-body">{sections}</div>
    <details><summary>Source evidence <span>{e(f['cwe'])}</span></summary>{''.join(excerpt(*s, commit=f.get('commit')) for s in f['sources'])}</details>
    {'<p class="references">'+refs(f['refs'])+'</p>' if f.get('refs') else ''}</article>''')

index_rows = "".join(
    f'<tr><td><a href="#{f["id"]}">{f["id"]}</a></td><td>{badge(f["severity"])}</td><td><a href="#{f["id"]}">{e(f["title"])}</a></td>'
    f'<td>{e(ORIGIN_LABEL[f["origin"]])}{("<small>was " + e(f["prior"]) + "</small>") if f.get("prior") else ""}</td><td>{e(f["status"])}</td></tr>'
    for f in ordered
)
closed_rows = "".join(
    f'<tr><td>{e(c["id"])}</td><td>{e(c["title"])}</td><td>{badge(c["prior"])}</td><td>{e(c["how"])}</td><td>{" ".join(source_link(p, l, c["commit"]) for p, l in c["sources"])}</td></tr>'
    for c in CLOSED
)
stats = "".join(
    f'<div class="stat {name.lower()}"><strong>{counts[name]}</strong><span>{name}</span></div>'
    for name in ["Critical", "High", "Medium", "Low"]
)
stats += f'<div class="stat closed"><strong>{len(CLOSED)}</strong><span>Closed since 11 Sep</span></div>'
stats += f'<div class="stat accepted"><strong>{len(ACCEPTED)}</strong><span>Accepted by design</span></div>'
accepted_rows = "".join(
    f'<tr><td>{e(a["id"])}</td><td>{e(a["title"])}</td><td>{badge(a["prior"])}</td><td><code>{e(a["position"])}</code></td><td>{e(a["why"])}</td><td>{" ".join(source_link(p, l, a.get("commit", COMMIT)) for p, l in a["sources"])}</td></tr>'
    for a in ACCEPTED
)

stats = stats.replace("Closed since 11 Sep", "Closed or retired since 11 Sep")

scans = {t: json.loads((EVIDENCE / f"govulncheck-{t}-summary.json").read_text()) for t in ["host", "linux-amd64", "linux-arm64"]}
scan_left = sum(len(s["symbol_findings"]) + len(s["module_findings"]) for s in scans.values())
assert scan_left == 0, "the scan is no longer clean; RR-28 cannot stay closed and the dependency section needs a table"
audit = json.loads((EVIDENCE / "pnpm-audit.json").read_text())
npm_rows = []
for a in audit["advisories"].values():
    installed = ", ".join(sorted({x["version"] for x in a.get("findings", [])}))
    npm_rows.append(
        f'<tr><td>{e(a["module_name"])} <small>{e(installed)}</small></td><td><a href="{e(a["url"])}">{e(a["github_advisory_id"])}</a><small>{e(a["title"])}</small></td>'
        f'<td>{e(a["severity"])}</td><td><code>{e(a["patched_versions"])}</code></td></tr>'
    )
npm_counts = collections.Counter(a["severity"] for a in audit["advisories"].values())
npm_total = sum(npm_counts.values())

repro = (EVIDENCE / "reproduction-results.txt").read_text()
go_tests = (EVIDENCE / "go-tests.txt").read_text()
fe_tests = (EVIDENCE / "frontend-tests.txt").read_text()
go_passed = len(re.findall(r"^ok\s", go_tests, re.M))
go_untested = len(re.findall(r"\[no test files\]", go_tests))
assert go_passed and not re.findall(r"^(FAIL|--- FAIL)", go_tests, re.M), "the test run changed; rewrite the sentence about it"
fe_passed = int(re.search(r"^ℹ pass (\d+)", fe_tests, re.M).group(1))
fe_failed = int(re.search(r"^ℹ fail (\d+)", fe_tests, re.M).group(1))
fe_skipped = int(re.search(r"^ℹ skipped (\d+)", fe_tests, re.M).group(1))
assert fe_failed == 0 and fe_skipped == 0, "the frontend run changed; rewrite the sentence about it"
REPRO = [
    ("TestAuditRegistryRealmCallsLoopback", "OD-11 registry realm reaches loopback (test of 11 September, unchanged)"),
    ("TestAuditRegistryPaginationForwardsBearerToAnotherOrigin", "OD-11 bearer forwarded to another origin (test of 11 September, unchanged)"),
    ("TestRecheckReadinessResumeChmodFollowsASwappedSymlink", "RR-39 a symlink renamed over the readiness socket during a resume makes the chmod land on a file outside the run directory; function level, no container (test of 29 November, unchanged)"),
    ("TestRecheckChunkListingIsUnboundedAndAnOversizedRecordStopsThePrimary", "RR-38 one listing of 20,000 chunk records from one node is one block; two records with a size of 2^63-1 are accepted, and the next read of the archive status reaches the engine's stop of the process (written 9 December)"),
    ("TestRecheckAChunkSizeOfTwoToThe63StopsThePrimaryOnTheListing", "RR-38 one record with a size of 2^63 reaches the engine's stop of the process inside the write (written 9 December)"),
]
repro_rows = []
for name, meaning in REPRO:
    assert f"--- PASS: {name}" in repro, f"{name} did not reproduce; the finding and this table need a rewrite"
    repro_rows.append(f'<tr><td><code>{e(name)}</code></td><td>{e(meaning)}</td><td><span class="badge open">Still reproduces</span></td></tr>')
assert len(re.findall(r"^--- (PASS|FAIL): Test", repro, re.M)) == len(REPRO), "the log holds a test the table does not list"

CSS = (EVIDENCE / "_style.css").read_text()
JS = (EVIDENCE / "_script.js").read_text()
R7, R12, T7, N7, C7, S7, P7, F7, X7, Y7 = RECHECK[:7], RECHECK[:12], TESTED[:7], NOV29[:7], COMMIT[:7], SEPT16[:7], NOV22[:7], FIX_COMMIT[:7], FIX2_COMMIT[:7], FIX3_COMMIT[:7]
Z7 = FIX5_TAG
fix_checks = (EVIDENCE / "rr38-fix-checks.txt").read_text()
for _name in ["TestRecheckChunkListingIsUnboundedAndAnOversizedRecordStopsThePrimary", "TestRecheckAChunkSizeOfTwoToThe63StopsThePrimaryOnTheListing"]:
    assert f"--- FAIL: {_name}" in fix_checks, f"{_name} reproduces at the fix; RR-38 is not narrowed"
for _name in ["TestFixCheckANodeStillListsAnyNumberOfRecordsOverSeveralRequests", "TestValueLawsOfTheChunks", "TestSyncRefusesAChunkThatBreaksAValueLaw", "TestSyncRefusesAListingAboveTheLimitOfOneRequest", "TestStatusSumsSizesPastTheRangeOfAnInteger"]:
    assert f"--- PASS: {_name}" in fix_checks, f"{_name} did not pass at the fix"
total = len(FINDINGS)
left_today = [c["id"] for c in DEC9_CLOSED]
assert left_today == ["RR-17", "RR-15", "RR-40"] and total == 38, "the open list changed; rewrite the summary, the status history and the remediation order"
assert (counts["Critical"], counts["High"], counts["Medium"], counts["Low"]) == (0, 0, 26, 12), "the ratings changed; rewrite the summary and the rating notes"

roadmap = f'''<div class="callout" style="margin-bottom:17px"><strong>First: roll out {Z7}, then finish RR-38</strong><p>{Z7} closes the stop of the primary that a worker's chunk record caused, and a cluster on {RELEASE} has the stop until it is upgraded. Then bound the records of one node and the days it may list. Three more items have a short fix and a clear test. Bind and set the mode of the readiness socket where the container cannot reach it. Refuse a status whose clock is the epoch. Verify the current password outside the engine's goroutine and put the account routes under the credential limiter.</p><p class="small">{ids("RR-38", "RR-39", "RR-29", "RR-31")} · owners: cluster protocol, runtime, authentication</p></div><div class="roadmap"><div><span class="phase">01 / THE BOUNDARY BETWEEN SPACES</span><h3>A reference the caller cannot view reads as unknown</h3><p>Require view on the deployment a mount or an address names, and run the access checks before any comparison of spaces, in the network policy write and in the move preview. Reject a DNS label that another deployment of the space already resolves to. Let an administrator reserve the host ports of services the platform does not know about.</p><p class="small">{ids("RR-03", "RR-05", "RR-20", "RR-34")} · owners: deployments, ingress plan, network</p></div><div><span class="phase">02 / BOUND THE WORKLOAD, THE BUILD AND THE WORKER</span><h3>Defaults for what a deployment does not state</h3><p>Give every workload a pids limit and a default for memory and CPU where the deployment states none. Apply the default seccomp profile and drop CAP_NET_RAW and the setuid, chown and mknod capabilities. Add a log byte budget per node. Deny private ranges from build egress and treat host-network mode as host-administrator trust. Bound the rate and the size of what one worker writes to the primary's log, verify asset bytes against the recorded hash, and finalize terminating instances on a deadline.</p><p class="small">{ids("RR-01", "RR-02", "RR-04", "RR-19", "RR-22", "RR-30", "RR-33", "RR-36")} · owners: runtime, network, log storage, cluster protocol</p></div><div><span class="phase">03 / IDENTITY LIFECYCLE AND EDGES</span><h3>Revocation, deadlines, re-authentication</h3><p>Reissue the primary leaf, introduce a serial denylist and short workload leaves, enforce WireGuard key uniqueness, put header and handshake deadlines on the listeners of the primary, cap concurrent password and root key hashing, act on passkey clone warnings, have the operator type the approval code of an agent session, require fresh authentication for passkey enrolment and root key rotation, end streams when their session ends, hide sibling sessions from agents, and add each new permission to stored wildcard rules when it is introduced.</p><p class="small">{ids("OD-09", "OD-10", "OD-12", "RR-07", "RR-08", "RR-09", "RR-10", "RR-21", "RR-24", "RR-32", "RR-35")} · owners: PKI, API, authentication</p></div></div><p class="dependency-note">The remaining items are bounded or hygiene work that can ride with the nearest owner: {ids("OD-02", "OD-06", "OD-11", "OD-13", "RR-06", "RR-12", "RR-14", "RR-18", "RR-25", "RR-26", "RR-37")}.</p>'''
assert sorted(ROADMAP_IDS) == sorted(f["id"] for f in FINDINGS), "the remediation section must name every open finding once"

EVIDENCE_LINKS = [
    ('findings_data.py', 'Finding data'), ('recheck_20261209.py', 'The re-check of 9 December as data'), ('reproduce.py', 'Reproduction script'), ('reproduction-results.txt', 'Reproduction results'),
    ('go-tests.txt', 'Go test results'), ('frontend-tests.txt', 'Frontend test results'),
    ('govulncheck-host-summary.json', 'Go/host scan summary'), ('govulncheck-linux-amd64-summary.json', 'Go/Linux amd64 scan summary'),
    ('govulncheck-linux-arm64-summary.json', 'Go/Linux arm64 scan summary'), ('pnpm-audit.json', 'Raw frontend audit'),
    ('govulncheck-host.json.gz', 'Raw Go/host scan (gzip)'), ('govulncheck-linux-amd64.json.gz', 'Raw Go/Linux amd64 scan (gzip)'),
    ('govulncheck-linux-arm64.json.gz', 'Raw Go/Linux arm64 scan (gzip)'), ('reproduce_rr38_fix.py', 'Check script for the fix of RR-38'), ('rr38-fix-checks.txt', 'Checks of the fix of RR-38'), ('findings.json', 'Findings as JSON'), ('manifest.json', 'Evidence manifest'),
]
for _name, _ in EVIDENCE_LINKS:
    assert _name in ("findings.json", "manifest.json") or (EVIDENCE / _name).exists(), _name
evidence_links = ''.join(f'<a href="2026-12-09-evidence/{name}">{label}</a>' for name, label in EVIDENCE_LINKS)

document = f'''<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="color-scheme" content="light"><meta name="referrer" content="no-referrer"><title>OpenDeploy — Security Re-review · {RECHECK_DATE}</title><style>{CSS}</style></head>
<body><a class="skip" href="#findings">Skip to findings</a><div class="topbar"><div class="shell"><div class="brand">OPENDEPLOY / SECURITY REVIEW</div><span>Re-review of the 11 September audit · re-checked {RECHECK_DATE} at {RELEASE}</span></div></div>
<header class="hero shell"><div class="eyebrow">Security re-review / {RECHECK_DATE}</div><h1>Two findings closed, one retired and seven narrowed. One got worse, a worker that can stop the primary, and was fixed the same day.</h1><p class="lede">Re-checked on {RECHECK_DATE} at {RELEASE} (commit {R7}), the current release. Seventeen releases and 52 commits separate it from {NOV29_TAG}, which the report of {NOV29_DATE} described. In that time the write path was replaced: every write of a user goes through one endpoint and one engine, with its rules stated as laws. The master password, the root session and the enrollment listener are gone, and containers have memory and CPU limits. All 41 findings open on 6 December were read again in that code, and the 17 closures recorded before were read again too. None regressed. Two findings closed: the installer takes no secret on its command line (RR-17), and a rotation no longer rewrites deployments the caller may not update (RR-15). One was retired because the upgrade step it describes left the code (RR-40). Container limits shipped in v0.0.647, which narrows RR-01 from High to Medium: memory and CPU limits apply where a deployment states them, and no workload has a pids limit. RR-08 and RR-29 narrowed from Medium to Low, and four others narrowed at their rating. One finding is worse. Since v0.0.639 a storage error stops the primary's process by design, and a worker can state a chunk record that causes one. The stop was reproduced, and RR-38 was re-rated from Medium to High. It was fixed the same day and released in {Z7}: a chunk record is checked against value laws of the data model before the write, and a request lists at most 10,000 chunks. Neither stop reproduces at that release, and RR-38 is back at Medium for what is left, the total a node may list. {RELEASE} still has the stop. The changes of rating are the reviewer's and the owner has not confirmed them. This is a re-check of the existing findings and not an audit of the features added since {NOV29_TAG}.</p><div class="meta"><span>Re-checked {RECHECK_DATE} · Australia/Sydney</span><span>Commit <code>{R12}</code> ({RELEASE})</span><span>Previous report {NOV29_DATE} at <code>{NOV29[:12]}</code> ({NOV29_TAG})</span><span>First review 13 September at <code>{COMMIT[:12]}</code></span><span>RR-38 narrowed in <code>{Z7}</code></span><span>Methodology version 3</span><span>Source review, five executed reproductions, dependency scans</span></div><div class="scorecard">{stats}<div class="stat-note"><strong>{total} open findings</strong>{by_origin['audit']} carried from the 11 September audit, {by_origin['review']} from the 12 September assessment, {by_origin['new']} from the 13 September re-review, {by_origin['recheck']} raised on 22 November, {by_origin['nov29']} raised on 29 November. None is new: this re-check looked for no new findings. Every item was read again at commit {R7}; anything closed or retired has moved to the closed table. RR-38 describes {Z7}, which narrowed it after the re-check.</div></div></header>
<nav class="nav" aria-label="Report sections"><div class="shell"><a href="#assessment">Assessment</a><a href="#closed">Closed</a><a href="#findings">Open findings</a><a href="#remediation">Remediation</a><a href="#dependencies">Dependencies</a><a href="#coverage">Validation</a><button id="print" type="button">Print / save PDF</button></div></nav>
<main class="shell"><section id="assessment"><div class="intro-grid"><div class="callout"><strong>The engine moved every check, and no closure was lost on the way.</strong><p>Between {NOV29_TAG} and {RELEASE} the checks of a write moved out of the handlers into one engine. Most findings therefore name code that no longer exists, and each was traced to where its rule lives now. The move closed several small leaks at once: a refused write is answered with the identity of a law and a path, and the text that named deployments, policies and spaces goes to the primary's log alone. Adding a reference to a secret, a plain value or an asset needs view on it. A request with the root key is authored as the root key entity, and a delegated request states its agent session on every write.</p><p>One decision of the same work has a cost. Since v0.0.639 any error of the store stops the process, so that the tables and the log cannot part. A value that the engine accepts and the store refuses is therefore a stop of the primary, and a worker can state such a value in a chunk record (RR-38). Workloads on the nodes keep running while the primary is down; deploys, the Web UI and certificate renewals do not. The path below is present in {RELEASE} and closed in {Z7}, which checks a record before the write.</p><div class="flow" aria-label="Observed path"><span>Root on one worker</span><b aria-hidden="true">→</b><span>A record the store refuses</span><b aria-hidden="true">→</b><span>The primary stops, again on each retry</span></div><p class="small">In {RELEASE}. Closed in {Z7}.</p></div><div class="scope"><p><strong>Scope.</strong> Every finding open on 6 December and every closure recorded before it, read again against the Go backend, the frontend, the API contract and the installer at {RELEASE} ({R12}). The code added since {NOV29_TAG} was read where a finding or a closure led into it, and not otherwise. Service accounts and the sessions of an instance, node profiles with their SSH keys and sudo rules, the root key routes, user invites, approval and recovery, the GPU path of container resources, the replicator of the block backup and the State page were not audited as features. They need a review of their own.</p><p><strong>Method.</strong> Six source reads, one per area and one for the closures, each against the committed code of {RELEASE}. Every change of status was then checked a second time in the code. Five bounded reproductions were executed; the other tests of earlier dates are written against internals the engine replaced and no longer compile. The full backend and frontend test suites; govulncheck for host, Linux/amd64 and Linux/arm64; pnpm audit; the toolchain of the published {RELEASE} binary. Linux mounts, escapes, kernel behaviour and load were not executed, and the VM harness was not run.</p><p><strong>Tree.</strong> The tests and scans ran in a separate worktree at commit {T7}, which is {RELEASE} plus one commit that changes a document. That commit was local and is not in the repository: the release of {Z7} is one commit on {RELEASE} that holds it. The main checkout held uncommitted work on the node proxy and the API contract on that day; none of it is in the reviewed commit, and it touches no line a finding cites. {Z7} holds that work, the ending of an instance and the fix of RR-38, and of {Z7} this report read the fix alone.</p></div></div>
<div class="callout" style="margin-top:22px"><strong>Terms changed on {RECHECK_DATE}; no rating did because of them.</strong><p>This report uses the terms of methodology version 3 in <code>docs/engineering/security-severity.md</code>. A space separates the teams and the environments of one organisation. The boundary between two spaces is called <em>cross-space</em>, and the people on its other side are <em>another team</em>. What earlier reports called a co-tenant is <em>the other deployments on the node</em>. The word <em>tenant</em> is kept for an organisation with a cluster of its own in the managed service. That service is not built, and no finding in this report is about its boundary. A cluster shared with parties outside the organisation is not a supported use of spaces. The reports of 13 September and 29 November keep the words they were written with.</p></div>
<p class="small" style="margin-top:22px">Critical = plausible host/control-plane compromise from lesser deployment authority. High = major confidentiality, integrity or shared-service impact under stated prerequisites. Medium = bounded, conditional or availability/hardening exposure. Low = hygiene or defence in depth. No CVSS scores were assigned. Ratings follow <code>docs/engineering/security-severity.md</code>: methodology version 1 for the entries up to 29 November, version 2 from 1 December, and version 3 for {RECHECK_DATE}, which changes the terms and no rule of the rating.</p>
<h3 style="margin-top:26px">Status history</h3><div class="table-wrap"><table><thead><tr><th>Date</th><th>Commit</th><th>Open</th><th>What changed</th></tr></thead><tbody>
<tr><td>13 September 2026</td><td><code>{C7}</code></td><td>34</td><td>Re-review of the 11 September audit: 8 closed, 1 accepted by design, 7 new.</td></tr>
<tr><td>16 September 2026</td><td><code>{S7}</code> (v0.0.609)</td><td>33</td><td>OD-07 closed by node eviction. No other code path touched.</td></tr>
<tr><td>22 November 2026</td><td><code>{P7}</code> (v0.0.617 + branch)</td><td>43</td><td>RR-13 closed; OD-12 narrowed from Medium to Low with its duplicate-row half closed; 31 others unchanged in substance; RR-27 to RR-37 added.</td></tr>
<tr><td>23 November 2026</td><td><code>{F7}</code></td><td>42</td><td>RR-27 closed by gating link issuance on access management. RR-28 fixed in source. RR-05 narrowed from High to Medium. Released as v0.0.619 the next day.</td></tr>
<tr><td>{NOV29_DATE}</td><td><code>{N7}</code> ({NOV29_TAG})</td><td>44</td><td>Every open finding re-verified in a new dated report. RR-28 closed. RR-16 re-rated from Low to High. RR-11 narrowed and kept at High. RR-21 widened by two new permissions. RR-38 to RR-40 added.</td></tr>
<tr><td>{NOV29_DATE}, later</td><td><code>{X7}</code> ({FIX2_TAG})</td><td>43</td><td>RR-16 closed: the volume, asset and Nix store roots are 0700, and a volume's owner is taken from the container's resolved spec.</td></tr>
<tr><td>1 December 2026</td><td><code>{Y7}</code> ({FIX3_TAG})</td><td>42</td><td>RR-11 closed, by a fix and under methodology version 2: the certificate of a hostname is an internal secret that no deployment binds, and the default of a policy is not rated.</td></tr>
<tr><td>6 December 2026</td><td><code>279a717</code> (v0.0.644)</td><td>41</td><td>RR-23 closed: node invites replace the enrollment listener. It was recorded against the local commit f404d9e, which was squashed into 279a717 and released as v0.0.644.</td></tr>
<tr><td>{RECHECK_DATE}</td><td><code>{R7}</code> ({RELEASE})</td><td>{total}</td><td>Every open finding and every closure read again in a new dated report. RR-15 and RR-17 closed. RR-40 retired, not fixed. RR-01 narrowed from High to Medium by the container limits of v0.0.647. RR-08 and RR-29 narrowed from Medium to Low. OD-10, RR-14, RR-18 and RR-34 narrowed at their rating. RR-38 re-rated from Medium to High after its stop of the primary was reproduced. OD-09, RR-21 and RR-35 are wider. The other 27 are open with the same substance, most of them in code that moved, and their text is corrected. No finding was added. Terms follow methodology version 3.</td></tr>
<tr><td>{RECHECK_DATE}, later</td><td><code>{Z7}</code></td><td>{total}</td><td>RR-38 narrowed by a fix, released that day, and back at Medium. The size, the row count and the deployment id of a chunk are value laws that the listing checks before the write, a request lists at most 10,000 chunks, and the status sum cannot overflow. The two reproductions of the morning no longer reproduce. The total a node may list is still unbounded, so the finding stays open.</td></tr>
</tbody></table></div>
<p class="small">The earlier reports are kept beside this one as they stood: <a href="{PREVIOUS_REPORT}">{PREVIOUS_REPORT}</a>, which describes {NOV29_TAG} with the fixes up to 7 December, and <a href="{EARLIER_REPORT}">{EARLIER_REPORT}</a>.</p>
<h2 style="margin-top:30px">Open finding index</h2><div class="table-wrap"><table><thead><tr><th>ID</th><th>Severity</th><th>Finding</th><th>Origin</th><th>Evidence level</th></tr></thead><tbody>{index_rows}</tbody></table></div></section>
<section id="closed"><div class="eyebrow">Closed or retired since 11 September</div><h2>What the intervening commits fixed.</h2><p class="small">{e(DEC9_CLOSED_SUMMARY)} Fixed code does not retire credentials or state exposed before the fix. The first three rows are of {RECHECK_DATE} and link to commit {R12} ({RELEASE}): two are closed on a fix, and RR-40 is retired without one. The row of RR-23 links to {RELEASE} as well, because the commit it was recorded against was squashed before its release. Every other row links to the commit it was recorded against and ends with what the read of {RECHECK_DATE} found.</p><div class="table-wrap"><table><thead><tr><th>ID</th><th>Finding</th><th>Was</th><th>How it closed</th><th>Evidence</th></tr></thead><tbody>{closed_rows}</tbody></table></div>
<h2 style="margin-top:30px">Accepted by design</h2><p class="small">Behaviour that is present but recorded as documented authority in <code>docs/engineering/auth.md</code> under <em>Accepted positions</em>. Per <code>security-severity.md</code> such items are Informational; a future review that disagrees should argue against the position rather than reopen the finding. The behaviour was read again on {RECHECK_DATE} and not executed; the evidence links point at commit {R12}.</p><div class="table-wrap"><table><thead><tr><th>ID</th><th>Finding</th><th>Was</th><th>Position</th><th>Why it is accepted</th><th>Evidence</th></tr></thead><tbody>{accepted_rows}</tbody></table></div></section>
<section id="findings"><div class="eyebrow">Evidence-led review</div><h2>Open findings</h2><p class="small">Source links and embedded excerpts point to commit {R12} ({RELEASE}). Each finding carries its dated notes, newest first: what was found on {RECHECK_DATE}, and below it the notes of earlier dates as they were written, which name functions and routes that have since moved. The body text was rewritten where a statement no longer held. Reproduced behaviour is distinguished from a full exploit, and most findings were read and not executed. One finding differs: RR-38 was narrowed by a fix after the re-check, and its text, links and excerpts describe {Z7}.</p><div class="filters"><label>Search findings<br><input id="search" type="search" placeholder="Search a component, risk or finding ID…"></label><label>Severity<br><select id="severity"><option value="">All severities</option><option value="critical">Critical</option><option value="high">High</option><option value="medium">Medium</option><option value="low">Low</option></select></label><span id="result-count" role="status" aria-live="polite">{total} of {total} findings</span></div>{''.join(cards)}<p id="empty" class="no-results" hidden>No findings match these filters.</p></section>
<section id="remediation"><div class="eyebrow">Recommended order</div><h2>Roll out the fix of RR-38, then the boundary between spaces, then the workload.</h2>{roadmap}</section>
<section id="dependencies" class="dependencies"><div class="eyebrow">Dependency triage</div><h2>No Go advisory in {RELEASE}; the frontend build tree is unchanged.</h2><p><strong>Go, at commit {T7}.</strong> govulncheck v1.8.0, the version the release workflow pins, was built with Go 1.27.4 and run against the vulnerability database last modified on 4 December 2026. It reports <strong>no advisory at symbol or module level</strong> for the host, Linux/amd64 and Linux/arm64 targets. The module list lost Litestream and what it brought with it, and gained the container device interface modules for GPUs; no version was lowered. The published {RELEASE} linux/amd64 binary matches the checksum published with it (<code>{RELEASE_BINARY_SHA256[:16]}…</code>), was built from commit {R12} with no local change, and reports <code>go1.27.4</code> with <code>golang.org/x/net v0.63.0</code>, <code>containerd/v2 v2.3.7</code> and <code>klauspost/compress v1.20.2</code>. The release workflow still asks <code>setup-go</code> for the latest 1.27 patch and runs the scan for the target architecture before the build.</p><p class="dependency-note">Runtime inventory: {RELEASE} bundles <strong>containerd 2.3.7</strong> and <strong>runc 1.5.3</strong>, pinned with checksums in <code>backend/lib/runtimebin</code> and reconciled at every agent start, as on 29 November. Whether newer patches of Go, containerd or runc exist upstream was not checked on {RECHECK_DATE}.</p>
<details open><summary>Frontend advisory inventory — {npm_total} alerts <span>{npm_counts.get('high',0)} high · {npm_counts.get('moderate',0)} moderate · {npm_counts.get('low',0)} low · build tree</span></summary><p class="dependency-note">Fourteen on 11 September, {npm_total} on 22 November, on 29 November and now; the lockfile has no commit since 13 August. Every path runs through vite, postcss, nanoid, source-map-js or yaml, reached via vite and the tailwind vite plugin. Nothing in the built bundle served to browsers is affected. <code>pnpm audit --prod</code> reports the same set because <code>@tailwindcss/vite</code> and <code>tailwindcss</code> sit in <code>dependencies</code> rather than <code>devDependencies</code>. Tracked as OD-13.</p><div class="table-wrap"><table><thead><tr><th>Package / installed</th><th>Advisory</th><th>Upstream severity</th><th>Reported patched range</th></tr></thead><tbody>{''.join(npm_rows)}</tbody></table></div></details></section>
<section id="coverage"><div class="eyebrow">Scope and verification</div><h2>What was read, what was run, and what still needs a Linux host.</h2><h3>Reproductions executed against {RELEASE}</h3><p class="small">Three tests of earlier dates still compile and were run unchanged, and two were written on {RECHECK_DATE}. All five ran against commit {T7} and all five reproduce there. The two of RR-38 no longer reproduce at {Z7}; see the checks below. The other eleven tests in the table of 29 November were not run: they call internals the engine replaced. Among them are the six closure checks, so every closure in this report rests on a read of the code and on the repository's own tests, which pass.</p><div class="table-wrap"><table><thead><tr><th>Test</th><th>Behaviour</th><th>Result</th></tr></thead><tbody>{''.join(repro_rows)}</tbody></table></div><div class="checks" style="margin-top:22px"><div><h3>Checks completed</h3><ul><li><strong>All {go_passed} backend packages with tests passed</strong> with <code>go test -count=1 ./...</code> at {T7} with Go 1.27.4; {go_untested} have no tests. The intermittent failure of 29 November did not occur.</li><li><strong>{fe_passed} frontend tests passed</strong>, {fe_failed} failures and {fe_skipped} skips.</li><li><strong>govulncheck</strong> host, Linux/amd64 and Linux/arm64 scans found nothing.</li><li><strong>pnpm audit</strong> full and production scans completed; inventory preserved.</li><li><strong>Release binary</strong>: the {RELEASE} linux/amd64 asset was downloaded, compared with the published checksum, and its commit, toolchain and module versions read with <code>go version -m</code>.</li><li><strong>Earlier closures</strong>: all 17 were read at {RELEASE}, with the result at the end of each row of the closed table.</li><li><strong>Fix of RR-38 at {Z7}</strong>: at the tree of the release, the two reproductions of the morning were run unchanged and neither reaches the stop of the process, the four tests the fix added pass, and a check of what is left shows 30,000 records listed by one node over three requests (<code>rr38-fix-checks.txt</code>). The packages the fix touches pass at the commit (<code>apigen</code>, <code>domain/chunks</code>, <code>primarydb</code>, <code>clusterhandler</code>, <code>chunkarchive</code>). The whole backend suite and the frontend suite pass in the main checkout with the fix, which also held uncommitted work of other sessions.</li><li><strong>Source ranges</strong>: every range an open finding cites was resolved at commit {R7}. The two findings that keep their ranges of 29 November cite files with no change between the two commits, which the build of this page checks.</li></ul><p class="small">Reproductions use synthetic values, temporary databases and directories, and loopback HTTP. Nothing started a workload, mounted a host path or contacted a production system. The two tests of RR-38 replace the engine's stop of the process with a hook that records the call, as the repository's own tests do.</p></div><div><h3>Controls confirmed in the paths that were read</h3><ul><li>A refused write is answered with the identity of a law and a path. The text of a refusal is written to the primary's log and not sent.</li><li>A deployment write needs view on each secret, plain value and asset it adds a reference to, and a value in space 0 is out of reach of a deployment.</li><li>The host permissions (<code>use_host_mounts</code>, <code>use_host_network</code>, <code>use_privileged_ports</code>) are checked on the saved and the proposed spec on create, on every update and on a space move, and no agent session holds them.</li><li>A rotation of a secret is one write in which the caller states each deployment update, and each update passes the authorization of a deployment write.</li><li>A machine that asks to join needs the token of a node invite, a second request of one identifier is refused without a write, and an evicted node is refused on every cluster route, the chunk routes included.</li><li>User invites and recovery links are made by a cluster admin in a human session alone, and a user made or recovered by one is locked until a cluster admin approves it.</li><li>An id is never reused, also after a rebuild from the log, and a space cannot be deleted while an entity refers to it.</li><li>A restore builds every table from the log and reads the root key from a prompt or a file; no secret is a command-line argument.</li><li>A build runs in a container with the default seccomp profile, limits and an explicit environment, and no output of a flake is executed on the host.</li></ul></div></div>
<div class="checks" style="margin-top:22px"><div><h3>Limits and follow-up work</h3><ul><li>This is a re-check of what was already recorded. The features added since {NOV29_TAG} were not audited: service accounts and the sessions of an instance, node profiles with SSH keys and sudo rules, the root key routes, user invites, approval and recovery, node software, the GPU path, the block backup's replicator and the State page. A node profile gives accounts and sudo on a node, and a session of an instance is a new holder of a credential; both deserve a first review.</li><li>Five behaviours were executed. Every other open finding, every narrowing and both closures of {RECHECK_DATE} were read in the code. RR-15 closed on a read: no test asserts that the secret value group refuses a deployment update in a space the caller cannot write. RR-29 and RR-34 were narrowed on a read, and their new forms were not executed.</li><li>The tests ran on macOS. Mount confinement, nftables behaviour, WireGuard peer collapse, cgroup limits, container escapes and anything needing root on Linux were read, not executed. That covers the live form of RR-39, whose rating stays provisional, and what is left of RR-01: no pids limit was observed on a running container. The VM harness was not run.</li><li>The stop of the primary under RR-38 was shown at the hook the engine calls. The process was not run to its exit through the cluster listener, and the restart behaviour of the unit was not observed. The fix was checked the same way, in unit tests: no node was run against a primary with the fix, and the VM harness was not run on it. The laws of the fix are also stated in the data model, in files that are part of an uncommitted reorganisation of that directory and are not in the commit.</li><li>No production host, traffic or database was inspected. Three findings depend on what a live cluster holds: custom rules or grants with an excluding selector (RR-21), the age of the primary's cluster leaf (RR-09), and, for the retired RR-40, nodes that had a narrowed space list before v0.0.625.</li><li>The candidates and the observations below finding level of 29 November and 6 December were not read again and are not repeated here; they are in <a href="{PREVIOUS_REPORT}">the report of 29 November</a>. Several name things that no longer exist (the master password, the sign-in token in a URL path, the invite with no limit, which v0.0.645 bounds at 1 to 1,000 uses).</li><li>Observations from this re-check, below finding level:<ul><li>A request to join by a node invite has no expiry, so a holder of an open invite can leave waiting nodes up to the limit of the invite until a user rejects them. Inferred from a search, not proven.</li><li>The Nix store root of a node is not among the protected host paths, so a holder of <code>use_host_mounts</code> can mount it. Recorded in the note of OD-02.</li><li>Whether the references that block the delete of a space cover service accounts and node profiles was not checked (RR-13, closed).</li><li>The build egress rules were not read as rendered nftables; what a build reaches is RR-22.</li></ul></li><li>Documents found out of date while reading, none of them a finding: AP-1 in <code>auth.md</code> says a deployment write checks no secret grant and names a route that no longer exists; and the back-up and restore guide in <code>user-docs</code> still shows the <code>--restore-s3-*</code> flags and a root key on the command line, which the installer has not accepted since v0.0.643.</li></ul></div><div><h3>How to read the identifiers</h3><p>OD-nn keep the 11 September audit's numbers so the reports can be read side by side; where a finding's rating changed, its previous severity is shown in the finding header. RR-01 to RR-19 were raised in the 12 September assessment, RR-20 to RR-26 during the 13 September re-review, RR-27 to RR-37 on 22 November, and RR-38 to RR-40 on 29 November.</p><p class="small">Severity changes on {RECHECK_DATE}, all the reviewer's and none confirmed by the owner. RR-01 from High to Medium: the control the finding asked for exists since v0.0.647 and what is left is its default and the pids limit; the methodology says a default of an administrator's policy is not rated, and this default is a property of a deployment and not of a policy, so the remainder is rated on its own as an availability exposure of one node. RR-08 from Medium to Low: the half without authentication is fixed. RR-29 from Medium to Low, provisionally: what breaks is one route for one deployment. RR-38 from Medium to High, because the stop of the primary was reproduced, and back to Medium the same day after the fix in {Z7}, because it no longer reproduces. The report of 29 November left a question for the owner, whether RR-29, RR-30 and RR-38, which all start from a compromised worker and disrupt the primary, should be High under the matrix. The re-check rated a reproduced, repeatable stop High. RR-30 and what is left of RR-38 need a full disk to stop the primary and stay at Medium, and the question stays open for them.</p><p class="small">Earlier changes: RR-04 narrowed once host networking was gated, RR-10 and RR-11 were raised on closer reading, OD-02 and OD-12 narrowed when their main defect closed, RR-05 narrowed from High to Medium on 23 November, RR-27 was rated High and closed the day after it was raised, RR-16 was re-rated from Low to High and fixed on 29 November, and RR-11 closed on 1 December.</p></div></div>
<h3 style="margin-top:28px">Reproduction and evidence</h3><p>Rerun the bounded checks from the repository root; a PASS means the behaviour is still present:</p><pre><code>python3 docs/security-reviews/2026-12-09-evidence/reproduce.py</code></pre><p class="small">The script injects its tests with <code>-overlay</code> and leaves application source unchanged; it reads the older tests from <code>2026-09-11-evidence/</code> and <code>2026-11-29-evidence/</code>, which must stay in place. It tests the tree it sits in, or the one named with <code>--tree</code>; run it on a checkout of {RELEASE} to repeat these results. Rebuild this page with <code>python3 docs/security-reviews/2026-12-09-evidence/build_report.py</code>. Every evidence file was generated on {RECHECK_DATE} against commit {T7}, except <code>rr38-fix-checks.txt</code>, which <code>reproduce_rr38_fix.py</code> wrote the same day at the tree of {Z7}. The evidence of earlier dates is in the directories of those dates.</p><div class="evidence-links">{evidence_links}</div></section>
</main><footer class="shell">Prepared by Claude Code from the local OpenDeploy repository. Re-checked {RECHECK_DATE} at {RELEASE}, commit {R12}; first reviewed 13 September 2026. Open findings describe that commit and stated assumptions. This is a re-check of recorded findings and not an audit of the features added since {NOV29_TAG}. RR-38 was narrowed after the re-check by {Z7}, which also holds work this re-check did not read. The changes of rating of {RECHECK_DATE} are the reviewer's and await the owner. This HTML uses no external scripts, fonts or analytics.</footer><script>{JS}</script></body></html>'''

OUT.write_text(document)
(EVIDENCE / "findings.json").write_text(json.dumps({"commit": RECHECK, "release": RELEASE, "date": UPDATED_ISO, "tested_commit": TESTED, "methodology_version": 3, "previous_report": PREVIOUS_REPORT, "previous_report_commit": NOV29, "first_review_commit": COMMIT, "baseline": BASELINE, "closed_on_this_date": ["RR-15", "RR-17"], "retired_on_this_date": ["RR-40"], "narrowed_after": {"RR-38": FIX5_TAG}, "findings": FINDINGS, "closed": CLOSED, "accepted": ACCEPTED}, indent=2) + "\n")
print(f"Wrote {OUT} ({len(document.encode()):,} bytes)")
