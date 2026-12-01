#!/usr/bin/env python3
"""Build the security re-review HTML of 29 November 2026 from finding data and source excerpts.

This report continues 2026-09-13-opendeploy-security-re-review.html, which was
first built on 13 September against 2ea3af1 and updated on 16 September,
22 November (ef1f3508) and 23 November (73f163c). That page is kept as it
stood. Here every open finding was read again at v0.0.633 (5738fcdc), and
excerpts of open findings are read from that commit. Closed and accepted rows
link to the commit they were recorded against.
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
UPDATED_ISO = "2026-12-01"
PREVIOUS_REPORT = "2026-09-13-opendeploy-security-re-review.html"
REPO = "https://github.com/jptrs93/opsagent/blob/"
OUT = EVIDENCE.parent / "2026-11-29-opendeploy-security-re-review.html"
e = html.escape

from findings_data import (  # noqa: E402
    FINDINGS, CLOSED, ACCEPTED, RECHECK_COMMIT as RECHECK, RECHECK_TAG as RELEASE, RECHECK_DATE,
    PREVIOUS_RECHECK_COMMIT as PREVIOUS, FIX_COMMIT, CLOSED_IDS, FIX2_COMMIT, FIX2_TAG, FIX2_DATE, FIX3_DATE,
)

SEVERITY_ORDER = {"Critical": 0, "High": 1, "Medium": 2, "Low": 3}
ORIGIN_LABEL = {
    "audit": "11 Sep audit",
    "review": "12 Sep assessment",
    "new": "13 Sep re-review",
    "recheck": "Raised 22 Nov",
    "nov29": "New on 29 Nov",
}
NOTE_LABEL = {"23 November 2026": "Update", FIX2_DATE: "Update", FIX3_DATE: "Update"}


def source_link(path, line, commit=None):
    base = REPO + (commit or RECHECK) + "/"
    return f'<a href="{e(base+path)}#L{line}" target="_blank" rel="noopener noreferrer">{e(path)}:{line}</a>'


def excerpt(path, first, last):
    lines = subprocess.check_output(["git", "show", f"{RECHECK}:{path}"], cwd=ROOT, text=True).splitlines()
    assert first <= last <= len(lines), (path, first, last, len(lines))
    code = "\n".join(f"{i:4}  {lines[i-1]}" for i in range(first, last + 1))
    return f'<div class="excerpt">{source_link(path, first)}<pre><code>{e(code)}</code></pre></div>'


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
    <details><summary>Source evidence <span>{e(f['cwe'])}</span></summary>{''.join(excerpt(*s) for s in f['sources'])}</details>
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
    f'<tr><td>{e(a["id"])}</td><td>{e(a["title"])}</td><td>{badge(a["prior"])}</td><td><code>{e(a["position"])}</code></td><td>{e(a["why"])}</td><td>{" ".join(source_link(p, l, COMMIT) for p, l in a["sources"])}</td></tr>'
    for a in ACCEPTED
)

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
go_failed_pkgs = re.findall(r"^FAIL\t(\S+)", go_tests, re.M)
go_failed_tests = re.findall(r"^--- FAIL: (\S+)", go_tests, re.M)
go_untested = len(re.findall(r"\[no test files\]", go_tests))
assert go_failed_pkgs == ["github.com/jptrs93/opsagent/backend/app/primary/webuihandler"] and go_failed_tests == ["TestNodeMetricsQueryRollsUpThisNode"], "the test run changed; rewrite the sentence about it"
fe_passed = int(re.search(r"^ℹ pass (\d+)", fe_tests, re.M).group(1))
fe_failed = int(re.search(r"^ℹ fail (\d+)", fe_tests, re.M).group(1))
fe_skipped = int(re.search(r"^ℹ skipped (\d+)", fe_tests, re.M).group(1))
REPRO = [
    ("TestAuditRegistryRealmCallsLoopback", "open", "OD-11 registry realm reaches loopback (11 September test, unchanged)"),
    ("TestAuditRegistryPaginationForwardsBearerToAnotherOrigin", "open", "OD-11 bearer forwarded to another origin (11 September test, unchanged)"),
    ("TestRecheckMountParentRejectedSymlinkAccepted", "open", "OD-02 residual: protected roots and their parents are rejected, a symlink into one passes the lexical validator"),
    ("TestRecheckEpochStatusClockBreaksTheOpeningSnapshot", "open", "RR-29 one epoch-clock status report makes the admin's opening snapshot fail to encode"),
    ("TestRecheckChunkSyncIsUnboundedAndAnOversizedRecordBreaksArchiveStatus", "open", "RR-38 one listing of 20,000 chunk records from one node is one commit; two records with a size of 2^63-1 make the archive status fail (written 29 November)"),
    ("TestRecheckReadinessResumeChmodFollowsASwappedSymlink", "open", "RR-39 a symlink renamed over the readiness socket during a resume makes the chmod land on a file outside the run directory; function level, no container (written 29 November)"),
    ("TestRecheckAgentCanBindDeniedSecret", "accepted", "OD-05 an agent denied reveal binds the secret into a workload it controls. Accepted by design, see AP-1"),
    ("TestRecheckUserUpdateMintsSignInLinkForAnAdmin", "fixed", "RR-27 reproduction of 22 November, kept unchanged: a user holding only user:update issues and redeems a sign-in link for a cluster admin. It passed at ef1f350 and has failed since the fix"),
    ("TestRecheckSignInLinkRefusedWithoutAccessCreate", "holds", "RR-27 a user holding every verb on the user type and no access management is refused a link for a cluster admin; an admin can still issue one that redeems"),
    ("TestRecheckPortForwardClaimsRejectedAtWriteTime", "holds", "RR-05 (part) a second forward on a taken TCP or UDP port and a forward on the WireGuard port are rejected at write time; a space admin is denied a forward on port 22"),
    ("TestRecheckPasskeySaveReplacesByCredentialID", "holds", "OD-12 (part) saving one credential twice leaves one row with the latest counter"),
    ("TestRecheckSpaceIDNotReusedAndDeleteRefusedWhileReferenced", "holds", "RR-13 a deleted space's id is not reissued; a space holding a secret or named by a grant cannot be deleted"),
    ("TestRecheckSpaceAdminHostMountDenied", "holds", "OD-02 (part) space_admin is denied a custom host mount even for an unprotected path"),
    ("TestRecheckOtherSpaceCertificateNameRejectedAtCreate", "holds", "OD-04 another space's .internal name is rejected at create"),
]
VERDICT = {
    "open": ("Still reproduces", "open", "No longer reproduces", "fixed"),
    "fixed": ("Still reproduces", "open", "No longer reproduces", "fixed"),
    "accepted": ("Reproduces; accepted", "open", "No longer reproduces", "fixed"),
    "holds": ("Still closed", "fixed", "Regressed", "open"),
}
repro_rows = []
for name, kind, meaning in REPRO:
    assert name in repro, f"{name} missing from reproduction-results.txt"
    passed = f"--- PASS: {name}" in repro
    assert passed or f"--- FAIL: {name}" in repro, f"{name} neither passed nor failed"
    yes, yes_cls, no, no_cls = VERDICT[kind]
    verdict, cls = (yes, yes_cls) if passed else (no, no_cls)
    repro_rows.append(f'<tr><td><code>{e(name)}</code></td><td>{e(meaning)}</td><td><span class="badge {cls}">{verdict}</span></td></tr>')
repro_open = sum(1 for n, k, _ in REPRO if k in ("open", "accepted") and f"--- PASS: {n}" in repro)
repro_closed = sum(1 for n, k, _ in REPRO if k == "holds" and f"--- PASS: {n}" in repro)
repro_gone = sum(1 for n, k, _ in REPRO if k == "fixed" and f"--- FAIL: {n}" in repro)
assert repro_open + repro_closed + repro_gone == len(REPRO), "a reproduction or closure check did not give the expected result"
assert len(re.findall(r"^--- (PASS|FAIL): Test", repro, re.M)) == len(REPRO), "the log holds a test the table does not list"

CSS = (EVIDENCE / "_style.css").read_text()
JS = (EVIDENCE / "_script.js").read_text()
R7, C7, S7, P7, F7, X7 = RECHECK[:7], COMMIT[:7], SEPT16[:7], PREVIOUS[:7], FIX_COMMIT[:7], FIX2_COMMIT[:7]
total = len(FINDINGS)

roadmap = f'''<div class="callout" style="margin-bottom:17px"><strong>Small fixes with the most effect</strong><p>Four items have a short fix and a clear test. Bind and set the mode of the readiness socket where the container cannot reach it. Bound a node's chunk listing in count, day range and size. Reject a status clock whose stored value is not positive. Verify the current password before the commit and put the route under the credential limiter.</p><p class="small">{ids("RR-39", "RR-38", "RR-29", "RR-31")} · owners: runtime, cluster protocol, authentication</p></div><div class="roadmap"><div><span class="phase">01 / BIND NAMES, KEYS AND SECRETS TO SPACES</span><h3>Leave no path around a policy</h3><p>Space domain policies are the mechanism for hostnames. The change of 1 December closes the second path to the key; release it. Have a policy write read the versions that instances still pin, so a policy that takes a hostname away leaves nothing behind. Reject DNS labels that another deployment of the space already resolves to. Require view on cross-deployment mount sources. Let an administrator reserve the host ports of services the platform does not know about. Scope rotation writes and refusal messages to what the caller can see, and check a reference's space before reading the value behind it.</p><p class="small">{ids("RR-11", "RR-03", "RR-05", "RR-15", "RR-20", "RR-34")} · owners: PKI, deployments, ingress plan, network</p></div><div><span class="phase">02 / BOUND THE WORKLOAD, THE BUILD AND THE WORKER</span><h3>Give workloads what builds already have</h3><p>Apply the default seccomp profile, drop CAP_NET_RAW and the setuid, chown and mknod capabilities (mknod first: it closes what the fix of RR-16 left), and give workloads a memory, CPU and pids budget with node defaults, a spec override and a bound on /dev/shm. Add a per-node log byte budget. Deny private ranges from build egress and treat host-network mode as host-administrator trust. Bound what one worker can write to the primary's log, verify asset bytes against the recorded hash, and finalize terminating instances on a deadline.</p><p class="small">{ids("RR-01", "RR-02", "RR-04", "RR-19", "RR-22", "RR-30", "RR-33", "RR-36")} · owners: runtime, network, log storage, cluster protocol</p></div><div><span class="phase">03 / IDENTITY LIFECYCLE AND EDGES</span><h3>Revocation, deadlines, re-authentication</h3><p>Reissue the primary leaf, introduce a serial denylist and short workload leaves, enforce WireGuard key uniqueness, put header and handshake deadlines on the public listeners, cap concurrent password hashing, act on passkey clone warnings, verify the agent approval code, require fresh authentication for enrolment and rotation, end streams when their session ends, hide sibling sessions from agents, and add each new permission to stored wildcard rules when it is introduced.</p><p class="small">{ids("OD-09", "OD-10", "OD-12", "RR-07", "RR-08", "RR-09", "RR-10", "RR-21", "RR-24", "RR-32", "RR-35")} · owners: PKI, API, authentication</p></div></div><p class="dependency-note">The remaining items are bounded or hygiene work that can ride with the nearest owner: {ids("OD-02", "OD-06", "OD-11", "OD-13", "RR-06", "RR-12", "RR-14", "RR-17", "RR-18", "RR-23", "RR-25", "RR-26", "RR-37", "RR-40")}.</p>'''
assert sorted(ROADMAP_IDS) == sorted(f["id"] for f in FINDINGS), "the remediation section must name every open finding once"

EVIDENCE_LINKS = [
    ('findings_data.py', 'Finding data'), ('reproduction-results.txt', 'Reproductions and closure checks'),
    ('go-tests.txt', 'Go test results'), ('frontend-tests.txt', 'Frontend test results'),
    ('govulncheck-host-summary.json', 'Go/host scan summary'), ('govulncheck-linux-amd64-summary.json', 'Go/Linux amd64 scan summary'),
    ('govulncheck-linux-arm64-summary.json', 'Go/Linux arm64 scan summary'), ('pnpm-audit.json', 'Raw frontend audit'),
    ('govulncheck-host.json.gz', 'Raw Go/host scan (gzip)'), ('govulncheck-linux-amd64.json.gz', 'Raw Go/Linux amd64 scan (gzip)'),
    ('govulncheck-linux-arm64.json.gz', 'Raw Go/Linux arm64 scan (gzip)'), ('rr16-closure-check.txt', 'RR-16 closure check at the fix'),
    ('rr16-vm-volume-checks.txt', 'RR-16 volume checks on the VM harness'), ('rr11-checks.txt', 'RR-11 checks on the working tree of 1 December'), ('manifest.json', 'Evidence manifest'),
]
evidence_links = ''.join(f'<a href="2026-11-29-evidence/{name}">{label}</a>' for name, label in EVIDENCE_LINKS)

document = f'''<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="color-scheme" content="light"><meta name="referrer" content="no-referrer"><title>OpenDeploy — Security Re-review · {RECHECK_DATE}</title><style>{CSS}</style></head>
<body><a class="skip" href="#findings">Skip to findings</a><div class="topbar"><div class="shell"><div class="brand">OPENDEPLOY / SECURITY REVIEW</div><span>Re-review of the 11 September audit · re-checked {RECHECK_DATE} at {RELEASE}</span></div></div>
<header class="hero shell"><div class="eyebrow">Security re-review / {RECHECK_DATE}</div><h1>Nothing regressed and two High findings closed. Hostnames and placement now follow policies an administrator writes.</h1><p class="lede">Re-checked on {RECHECK_DATE} at {RELEASE} (commit {R7}), the current release. Fifteen releases and 40 commits separate it from the re-check of 22 November: per-user passwords, the agent running as root, space domain policies, node access policies, node metrics, volume usage and the log and metrics archive. All 42 findings that were open on 23 November were read again in that code. One closed: the release is built with the fixed toolchain and modules, and the scan is clean (RR-28). The other 41 are still open and none regressed. The largest of them narrowed without closing: an administrator can now say which space may publish which hostname, and at {RELEASE} the certificate key had a second path the policies did not cover (RR-11). A change of 1 December in this tree, not released, closes that path, and the finding is rated Medium on what is left. One was re-rated from Low to High on a closer reading of unchanged code, and fixed the same day in {FIX2_TAG}: a workload could leave a setuid-root file in a volume directory that every local user could enter (RR-16). Three were added, all in code written since 22 November: a node's chunk listing is unbounded (RR-38), the agent changes a file mode through a path a container controls (RR-39), and an upgrade drops the per-node space lists (RR-40).</p><div class="meta"><span>Re-checked {RECHECK_DATE} · Australia/Sydney</span><span>Commit <code>{RECHECK[:12]}</code> ({RELEASE})</span><span>RR-16 fixed in <code>{FIX2_COMMIT[:12]}</code> ({FIX2_TAG})</span><span>Previous re-check 22 November at <code>{PREVIOUS[:12]}</code></span><span>First review 13 September at <code>{COMMIT[:12]}</code></span><span>Source review, executed reproductions, dependency scans</span></div><div class="scorecard">{stats}<div class="stat-note"><strong>{total} open findings</strong>{by_origin['audit']} carried from the 11 September audit, {by_origin['review']} from the 12 September assessment, {by_origin['new']} from the 13 September re-review, {by_origin['recheck']} raised on 22 November, {by_origin['nov29']} new on {RECHECK_DATE}. Every item was re-verified against commit {R7}; anything closed has moved to the closed table, including RR-16, fixed afterwards in {FIX2_TAG}. The rating of RR-11 is of the working tree of 1 December; in the current release it is High.</div></div></header>
<nav class="nav" aria-label="Report sections"><div class="shell"><a href="#assessment">Assessment</a><a href="#closed">Closed</a><a href="#findings">Open findings</a><a href="#remediation">Remediation</a><a href="#dependencies">Dependencies</a><a href="#coverage">Validation</a><button id="print" type="button">Print / save PDF</button></div></nav>
<main class="shell"><section id="assessment"><div class="intro-grid"><div class="callout"><strong>The controls now exist as policies an administrator writes.</strong><p>The September High items shared one shape: something a space-scoped operator can name, claim or bind is honoured cluster-wide without checking that the space owns it. Two releases since 22 November answer that shape with policy objects: space domain policies for ingress hostnames and node access policies for placement. Both are checked under the write lock on every write path that was reviewed, and both start with a built-in policy that allows everything, so an install that writes no policy behaves as it did. Since methodology version 2 of 1 December the starting value of a policy is a product decision and is not rated; a finding is what a policy does not cover. The port-forward fix of 23 November and the dependency fix are released. The new surface since then is the agent running as root and three node-side features that walk, remove and list tenant-controlled files with that authority; two of the three new findings and the re-rating come from there. The re-rated finding was fixed the same day.</p><div class="flow" aria-label="Observed escalation path"><span>Space-scoped write</span><b aria-hidden="true">→</b><span>Cluster-wide name, port or key</span><b aria-hidden="true">→</b><span>Another tenant's traffic or credentials</span></div></div><div class="scope"><p><strong>Scope.</strong> Every finding open on 23 November, re-verified against the Go backend, frontend, API contract and installer at {RELEASE} ({RECHECK[:12]}), plus a review of the code added since 22 November: space domain policies and the hostname collision change; node access policies; the chunk records and archive routes; node metrics and volume usage; the root agent, its unit, the installer and the upgrade path; the volume sweeper and the volume usage walk; every route added to the public API; and the new entity types in the browser event stream.</p><p><strong>Method.</strong> Four source reviews, one per area, each re-reading its findings and the code added since. Every change of status and every new finding was then read again in the code and, where a bounded test was possible, executed. The full backend and frontend test suites; govulncheck for host, Linux/amd64 and Linux/arm64; pnpm audit; the toolchain of the published {RELEASE} binary. Linux mounts, escapes, kernel behaviour and load were not executed, and the VM harness was not run.</p><p><strong>Tree.</strong> The re-check ran in a separate worktree at {RELEASE}. Two releases followed on the same day. v0.0.634 carries the node projection tree and a new write contract, and was not reviewed. {FIX2_TAG} carries the fix of RR-16; its diff was read, its tests were run, and the VM harness passed in full on it.</p></div></div>
<p class="small" style="margin-top:22px">Critical = plausible host/control-plane compromise from lesser deployment authority. High = major confidentiality, integrity or shared-service impact under stated prerequisites. Medium = bounded, conditional or availability/hardening exposure. Low = hygiene or defence in depth. No CVSS scores were assigned. Ratings follow <code>docs/engineering/security-severity.md</code>: methodology version 1 for the entries up to 29 November, version 2 for the entry of 1 December.</p>
<h3 style="margin-top:26px">Status history</h3><div class="table-wrap"><table><thead><tr><th>Date</th><th>Commit</th><th>Open</th><th>What changed</th></tr></thead><tbody>
<tr><td>13 September 2026</td><td><code>{C7}</code></td><td>34</td><td>Re-review of the 11 September audit: 8 closed, 1 accepted by design, 7 new.</td></tr>
<tr><td>16 September 2026</td><td><code>{S7}</code> (v0.0.609)</td><td>33</td><td>OD-07 closed by node eviction. No other code path touched.</td></tr>
<tr><td>22 November 2026</td><td><code>{P7}</code> (v0.0.617 + branch)</td><td>43</td><td>RR-13 closed; OD-12 narrowed from Medium to Low with its duplicate-row half closed; 31 others unchanged in substance; RR-27 to RR-37 added.</td></tr>
<tr><td>23 November 2026</td><td><code>{F7}</code></td><td>42</td><td>RR-27 closed by gating link issuance on access management. RR-28 fixed in source. RR-05 narrowed from High to Medium. Released as v0.0.619 the next day.</td></tr>
<tr><td>{RECHECK_DATE}</td><td><code>{R7}</code> ({RELEASE})</td><td>{total + 1}</td><td>Every open finding re-verified in a new dated report. RR-28 closed: both closure criteria are met in the release. RR-16 re-rated from Low to High, provisionally, on a closer reading of unchanged code. RR-11 narrowed and kept at High. RR-37 is now documented in the upgrade log and stays open. RR-21 widened by two new permissions. RR-38 to RR-40 added. 38 others unchanged in substance, with stale statements corrected.</td></tr>
<tr><td>{RECHECK_DATE}, later</td><td><code>{X7}</code> ({FIX2_TAG})</td><td>{total}</td><td>RR-16 closed: the volume, asset and Nix store roots are 0700, and a volume's owner is taken from the container's resolved spec. Checked on the VM harness. What it leaves is recorded under RR-02.</td></tr>
<tr><td>1 December 2026</td><td>working tree, not committed</td><td>{total}</td><td>RR-11 re-rated from High to Medium, provisionally, for two reasons. A change that is not committed and not released: the certificate of a hostname is an internal secret that no deployment binds, and a secret a user plants under the old name is not served. A revised methodology: version 2 of security-severity.md rates a policy on what it enforces and not on its default, and AP-3 in auth.md records that the space domain policies decide which space may publish a hostname. What is left is a policy write that reads current versions only. In v0.0.636 the bound secret is still open and the finding is High there. Two closure checks, one check of the control and two reproductions were run on the working tree.</td></tr>
</tbody></table></div>
<p class="small">The report of 13 September, as updated to 23 November, is kept beside this one: <a href="{PREVIOUS_REPORT}">{PREVIOUS_REPORT}</a>. It holds the dependency table of 22 November and the evidence of those dates.</p>
<h2 style="margin-top:30px">Open finding index</h2><div class="table-wrap"><table><thead><tr><th>ID</th><th>Severity</th><th>Finding</th><th>Origin</th><th>Evidence level</th></tr></thead><tbody>{index_rows}</tbody></table></div></section>
<section id="closed"><div class="eyebrow">Closed since 11 September</div><h2>What the intervening commits fixed.</h2><p class="small">Each closure was confirmed by reading the current code and, where a check exists, by running it. Fixed code does not retire credentials or state exposed before the fix. The first row was fixed on {RECHECK_DATE}, after the re-check, and links to commit {FIX2_COMMIT[:12]} ({FIX2_TAG}). The second closed in the re-check and links to commit {RECHECK[:12]}. The next two were fixed on 23 November and released in v0.0.619; they link to commit {F7}. The two after that closed between 16 September and 22 November and link to commit {PREVIOUS[:12]}; the rest link to the commit they were recorded against. On {RECHECK_DATE} the closure checks were rerun at {RELEASE} and all hold, and the files behind the other closures were compared with 22 November: the changes are additions for the new features, and builds still run in the locked-down container, the host verbs still gate create, update and space moves, enrollment identifiers are still bound to the CSR key, evicted nodes are still refused on every cluster route, including the three chunk routes, and another space's certificate name is still rejected.</p><div class="table-wrap"><table><thead><tr><th>ID</th><th>Finding</th><th>Was</th><th>How it closed</th><th>Evidence</th></tr></thead><tbody>{closed_rows}</tbody></table></div>
<h2 style="margin-top:30px">Accepted by design</h2><p class="small">Behaviour that is present and reproducible but recorded as documented authority in <code>docs/engineering/auth.md</code> under <em>Accepted positions</em>. Per <code>security-severity.md</code> such items are Informational; a future review that disagrees should argue against the position rather than reopen the finding. The behaviour was reproduced again on {RECHECK_DATE}; the evidence links point at commit {COMMIT[:12]}.</p><div class="table-wrap"><table><thead><tr><th>ID</th><th>Finding</th><th>Was</th><th>Position</th><th>Why it is accepted</th><th>Evidence</th></tr></thead><tbody>{accepted_rows}</tbody></table></div></section>
<section id="findings"><div class="eyebrow">Evidence-led review</div><h2>Open findings</h2><p class="small">Source links and embedded excerpts point to commit {RECHECK[:12]} ({RELEASE}), the release the re-check read; {FIX2_TAG} changed none of the cited lines except those of RR-16, which is closed. Each finding carries its dated notes, newest first: what was found on {RECHECK_DATE}, and below it the notes of 22 and 23 November as they were written. The body text was corrected where a statement no longer held. Reproduced behaviour is distinguished from a full exploit. One recommendation was applied afterwards: RR-16, in {FIX2_TAG}.</p><div class="filters"><label>Search findings<br><input id="search" type="search" placeholder="Search a component, risk or finding ID…"></label><label>Severity<br><select id="severity"><option value="">All severities</option><option value="critical">Critical</option><option value="high">High</option><option value="medium">Medium</option><option value="low">Low</option></select></label><span id="result-count" role="status" aria-live="polite">{total} of {total} findings</span></div>{''.join(cards)}<p id="empty" class="no-results" hidden>No findings match these filters.</p></section>
<section id="remediation"><div class="eyebrow">Recommended order</div><h2>Four small fixes, then the defaults of the tenant boundary, then the workload.</h2>{roadmap}</section>
<section id="dependencies" class="dependencies"><div class="eyebrow">Dependency triage</div><h2>No Go advisory in {RELEASE}; the frontend build tree is unchanged.</h2><p><strong>Go, at commit {R7}.</strong> govulncheck v1.8.0, the version the release workflow pins, was built with Go 1.27.4 and run against the vulnerability database last modified on 24 November 2026. It reports <strong>no advisory at symbol or module level</strong> for the host, Linux/amd64 and Linux/arm64 targets. On 22 November the same scan of v0.0.617 reported 22 advisories with symbol-level traces; that table is in the earlier report. The published {RELEASE} linux/amd64 binary matches the checksum published with it and reports <code>go1.27.4</code>, which is the current Go patch release, with <code>golang.org/x/net v0.63.0</code>, <code>containerd/v2 v2.3.7</code> and <code>klauspost/compress v1.20.2</code>. The release workflow asks <code>setup-go</code> for the latest 1.27 patch and runs the scan for the target architecture before the build; it stopped the v0.0.618 build on an OpenTelemetry advisory, so that release was never published. One note for whoever reruns this: govulncheck v1.10.0 fails to load packages with the Go 1.27.4 toolchain, so the pin on v1.8.0 matters.</p><p class="dependency-note">Runtime inventory: {RELEASE} bundles <strong>containerd 2.3.7</strong> and <strong>runc 1.5.3</strong>, pinned with checksums in <code>backend/lib/runtimebin</code> and reconciled at every agent start. Both are the newest patch of their release line on {RECHECK_DATE}. runc 1.6.0 was published on 27 November and containerd has a 2.4 line; neither was evaluated.</p>
<details open><summary>Frontend advisory inventory — {npm_total} alerts <span>{npm_counts.get('high',0)} high · {npm_counts.get('moderate',0)} moderate · {npm_counts.get('low',0)} low · build tree</span></summary><p class="dependency-note">Fourteen on 11 September, {npm_total} on 22 November and {npm_total} now; the lockfile has no commit since 22 November. Every path runs through vite, postcss, nanoid, source-map-js or yaml, reached via vite and the tailwind vite plugin. Nothing in the built bundle served to browsers is affected. <code>pnpm audit --prod</code> reports the same set because <code>@tailwindcss/vite</code> and <code>tailwindcss</code> sit in <code>dependencies</code> rather than <code>devDependencies</code>. Tracked as OD-13.</p><div class="table-wrap"><table><thead><tr><th>Package / installed</th><th>Advisory</th><th>Upstream severity</th><th>Reported patched range</th></tr></thead><tbody>{''.join(npm_rows)}</tbody></table></div></details></section>
<section id="coverage"><div class="eyebrow">Scope and verification</div><h2>What was rerun, and what still needs a Linux host.</h2><h3>Reproductions and closure checks executed against {RELEASE}</h3><p class="small">The tests of 11 September and of 22 and 23 November were imported from the earlier evidence directories and run unchanged; two reproductions were written on {RECHECK_DATE}. All ran against commit {R7}: {repro_open} behaviours reproduce, {repro_closed} closures hold, and the RR-27 reproduction of 22 November still fails, as it has since the fix.</p><div class="table-wrap"><table><thead><tr><th>Test</th><th>Behaviour</th><th>Result</th></tr></thead><tbody>{''.join(repro_rows)}</tbody></table></div><div class="checks" style="margin-top:22px"><div><h3>Checks completed</h3><ul><li><strong>{go_passed} backend packages passed and one failed</strong> with <code>go test -count=1 ./...</code> at {RELEASE} with Go 1.27.4; {go_untested} have no tests. The failure is <code>TestNodeMetricsQueryRollsUpThisNode</code> in <code>webuihandler</code>, a test added with node metrics in v0.0.627. It is intermittent: run alone eight times, it failed four. It concerns no finding and was not investigated.</li><li><strong>{fe_passed} frontend tests passed</strong> at {RELEASE}, {fe_failed} failures and {fe_skipped} skips.</li><li><strong>govulncheck</strong> host, Linux/amd64 and Linux/arm64 scans at {RELEASE} found nothing.</li><li><strong>pnpm audit</strong> full and production scans completed; inventory preserved.</li><li><strong>Release binary</strong>: the {RELEASE} linux/amd64 asset was downloaded, compared with the published checksum, and its embedded toolchain and module versions read with <code>go version -m</code>.</li><li><strong>Runtime releases</strong> for containerd and runc and the current Go patch release were checked against upstream on {RECHECK_DATE}.</li><li><strong>Earlier closures</strong>: the six closure checks were rerun and the files behind the others compared with 22 November.</li><li><strong>Fix of RR-16 at {FIX2_TAG}</strong>: the closure check passes (<code>TestRecheckDataRootsAreClosedToLocalUsers</code>), every backend package and frontend test passes on the fix, and the VM harness passed in full with its new volume checks on all three nodes.</li></ul><p class="small">Reproductions use synthetic values, temporary databases and directories, and loopback HTTP. Nothing started a workload, mounted a host path or contacted a production system.</p></div><div><h3>Controls verified in the reviewed paths</h3><ul><li>Every route added to the public API since 22 November checks access before it reads or returns data: the six policy write routes check their kind at the cluster level, with not-found before forbidden so that ids are not an oracle, and the archive status needs node view at the cluster level. Deployment metrics, volume usage and run reports need <code>view_logs</code> on the deployment's own space. Node host metrics follow node visibility instead; see the observations.</li><li>The event stream shows a space domain policy or a node access policy only to a viewer with view on it, builds the node access list per viewer from the nodes and spaces that viewer can see, and never sends chunk records: the snapshot skips them and the visibility rule defaults to no. Sealed secrets, password and token hashes, passkey material and the master hash are still stripped. No presigned URL, storage key or S3 setting reaches a browser.</li><li>The domain policy check runs under the write lock on create, on every update kind and on a space move, and a policy write that would leave a published hostname without permission is refused. Hostname patterns are canonicalised on both sides; a wildcard does not cover its own suffix or a name that merely ends with it.</li><li>The node placement check runs under the write lock on create and on a space move; a deployment cannot change node; a policy write that would strand a live deployment is refused; the built-in definitions cannot be edited.</li><li>The three chunk routes take the node from the client certificate and scope every read and write to it. A node cannot create, change or delete another node's records, or delete or re-point an archived one. Every part of a bucket key is a number the primary formats, so no node-supplied string reaches a key; the secret key stays on the primary, and a presigned upload is bound to the key, the size and the SHA-256.</li><li>The root agent has no sudoers drop-in, account or socket group on a fresh or converted node, and no control socket a local user can reach. The data directory is 0750, with the database, the machine key and the environment file at 0600. Host-side children take fixed arguments apart from the repository URL and ref (RR-12). The runtime binaries are checked against checksums pinned in the agent before install.</li><li>The volume sweeper derives its paths from numeric ids under a root-owned directory and removes trees without following symlinks; the decision to remove comes from the primary's list and the node's own instance table.</li><li>The frontend has no HTML sink: no <code>innerHTML</code>, <code>insertAdjacentHTML</code> or similar anywhere under <code>frontend/src</code>.</li></ul></div></div>
<div class="checks" style="margin-top:22px"><div><h3>Limits and follow-up work</h3><ul><li>The re-check's tests ran on macOS. Mount confinement, nftables behaviour, WireGuard peer collapse, container escapes and anything needing root on Linux were read, not executed. That covers the live form of RR-39, which is why its rating is provisional, and the setuid step of RR-16, which was never executed before the fix. The VM harness was run once, in full, on the fix of RR-16.</li><li>What the fix of RR-16 leaves, the device-node route through <code>/proc/&lt;pid&gt;/root</code> recorded under RR-02, was reasoned from the kernel's rules and not executed.</li><li>v0.0.634 was not reviewed. It rewrites every commit callback and replaces the primary to worker protocol with the node projection tree. Findings in the cluster protocol group (RR-07, RR-29, RR-30, RR-36, RR-38) describe v0.0.633 and should be read again against it; the reproductions were written against v0.0.633 and were not rerun on the later releases.</li><li>No production host, traffic or database was inspected. Three findings depend on what a live cluster holds: custom rules with an excluding selector (RR-21), the age of the primary's cluster leaf (RR-09), and nodes that had a narrowed space list before v0.0.625 (RR-40).</li><li>Candidates that were not confirmed and are not listed as findings:<ul><li>A deployment that stalls a rollover on purpose may keep publishing a hostname after a domain policy takes it away, because the policy write checks current versions only and the old instance keeps its pinned routes. Whether a failed prepare leaves the old instance serving indefinitely was not established.</li><li>The volume usage walk re-resolves paths as it goes, so a workload that swaps a directory for a symlink may make it count files outside the volume. The result is block and inode totals only.</li><li>The same walk reads each directory whole into the agent's memory and checks its deadline every 2048 entries, so one directory with tens of millions of entries may exhaust the agent. Not executed; the cost is on disk, so a workload memory limit would not bound it.</li><li>A tree deeper than the agent's file-descriptor limit may defeat volume removal for a deleted deployment.</li><li>Carried from 22 November: deployment update authorises the record it read before taking the write lock, so an update racing a space move could write back the old space.</li></ul></li><li>Observations below finding level, read from source and worth a decision:<ul><li>Node host metrics (CPU, memory, load, network counters, filesystem sizes with mount points) are served to any session that can see the node, which under the default policy is any session with a grant in any space. <code>api.md</code> states this; <code>view_logs</code> is not involved.</li><li>The archive status is checked once at the cluster level and returns every node's counts, so a rule that withholds one node does not withhold its row.</li><li>The metrics latest route merges what each node reports and trusts the deployment id a node writes, so a compromised node can plant samples and volume rows for a deployment it does not host. The caller still needs <code>view_logs</code> on that deployment.</li><li>A NaN or infinity from a worker makes the JSON form of the two latest routes fail. Browsers use the binary form and are unaffected.</li><li>Hostnames stored before 8 October keep the submitted form until the spec is saved again, and the policy match and the collision check compare the stored string exactly, so a deny on the canonical name would miss such a row. Whether any cluster holds one was not checked.</li><li>Two deployments that shared a hostname on one node at different listen addresses before v0.0.621 now block each other's saves until one drops it. The upgrade log says so; across spaces it lets one tenant hold up another.</li><li>A policy write that is refused lists up to five deployments, hostnames or nodes with their spaces, without a visibility filter. Only cluster administrators hold those permissions by default.</li><li>The agent's self-upgrade fetches the release binary over TLS and checks no checksum, although each release publishes one. The version comes from a cluster administrator.</li><li>The agent's unit sets <code>NoNewPrivileges</code> and nothing else: no capability bound, syscall filter, or memory and task limit.</li><li>Where the bucket reports no SHA-256 for an object, an archived record's hash is confirmed by size alone. <code>chunk-archive.md</code> states this.</li><li>Carried from 22 November: signing out clears the browser's copy of the token without revoking the session; a session opened by root for a user carries no durable marker of who opened it; the master password has no minimum length; a failed login logs the submitted username; the enrol token travels in the URL path.</li></ul></li><li>Not reviewed this time: the restore and import write paths beyond the diff of <code>restore.go</code>, the worker's application of the network map, the node-side archiver and upload code, the metric store's query cost, the frontend beyond a search for HTML sinks, and <code>agent_instructions.md</code>, which is served without authentication. Ingress path handling was read, not fuzzed.</li></ul></div><div><h3>How to read the identifiers</h3><p>OD-nn keep the 11 September audit's numbers so the reports can be read side by side; where a finding's rating changed, its previous severity is shown in the finding header. RR-01 to RR-19 were raised in the 12 September assessment, RR-20 to RR-26 during the 13 September re-review, RR-27 to RR-37 on 22 November, and RR-38 to RR-40 on {RECHECK_DATE}.</p><p class="small">Severity changes on {RECHECK_DATE}: RR-16 from Low to High, provisionally, because the finding had recorded read access only and the same path gives root on the node to a workload and a local account together; the code did not change. RR-16 was then fixed and closed in {FIX2_TAG}. RR-28 closed on a verified fix. No other rating changed. RR-11 keeps High although a control now exists, because the control is off by default and <code>security-severity.md</code> says not to lower a finding for a policy that was added. One question is left for the owner: RR-29, RR-30 and the new RR-38 all start from a compromised worker and disrupt the primary. They are recorded at Medium, and RR-38 follows them for consistency, but the matrix read literally gives High for a restricted path to substantial disruption of a shared service. Either the three move together or the reason for Medium should be written down.</p><p class="small">Earlier changes: RR-04 narrowed once host networking was gated, RR-10 and RR-11 were raised on closer reading, OD-02 and OD-12 narrowed when their main defect closed, RR-05 narrowed from High to Medium on 23 November, and RR-27 was rated High and closed the day after it was raised.</p></div></div>
<h3 style="margin-top:28px">Reproduction and evidence</h3><p>Rerun the bounded checks from the repository root; each log line says whether a PASS means reproduced, closed or still closed:</p><pre><code>python3 docs/security-reviews/2026-11-29-evidence/reproduce.py</code></pre><p class="small">The script injects its tests with <code>-overlay</code> and leaves application source unchanged; it reads the older tests from the two earlier evidence directories, which must stay in place. It tests the tree it sits in, so run it from a checkout of {RELEASE} to repeat these results. Rebuild this page with <code>python3 docs/security-reviews/2026-11-29-evidence/build_report.py</code>. Every evidence file was generated on {RECHECK_DATE} against commit {R7}, except the two for the fix of RR-16, which come from commit {X7}: the closure check and the output of the VM harness's volume checks, and <code>rr11-checks.txt</code>, which <code>reproduce_rr11.py</code> wrote on 1 December 2026 from a working tree that is not committed. The OD-04 closure log of 13 September and the scans of 22 and 23 November are in <code>2026-09-13-evidence/</code>.</p><div class="evidence-links">{evidence_links}</div></section>
</main><footer class="shell">Prepared by Claude Code from the local OpenDeploy repository. Re-checked {RECHECK_DATE} at {RELEASE}, commit {RECHECK[:12]}; first reviewed 13 September 2026. Open findings describe that commit and stated assumptions. One finding, RR-16, was fixed after the re-check, in {FIX2_TAG}. RR-11 was re-rated on 1 December 2026, for a change in the working tree that is not released and under methodology version 2; in {FIX2_TAG} and v0.0.636 it is High. This HTML uses no external scripts, fonts or analytics.</footer><script>{JS}</script></body></html>'''

OUT.write_text(document)
(EVIDENCE / "findings.json").write_text(json.dumps({"commit": RECHECK, "release": RELEASE, "date": UPDATED_ISO, "previous_recheck_commit": PREVIOUS, "first_review_commit": COMMIT, "baseline": BASELINE, "closed_on_this_date": sorted(CLOSED_IDS | {"RR-16"}), "fix_commit": FIX2_COMMIT, "fix_release": FIX2_TAG, "findings": FINDINGS, "closed": CLOSED, "accepted": ACCEPTED}, indent=2) + "\n")
print(f"Wrote {OUT} ({len(document.encode()):,} bytes)")
