#!/usr/bin/env python3
"""Builds ../opendeploy-security-report.html from findings.py and the evidence files beside it.

Run from anywhere: python3 docs/security-reviews/evidence/build_report.py
The build fails when a cited source no longer holds its anchor, when a
reproduction no longer passes, or when the counts the prose states changed.
"""
import collections
import html
import json
import pathlib
import re
import subprocess
import sys

EVIDENCE = pathlib.Path(__file__).resolve().parent
ROOT = EVIDENCE.parents[2]
OUT = EVIDENCE.parent / "opendeploy-security-report.html"
sys.path.insert(0, str(EVIDENCE))

from findings import (  # noqa: E402
    FINDINGS, POSITIONS, ASSUMPTIONS, REVIEW_DATE, RELEASE, RELEASE_COMMIT, RELEASE_TOOLCHAIN, RELEASE_BINARY_SHA256,
    METHODOLOGY_VERSION, UNCOMMITTED_PATHS, UNCOMMITTED_NOTE,
)

e = html.escape
SEVERITIES = ["Critical", "High", "Medium", "Low"]


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def excerpt(path, first, last, anchor):
    lines = (ROOT / path).read_text().splitlines()
    assert first <= last <= len(lines), f"{path}:{first}-{last} is past the end of the file"
    assert any(anchor in line for line in lines[first - 1:last]), f"{path}:{first}-{last} no longer holds {anchor!r}; read the finding again"
    code = "\n".join(f"{i:4}  {lines[i - 1]}" for i in range(first, last + 1))
    return f'<div class="excerpt"><code>{e(path)}:{first}-{last}</code><pre><code>{e(code)}</code></pre></div>'


def badge(severity):
    return f'<span class="badge {severity.lower()}">{e(severity)}</span>'


def refs(items):
    return " · ".join(f'<a href="{e(url)}" target="_blank" rel="noopener noreferrer">{e(title)}</a>' for title, url in items)


ids = [f["id"] for f in FINDINGS]
assert len(set(ids)) == len(ids), "a finding id is used twice"
ordered = sorted(FINDINGS, key=lambda f: (SEVERITIES.index(f["severity"]), f["id"]))
counts = collections.Counter(f["severity"] for f in FINDINGS)
total = len(FINDINGS)
assert (total, counts["Critical"], counts["High"], counts["Medium"], counts["Low"]) == (37, 0, 0, 26, 11), "the counts changed; rewrite the headline, the summary and the order of work"

head = git("rev-parse", "HEAD")
described = subprocess.run(["git", "describe", "--tags", "--exact-match", "HEAD"], cwd=ROOT, text=True, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout.strip()
assert git("merge-base", "--is-ancestor", RELEASE_COMMIT, "HEAD") == "", "the release is not an ancestor of the checkout"
ahead = int(git("rev-list", "--count", f"{RELEASE_COMMIT}..HEAD", "--", *UNCOMMITTED_PATHS))
dirty = bool(git("status", "--porcelain", "--untracked-files=all", "--", *UNCOMMITTED_PATHS))
tree = f"{RELEASE} ({RELEASE_COMMIT[:8]})"
if ahead:
    tree += f" plus {ahead} later commit{'s' if ahead != 1 else ''} to the code, at {head[:8]}"
tree_note = f"The review read the checkout of {REVIEW_DATE}: {tree}"
tree_note += ", with uncommitted changes. " + UNCOMMITTED_NOTE if dirty else "."

cards = []
for f in ordered:
    sections = "".join(
        f"<div><h4>{label}</h4><p>{e(f[key])}</p></div>"
        for key, label in [
            ("trigger", "Prerequisites"),
            ("evidence", "Why it happens"),
            ("validation", "Validation and limits"),
            ("fix", "Recommended fix"),
            ("close", "Closure criteria"),
        ]
    )
    sources = "".join(excerpt(*s) for s in f["sources"])
    references = f'<p class="references">{refs(f["refs"])}</p>' if f["refs"] else ""
    cards.append(
        f'<article class="finding" id="{f["id"]}" data-severity="{f["severity"].lower()}">'
        f'<div class="finding-meta">{badge(f["severity"])}<span>{f["id"]} · {e(f["area"])}</span><span class="verification">{e(f["level"])}</span></div>'
        f'<h3>{e(f["title"])}</h3><p class="impact">{e(f["impact"])}</p>'
        f'<div class="finding-body">{sections}</div>'
        f'<details><summary>Source evidence <span>{e(f["cwe"])}</span></summary>{sources}</details>{references}</article>'
    )

index_rows = "".join(
    f'<tr><td><a href="#{f["id"]}">{f["id"]}</a></td><td>{badge(f["severity"])}</td><td><a href="#{f["id"]}">{e(f["title"])}</a></td><td>{e(f["area"])}</td><td>{e(f["level"])}</td></tr>'
    for f in ordered
)
stats = "".join(f'<div class="stat {name.lower()}"><strong>{counts[name]}</strong><span>{name}</span></div>' for name in SEVERITIES)
position_rows = "".join(
    f'<tr id="{p["id"]}"><td><code style="white-space:nowrap">{e(p["id"])}</code></td><td><strong>{e(p["title"])}</strong></td><td>{e(p["text"])}</td><td>{e(p["where"])}</td></tr>' for p in POSITIONS
)
assumption_rows = "".join(f'<tr><td><strong>{e(a["title"])}</strong></td><td>{e(a["text"])}</td><td>{e(a["where"])}</td></tr>' for a in ASSUMPTIONS)


def named(*wanted):
    missing = [i for i in wanted if i not in ids]
    assert not missing, f"the order of work names findings that are not open: {missing}"
    return ", ".join(f'<a href="#{i}">{i}</a>' for i in wanted)


scans = {t: json.loads((EVIDENCE / f"govulncheck-{t}-summary.json").read_text()) for t in ["host", "linux-amd64", "linux-arm64"]}
assert sum(len(s["symbol_findings"]) + len(s["module_findings"]) for s in scans.values()) == 0, "the Go scan is no longer clean; the dependency section needs a table and a finding"
older = json.loads((EVIDENCE / "govulncheck-go1.27.4-linux-amd64-summary.json").read_text())
older_rows = "".join(
    f'<tr><td><a href="https://pkg.go.dev/vuln/{e(m["id"])}" target="_blank" rel="noopener noreferrer">{e(m["id"])}</a></td><td>{e(m["summary"])}</td><td><code>{e(m["fixed_version"])}</code></td></tr>'
    for m in older["module_findings"]
)
assert len(older["symbol_findings"]) == 6 and all(m["module"] == "stdlib" and m["fixed_version"] == "v1.27.5" for m in older["module_findings"]), "the scan with Go 1.27.4 changed; rewrite the note on the toolchain"
go_mod = (ROOT / "backend/go.mod").read_text()
assert re.search(r"^go 1\.27\.4$", go_mod, re.M), "backend/go.mod no longer states go 1.27.4; rewrite or remove the note on the toolchain"

audit = json.loads((EVIDENCE / "pnpm-audit.json").read_text())
npm_counts = collections.Counter(a["severity"] for a in audit["advisories"].values())
assert (sum(npm_counts.values()), npm_counts["high"], npm_counts["moderate"], npm_counts["low"]) == (20, 9, 10, 1), "the frontend audit changed; rewrite SEC-37"
npm_rows = "".join(
    f'<tr><td>{e(a["module_name"])} <small>{e(", ".join(sorted({x["version"] for x in a.get("findings", [])})))}</small></td>'
    f'<td><a href="{e(a["url"])}" target="_blank" rel="noopener noreferrer">{e(a["github_advisory_id"])}</a><small>{e(a["title"])}</small></td>'
    f'<td>{e(a["severity"])}</td><td><code>{e(a["patched_versions"])}</code></td></tr>'
    for a in audit["advisories"].values()
)

go_tests = (EVIDENCE / "go-tests.txt").read_text()
go_passed = len(re.findall(r"^ok\s", go_tests, re.M))
go_untested = len(re.findall(r"\[no test files\]", go_tests))
assert go_passed and not re.findall(r"^(FAIL|--- FAIL)", go_tests, re.M), "the backend test run has a failure"
fe_tests = (EVIDENCE / "frontend-tests.txt").read_text()
fe_passed = int(re.search(r"^ℹ pass (\d+)", fe_tests, re.M).group(1))
assert int(re.search(r"^ℹ fail (\d+)", fe_tests, re.M).group(1)) == 0, "the frontend test run has a failure"

REPRODUCTIONS = [
    ("TestSecurityReadinessResumeChmodFollowsASwappedSymlink", "SEC-01", "A symlink renamed over the readiness socket during a resume makes the agent's chmod land on a file outside the run directory. Function level, no container."),
    ("TestSecurityANodeListsAnyNumberOfChunkRecordsOverSeveralRequests", "SEC-11", "Three requests of 10,000 chunks from one node leave 30,000 records."),
    ("TestSecurityRegistryRealmCallsLoopback", "SEC-20", "The bearer realm of a registry makes the primary send a GET to a loopback HTTP URL."),
    ("TestSecurityRegistryPaginationForwardsBearerToAnotherOrigin", "SEC-20", "The pagination of a registry sends its bearer token to another origin."),
]
repro = (EVIDENCE / "reproduction-results.txt").read_text()
assert len(re.findall(r"^--- (PASS|FAIL): Test", repro, re.M)) == len(REPRODUCTIONS), "the reproduction log holds a test the table does not list"
repro_rows = []
for name, finding, meaning in REPRODUCTIONS:
    assert f"--- PASS: {name}" in repro, f"{name} did not reproduce; {finding} needs a rewrite or a removal"
    repro_rows.append(f'<tr><td><a href="#{finding}">{finding}</a></td><td><code>{e(name)}</code></td><td>{e(meaning)}</td><td><span class="badge medium">Reproduces</span></td></tr>')

EVIDENCE_LINKS = [
    ("findings.py", "Findings and positions as data"), ("build_report.py", "Report builder"), ("reproduce.py", "Reproduction script"),
    ("reproduction-results.txt", "Reproduction results"), ("go-tests.txt", "Backend test results"), ("frontend-tests.txt", "Frontend test results"),
    ("govulncheck-host-summary.json", "Go scan, host"), ("govulncheck-linux-amd64-summary.json", "Go scan, Linux amd64"),
    ("govulncheck-linux-arm64-summary.json", "Go scan, Linux arm64"), ("govulncheck-go1.27.4-linux-amd64-summary.json", "Go scan with Go 1.27.4"),
    ("pnpm-audit.json", "Frontend audit"), ("validate_report.cjs", "Page validation script"),
]
for name, _ in EVIDENCE_LINKS:
    assert (EVIDENCE / name).exists(), f"evidence file {name} is missing"
evidence_links = "".join(f'<a href="evidence/{e(name)}">{e(label)}</a>' for name, label in EVIDENCE_LINKS)

CSS = (EVIDENCE / "_style.css").read_text()
JS = (EVIDENCE / "_script.js").read_text()

document = f'''<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>OpenDeploy security report</title><style>{CSS}
.scorecard{{grid-template-columns:repeat(4,1fr) 1.7fr}}.callout li strong{{font-size:16px;margin-bottom:2px}}.callout li .small{{display:block}}@media(max-width:760px){{.scorecard{{grid-template-columns:repeat(2,1fr)}}}}</style></head>
<body><a class="skip" href="#findings">Skip to findings</a>
<div class="topbar"><div class="shell"><span class="brand">OPENDEPLOY</span><span>Security report · {e(REVIEW_DATE)}</span></div></div>
<header class="hero shell"><div class="eyebrow">Security report / {e(RELEASE)}</div><h1>{total} open findings. None is Critical or High.</h1>
<p class="lede">This report states the security findings that are open in OpenDeploy and the positions its owner accepts. It describes the current code and nothing earlier: a finding that is fixed leaves the report, and no release before {e(RELEASE)} is considered.</p>
<div class="meta"><span>Reviewed {e(REVIEW_DATE)}</span><span>Release <code>{e(RELEASE)}</code> at <code>{e(RELEASE_COMMIT[:12])}</code></span><span>Methodology version {METHODOLOGY_VERSION}</span><span>Source review, four executed reproductions, dependency scans</span></div>
<div class="scorecard">{stats}<div class="stat-note"><strong>{counts["Medium"]} Medium and {counts["Low"]} Low</strong>Every finding needs a starting position that is privately granted or already compromised: a deployment permission, a session token, root on a worker, or write access to a bucket. Two need only network reach of the primary, and those affect its availability. One needs only time.</div></div></header>
<nav class="nav" aria-label="Report sections"><div class="shell"><a href="#summary">Summary</a><a href="#findings">Findings</a><a href="#positions">Accepted positions</a><a href="#dependencies">Dependencies</a><a href="#scope">Scope</a><button id="print" type="button">Print</button></div></nav>
<main class="shell">
<section id="summary"><div class="intro-grid"><div class="callout"><strong>Where the findings are</strong>
<p>No finding gives an unknown internet caller access to a cluster. The open findings fall into six groups.</p>
<ul>
<li><strong>The workload and its node</strong>A container runs as root with no seccomp profile and no pids limit, and one path lets it change the mode of a host file.<span class="small"> {named("SEC-01", "SEC-02", "SEC-03", "SEC-04", "SEC-05", "SEC-06", "SEC-27", "SEC-36")}</span></li>
<li><strong>The boundary between spaces</strong>A mount, an ingress path and a DNS name each reach a deployment of another space, and refusals tell spaces apart.<span class="small"> {named("SEC-07", "SEC-08", "SEC-09", "SEC-32")}</span></li>
<li><strong>A compromised worker</strong>Root on one worker can fill or stop the primary, take a peer's routes and hold the GitHub token.<span class="small"> {named("SEC-10", "SEC-11", "SEC-12", "SEC-13", "SEC-14", "SEC-28", "SEC-29")}</span></li>
<li><strong>Sign-in and sessions</strong>A stolen session token does more and lasts longer than it should, and password hashing has no budget.<span class="small"> {named("SEC-15", "SEC-16", "SEC-17", "SEC-18", "SEC-30", "SEC-31", "SEC-33", "SEC-34")}</span></li>
<li><strong>Callers on the network</strong>The listeners have no handshake deadline, and a registry or a repository address can point the primary at internal services.<span class="small"> {named("SEC-19", "SEC-20", "SEC-21")}</span></li>
<li><strong>Certificates, backups, access rules and logs</strong>The primary's cluster certificate expires after a year, nothing revokes a certificate, and a restore trusts the bucket.<span class="small"> {named("SEC-22", "SEC-23", "SEC-24", "SEC-25", "SEC-26", "SEC-35", "SEC-37")}</span></li>
</ul></div>
<div class="scope"><p><strong>What this report is.</strong> One page for the state of the product from here on. It holds the open findings, the accepted positions and the assumptions an assessment makes. It holds no closed findings and no history of ratings; git has both.</p>
<p><strong>Tree.</strong> {e(tree_note)}</p>
<p><strong>Method.</strong> Every finding was read against the code of that tree, and four were executed as bounded tests. No finding was run against a live cluster or on a Linux node. Ratings follow <code>docs/engineering/security-severity.md</code> and are the reviewer's; the owner has not confirmed them.</p>
<p><strong>Not reviewed.</strong> The Rust implementation under <code>rust/</code> and the Go packages under <code>go/</code> are work in progress and no part of the released binary. The data model under <code>datamodel/</code> is a design.</p></div></div>
<h2 style="margin-top:34px">Recommended order of work</h2>
<div class="roadmap">
<div><span class="phase">01 / SHORT FIXES WITH A CLEAR TEST</span><h3>Close what one change closes</h3><p>Bind the readiness socket where the container cannot reach it. Verify the current password outside the engine and put the route under the credential limiter. Set header and idle timeouts on every listener. Refuse a status whose clock is the epoch. Reissue the primary's cluster certificate before it expires.</p><p class="small">{named("SEC-01", "SEC-17", "SEC-19", "SEC-29", "SEC-22")}</p></div>
<div><span class="phase">02 / THE BOUNDARY BETWEEN SPACES</span><h3>A reference the caller cannot view reads as unknown</h3><p>Require view on the deployment a mount names. Route and forward one cleaned path. Make the DNS label of a name unique in its space. Run the access checks before a law that compares spaces.</p><p class="small">{named("SEC-07", "SEC-08", "SEC-09", "SEC-32")}</p></div>
<div><span class="phase">03 / A WORKER AND A WORKLOAD THAT TURN HOSTILE</span><h3>Bound what a node may write, and what a container may do</h3><p>Limit the rate and the size of what a node writes, and the chunk records it holds. Make the WireGuard key of a node unique. Give workloads the default seccomp profile, a pids limit and no raw sockets.</p><p class="small">{named("SEC-10", "SEC-11", "SEC-12", "SEC-02", "SEC-03")}</p></div>
</div>
<h2 style="margin-top:34px">Open findings</h2><div class="table-wrap"><table><thead><tr><th>ID</th><th>Severity</th><th>Finding</th><th>Area</th><th>Evidence</th></tr></thead><tbody>{index_rows}</tbody></table></div></section>
<section id="findings"><div class="eyebrow">Open findings</div><h2>What each finding is, what it needs, and what closes it.</h2><p class="small">Each finding embeds the lines of code it rests on, read from the reviewed tree. Evidence is one of three kinds: reproduced by a test, verified by reading the source, or unconfirmed where a step is inferred.</p>
<div class="filters"><label>Search findings<br><input id="search" type="search" placeholder="Search a component, risk or finding ID…"></label><label>Severity<br><select id="severity"><option value="">All severities</option><option value="medium">Medium</option><option value="low">Low</option></select></label><span id="result-count">{total} of {total} findings</span></div>
{"".join(cards)}<p id="empty" class="no-results" hidden>No finding matches.</p></section>
<section id="positions"><div class="eyebrow">Accepted by design</div><h2>Positions the owner accepts, and what an assessment assumes.</h2><p class="small">Behaviour that matches an accepted position is not a finding. A reviewer who disagrees with a position argues against the position where it is written.</p>
<div class="table-wrap"><table><thead><tr><th>ID</th><th>Position</th><th>What it means</th><th>Where it is written</th></tr></thead><tbody>{position_rows}</tbody></table></div>
<h3 style="margin-top:30px">Assumptions</h3><div class="table-wrap"><table><thead><tr><th>Assumption</th><th>What it means for a finding</th><th>Where it is written</th></tr></thead><tbody>{assumption_rows}</tbody></table></div></section>
<section id="dependencies" class="dependencies"><div class="eyebrow">Dependencies</div><h2>No Go advisory in the release; the frontend build tools have twenty.</h2>
<p><strong>Go.</strong> govulncheck v1.8.0, the version the release workflow pins, reports <strong>no advisory at symbol or module level</strong> for the host, Linux/amd64 and Linux/arm64 with {e(RELEASE_TOOLCHAIN)}, the toolchain the {e(RELEASE)} binary was built with (vulnerability database of 11 December 2026).</p>
<p class="dependency-note"><strong>The toolchain is not pinned.</strong> <code>backend/go.mod</code> states <code>go 1.27.4</code>. A build with that toolchain reaches six advisories of the standard library, all fixed in Go 1.27.5. The release workflow takes the latest 1.27 and so built {e(RELEASE)} with 1.27.5. State <code>go 1.27.5</code> in <code>go.mod</code> so that no build uses the older one.</p>
<details><summary>The six advisories of Go 1.27.4</summary><div class="table-wrap" style="margin-top:14px"><table><thead><tr><th>Advisory</th><th>Summary</th><th>Fixed in</th></tr></thead><tbody>{older_rows}</tbody></table></div></details>
<p class="dependency-note"><strong>Frontend.</strong> <code>pnpm audit</code> reports {sum(npm_counts.values())} advisories ({npm_counts["high"]} high, {npm_counts["moderate"]} moderate, {npm_counts["low"]} low), all in build tools; see <a href="#SEC-37">SEC-37</a>. None ships in the bundle the Web UI serves.</p>
<details><summary>The frontend advisories</summary><div class="table-wrap" style="margin-top:14px"><table><thead><tr><th>Package</th><th>Advisory</th><th>Severity</th><th>Patched in</th></tr></thead><tbody>{npm_rows}</tbody></table></div></details></section>
<section id="scope"><div class="eyebrow">Scope and verification</div><h2>What was read, what was run, and what was not.</h2>
<h3>Reproductions</h3><p class="small">Bounded tests injected with a Go overlay, with no source edits. They use temporary directories, temporary databases and loopback servers only. A pass means the behaviour is present.</p>
<div class="table-wrap"><table><thead><tr><th>Finding</th><th>Test</th><th>What it shows</th><th>Result</th></tr></thead><tbody>{"".join(repro_rows)}</tbody></table></div>
<div class="checks" style="margin-top:22px"><div><h3>Checks completed</h3><ul>
<li><strong>Source review</strong> of the Go backend, the frontend, the API contract and the installer in the reviewed tree, for each finding and for the changes since the last review: the ending of an instance, deployment names unique in a space, the WireGuard device changed by its difference, and the sign-in changes.</li>
<li><strong>All {go_passed} backend packages with tests passed</strong> with <code>go test -count=1 ./...</code>; {go_untested} have no tests. The untracked file <code>backend/rust_architecture_exploration.go</code>, a sketch that does not compile, was left out of the build.</li>
<li><strong>{fe_passed} frontend tests passed.</strong></li>
<li><strong>govulncheck</strong> for three targets and <strong>pnpm audit</strong>, as above.</li>
<li><strong>The release binary</strong> of {e(RELEASE)} for Linux/amd64 was downloaded and matched its published checksum (<code>{e(RELEASE_BINARY_SHA256[:16])}…</code>); <code>go version -m</code> gives {e(RELEASE_TOOLCHAIN)} and commit <code>{e(RELEASE_COMMIT[:12])}</code>.</li></ul></div>
<div><h3>Limits</h3><ul>
<li><strong>Nothing ran on Linux.</strong> Mounts, cgroups, nftables, WireGuard, container escapes and kernel behaviour were read and not executed. The VM harness was not run.</li>
<li><strong>No live cluster was inspected</strong>, so findings that depend on a cluster's own rules or policies name what to check there.</li>
<li><strong>Most findings were read and not executed.</strong> Each one states what was not tested. A missing reproduction is a limit of the evidence and not a sign that the finding is hard to exploit.</li>
<li><strong>This is not a new audit of the whole product.</strong> It restates the findings that were open and reads the code that changed. Features were not searched again for new classes of fault.</li>
<li><strong>Ratings are the reviewer's.</strong> One question is open for the owner: whether the findings that start from a compromised worker and disrupt the primary (<a href="#SEC-10">SEC-10</a>, <a href="#SEC-11">SEC-11</a>, <a href="#SEC-29">SEC-29</a>) should be High under the matrix.</li></ul></div></div>
<h3 style="margin-top:28px">Keeping this report current</h3><p>A fix of a finding removes it from <code>evidence/findings.py</code> in the same change, and an id is not used again. Rebuild the page from the repository root:</p>
<pre><code>python3 docs/security-reviews/evidence/reproduce.py
python3 docs/security-reviews/evidence/build_report.py
node docs/security-reviews/evidence/validate_report.cjs</code></pre>
<div class="evidence-links">{evidence_links}</div></section>
</main><footer class="shell">Prepared by Claude Code from the local OpenDeploy repository on {e(REVIEW_DATE)}. Findings rest on the code of the reviewed tree and on stated assumptions. This page uses no external scripts, fonts or analytics.</footer><script>{JS}</script></body></html>
'''

OUT.write_text(document)
print(f"Wrote {OUT} ({len(document.encode()):,} bytes); {total} findings; tree: {tree}{' with uncommitted changes' if dirty else ''}")
