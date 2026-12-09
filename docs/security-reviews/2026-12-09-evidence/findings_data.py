"""Finding data for the security re-review of 9 December 2026.

This file is the data of the report of 29 November 2026 with one layer added at
its end: the re-check of 9 December at v0.0.650, whose content is in
recheck_20261209.py. Everything above that layer is as it stood in
2026-11-29-evidence/findings_data.py and describes v0.0.633 with the fixes up
to 7 December. Identifiers carry over.

origin: "audit" keeps the 11 September identifier (OD-nn); "review" items were
raised in the 12 September assessment; "new" items were found during the
13 September re-review; "recheck" items were raised on 22 November; "nov29"
items on 29 November.

How this file is laid out:
- FINDINGS, CLOSED and ACCEPTED below are the state of 23 November, taken from
  2026-09-13-evidence/findings_data.py with its layers applied. The dated notes
  of 22 and 23 November are kept in each finding's `history`. Source ranges
  were mapped to v0.0.633 (5738fcdc).
- The 29 November layer at the end of the file overrides the fields that are
  no longer accurate, adds one dated note per finding, closes RR-28 and adds
  RR-38 to RR-40. _apply() merges it.

Source ranges of open findings refer to RECHECK_COMMIT. Closed and accepted
rows keep the commit they were recorded against.
"""

def f(**kw):
    kw.setdefault("refs", [])
    kw.setdefault("prior", "")
    kw.setdefault("history", [])
    return kw


FINDINGS = [
f(id="OD-02", origin="audit", severity="Low", prior="Critical", area="Host filesystem / authorization", status="Source verified; residual",
  title="Host mount validation stays lexical: symlinked sources are not resolved on the node",
  cwe="CWE-59",
  impact="The Critical path is closed: parents of protected roots and / are rejected, and custom host mounts now require use_host_mounts, which only cluster_admin holds. What remains is that a permitted host path is never resolved on the node before it is bind-mounted, so a symlink under an allowed directory still reaches a protected tree.",
  trigger="A caller with use_host_mounts (cluster_admin by default) and a pre-existing symlink on the target node from an allowed path into a protected one. Both prerequisites are ones the design already treats as host-administrator trust.",
  evidence="containerHostMountDenied cleans the path and compares it with the denylist in both directions; its comment states the check is lexical and that administrators own symlinks. The runner copies HostPath into the mount unchanged and the containerd client only stats it to choose bind or rbind; no EvalSymlinks, openat2 or RESOLVE_BENEATH touches a mount source. The per-repository Nix store root, /var/lib/opendeploy-nix, is not on the denylist, and the list is hard-coded to /var/lib/opendeploy* whatever data directory is configured.",
  validation="Reproduced at the validator on 22 November (TestRecheckMountParentRejectedSymlinkAccepted, TestRecheckSpaceAdminHostMountDenied). No mount was executed.",
  fix="Resolve the source with EvalSymlinks on the node at mount time and re-apply the denylist to the resolved path, or open it with openat2 and RESOLVE_BENEATH relative to the allowed root. Fail the run rather than silently mount.",
  close="A symlink from an allowed host path into /var/lib/opendeploy must fail the run with a clear error; ordinary host mounts must keep working; the Nix store root must be on the denylist.",
  history=[["22 November 2026", "Still open. The gate and the denylist hold: a ported check shows /, /var, /var/lib and /var/lib/opendeploy rejected and a space_admin denied a custom mount. The same check shows a symlink that resolves to /var/lib/opendeploy passing the validator."]],
  sources=[["backend/app/primary/domain/deployments/validate.go", 869, 883], ["backend/lib/engine/runner/container.go", 1660, 1666], ["backend/lib/engine/ctrd/client.go", 254, 271]]),

f(id="OD-06", origin="audit", severity="Medium", prior="High", area="Credentials", status="Source verified",
  title="Eligible workers receive the entire configured GitHub token",
  cwe="CWE-269",
  impact="Any node scheduled to run one Nix build or one ghcr.io image obtains the full personal access token, unscoped to repository or node. A compromised worker holds the organisation's token. The hostile-flake path to the token is closed: the build container gets an explicitly constructed environment and never sees it.",
  trigger="Root on a worker, or a workload that escapes to the agent's uid. Eligibility needs only one scheduled instance that uses GitHub.",
  evidence="GetV1ClusterGithubCredentials returns the raw token after a coarse usesGithub check, which any scheduled Nix image build or ghcr.io remote image satisfies. The worker caches it in memory. The git manager injects it as a github.com-scoped extraHeader so it never reaches .git/config or argv, and the build container's env is TMPDIR, HOME and the CA bundle only.",
  validation="Read at ef1f3508. The containerized build and its egress rules are unchanged since 16 September.",
  fix="Mint a short-lived, repository-scoped installation token per checkout (GitHub App) or keep the token on the primary and have the primary perform fetches, shipping only the checkout to workers.",
  close="A worker must be able to fetch only the repositories of its scheduled deployments, and a captured credential must expire within hours.",
  history=[["22 November 2026", "Still open. The handler was ported to the new contract with the same body: one coarse usesGithub check, then the whole token."]],
  sources=[["backend/app/primary/clusterhandler/handler.go", 162, 175], ["backend/app/primary/clusterhandler/handler.go", 277, 289], ["backend/lib/engine/prepare/nixstore/build.go", 88, 92]]),

f(id="OD-09", origin="audit", severity="Medium", area="Authentication / availability", status="Source verified",
  title="Public password verification has no global memory or concurrency budget",
  cwe="CWE-770",
  impact="Each master-password or password-login attempt costs a 64 MiB Argon2id hash. Per-address rate limits exist and key on the socket address, but nothing bounds aggregate concurrency, and the limiter keys on the exact address, so an IPv6 /64 supplies unlimited independent buckets. Each of the two routes allows a burst of ten per address. require_passkey turns password login off before hashing; the master exchange always hashes.",
  trigger="Unauthenticated access to the web listener from many source addresses.",
  evidence="The middleware chain applies PerIP and PerIPAndPrefix limits; ratelimit.Global exists but is unused, and no semaphore wraps VerifyPassword. The limiter allocates one bucket per distinct address string. PostV1AuthMaster is NO_AUTH and hashes before any other check; PostV1AuthPasswordLogin hashes a decoy for unknown users.",
  validation="Read at ef1f3508. Load impact was not measured. RR-31 covers the authenticated hashing route that sits outside these limits.",
  fix="Wrap password verification in a global semaphore sized for the node, key rate limits on a /64 for IPv6 and a /24 for IPv4, and return 503 rather than queueing when the budget is exhausted.",
  close="A flood from many addresses must not raise the primary's resident memory beyond the semaphore's bound.",
  history=[["22 November 2026", "Still open, and the default exposure is wider on the unreleased branch: per-user password login is the default sign-in there, so two unauthenticated routes hash on demand instead of one."]],
  sources=[["backend/app/primary/run.go", 140, 156], ["backend/lib/middleware/ratelimit/ratelimit.go", 67, 83], ["backend/app/primary/webuihandler/auth.go", 44, 67]]),

f(id="OD-10", origin="audit", severity="Medium", area="Listeners / availability", status="Source verified",
  title="Public listeners lack header and TLS-handshake deadlines",
  cwe="CWE-400",
  impact="The Web UI HTTPS, cluster mTLS and enrollment listeners set no ReadHeaderTimeout, ReadTimeout or WriteTimeout. In Go 1.27 that means no TLS handshake deadline at all, so an unauthenticated peer can hold half-open connections on :443, :9443 and :9444 indefinitely and exhaust goroutines on the primary.",
  trigger="Network reachability of the primary's public ports.",
  evidence="The cluster server literal carries Handler, TLSConfig and BaseContext plus HTTP/2 ping timeouts, which act after the handshake; the enrollment literal has no timeouts; the Web UI literal carries Handler and BaseContext with TLSConfig attached afterwards, and also serves the plain-HTTP listener. The stdlib derives the handshake deadline from the minimum positive server timeout, so three zeros yield none. Netproxy's HTTPS listener has a 10-second header timeout, but its ClientHello deadline is cleared before hand-off onto an unbuffered channel, leaving an unbounded queueing window.",
  validation="Read at ef1f3508; no runtime probe was run.",
  fix="Set ReadHeaderTimeout (10s), IdleTimeout (75s) and a bounded MaxHeaderBytes on every listener; keep the netproxy pre-handshake deadline until Accept, and cap the number of parked handoffs.",
  close="A client that connects and sends nothing must be closed within the header timeout on every public port.",
  history=[["22 November 2026", "Still open on all four listeners. The Web UI server was rewritten into a manager with swappable listeners and still sets no timeout; the cluster and enrollment servers are byte-identical to 16 September. RR-28 raises the stakes: the release toolchain carries unauthenticated HTTP/2 and TLS denial-of-service advisories on the same listeners."]],
  sources=[["backend/app/primary/clusterserver/server.go", 42, 52], ["backend/app/primary/clusterserver/server.go", 84, 89], ["backend/app/primary/webui/server.go", 266, 286]]),

f(id="OD-11", origin="audit", severity="Medium", area="Registry client / SSRF", status="Reproduced against HEAD",
  title="Registry-supplied URLs can reach internal services and forward bearer tokens",
  cwe="CWE-918",
  impact="A hostile registry's bearer challenge points the primary at any URL, including plain-HTTP loopback and private addresses, and its Link header re-targets an authenticated pagination request to another origin. The OpenDeploy GitHub token is not at risk: the transport injects it only at ghcr.io/token and strips Authorization elsewhere.",
  trigger="Permission to create a deployment somewhere, which agent sessions hold, and a registry hostname the caller controls.",
  evidence="registryBearerToken parses the realm and issues a GET with no scheme or host restriction. registryGet sets the registry's bearer token on whatever URL nextRegistryPageURL returns, and non-GHCR registries use the default client. The image reference parser accepts any host with a dot or port.",
  validation="Both audit reproductions pass against ef1f3508 on loopback. The repo-validate route returns a generic message for images, so that entry point is a blind request; the deployment versions route returns the error text.",
  fix="Require https for realms, resolve and reject loopback, link-local, RFC1918, ULA and cluster-prefix destinations before dialling, restrict pagination to the registry's own origin, and use the same hardened transport for every registry.",
  close="A realm or Link pointing at 127.0.0.1 or a private range must be refused without a connection attempt.",
  history=[["22 November 2026", "Still open. Both loopback reproductions were rerun unchanged on 22 November and pass; the three packages have an empty diff since 16 September."]],
  sources=[["backend/lib/engine/versionprovider/containerimage.go", 196, 220], ["backend/lib/engine/versionprovider/containerimage.go", 155, 164], ["backend/lib/engine/versionprovider/containerimage.go", 166, 181]]),

f(id="OD-12", origin="audit", severity="Low", prior="Medium", area="Authentication", status="Source verified; residual",
  title="Passkey clone warnings are recorded but never acted on",
  cwe="CWE-287",
  impact="When an authenticator's signature counter fails to advance, the WebAuthn library sets CloneWarning on the credential and still accepts the login. Nothing in the backend reads the flag, so a cloned counter-based authenticator signs in without a refusal, a log line or an alert. Synced passkeys report a zero counter and are unaffected either way.",
  trigger="A cloned authenticator that maintains a signature counter.",
  evidence="The shared save callback now calls users.SetCredential, which replaces the entry with the same credential id and stamps it as used. The stored JSON therefore carries the latest counter and the library's cloneWarning field, but CloneWarning is not referenced anywhere under backend/.",
  validation="Closure of the duplicate-row half executed on 22 November (TestRecheckPasskeySaveReplacesByCredentialID); the clone-warning half was traced in source and in go-webauthn v0.16.3.",
  fix="After FinishLogin, read CloneWarning on the returned credential and refuse the login or raise an operator-visible alert.",
  close="A login whose signature counter does not advance must be refused or must raise an alert an administrator sees.",
  history=[["22 November 2026", "Narrowed. The duplicate-row defect closed in v0.0.614 (80b8fbd): credentials are replaced in place by id, and a ported check through the service callback leaves one row carrying the latest counter. What remains is the second half of the original fix."]],
  sources=[["backend/app/primary/webuihandler/passkey.go", 60, 70], ["backend/app/primary/domain/users/users.go", 174, 188]]),

f(id="OD-13", origin="audit", severity="Low", prior="Medium", area="Frontend supply chain", status="Lockfile scanner verified",
  title="Frontend build dependencies have outstanding advisories",
  cwe="CWE-1104",
  impact="Twenty advisories (9 high, 10 moderate, 1 low) are reported, all reached through vite, postcss, nanoid, source-map-js and yaml. None ships in the bundle served to browsers; the exposure is a developer running the dev server. pnpm audit --prod reports the same set because the tailwind vite plugin sits in dependencies.",
  trigger="A developer running pnpm run dev against hostile input, or a build with attacker-controlled CSS source. Neither applies to the deployed Web UI.",
  evidence="pnpm-lock.yaml is unchanged since 13 August. vite is pinned at 7.1.7 in devDependencies; tailwindcss and @tailwindcss/vite are in dependencies. The runtime dependency set is codemirror, lezer, bip39, vanjs and vanjs-feather, none of which carries an advisory.",
  validation="pnpm audit and pnpm audit --prod were rerun read-only on 22 November; the inventory is preserved in the evidence directory.",
  fix="Bump vite to the current 7.x, which pulls fixed postcss and nanoid, and move tailwindcss and @tailwindcss/vite to devDependencies so the production audit is meaningful.",
  close="pnpm audit --prod must report zero advisories.",
  history=[["22 November 2026", "Still open and larger: 20 advisories on 22 November against 14 in September, with a byte-identical lockfile. The new entries are fresh advisories against the same pinned packages."]],
  sources=[["frontend/package.json", 20, 40]]),

f(id="RR-01", origin="review", severity="High", area="Workload isolation", status="Source verified",
  title="Workload containers have no CPU, memory or pids limits, and the /dev/shm override has no upper bound",
  cwe="CWE-770",
  impact="A single deployment can consume all memory, CPU and process slots on its node and take the OpenDeploy agent, containerd and every co-tenant down with it. Build containers received limits in b6ce56b; workloads did not.",
  trigger="Any deployment permission. No hostile intent is required; a memory leak suffices.",
  evidence="The workload ContainerSpec sets ID, image, user, env, args, cwd, dev-shm size, file-descriptor limit, mounts, log fields and netns, and never populates Resources, so the OCI memory, CPU and pids options are skipped. dev_shm_size_kb is an optional value with a lower bound of 1 and no upper bound; unset, the runtime default of 64 MiB applies. OOM detection is wired to builds only.",
  validation="Read at ef1f3508. The resource wiring added for builds applies only when Resources is non-nil.",
  fix="Give workloads node-default memory, CPU and pids budgets with a per-deployment override in the spec, bound dev_shm_size_kb by the memory budget, and reflect OOM kills in the run report.",
  close="A workload that allocates without bound must be OOM-killed inside its cgroup while the agent and other workloads keep running.",
  history=[["22 November 2026", "Still open. The runner was reworked for the new data model and the workload spec still never sets Resources; the deployment contract has no resource fields."]],
  sources=[["backend/lib/engine/runner/container.go", 593, 611], ["backend/lib/engine/ctrd/client.go", 323, 334], ["backend/app/primary/domain/deployments/validate.go", 755, 763]]),

f(id="RR-02", origin="review", severity="Medium", area="Workload isolation", status="Source verified",
  title="Workloads run without a seccomp profile, as root, without a user namespace, and with CAP_NET_RAW",
  cwe="CWE-250",
  impact="The kernel attack surface exposed to a workload is larger than the Docker default: the full syscall table, root in the container, containerd's default capability set including CAP_NET_RAW, and no user-namespace boundary. This lowers the bar for every runtime escape, including the class OD-03 tracked.",
  trigger="Any deployment permission and a hostile or compromised image.",
  evidence="DefaultSeccomp is set only on build and maintenance specs, so seccomp.WithDefaultProfile is never applied to workloads. No WithUserNamespace, uid mapping, AppArmor or capability option appears in the workload path; the spec can set a user but nothing requires one.",
  validation="Read at ef1f3508. CAP_NET_RAW was confirmed in the default capability list of the pinned containerd v2.3.5 module, not on a running container.",
  fix="Apply the default seccomp profile to workloads, drop CAP_NET_RAW and other unneeded capabilities, default to a non-root user when the image does not set one, and evaluate user namespaces once containerd's idmapped mount support is confirmed on target kernels.",
  close="A workload must be unable to open a raw socket or call a syscall outside the default profile.",
  history=[["22 November 2026", "Still open; the containerd client code is unchanged since 16 September."]],
  sources=[["backend/lib/engine/ctrd/client.go", 335, 337], ["backend/lib/engine/runner/container.go", 593, 611], ["backend/lib/engine/ctrd/client.go", 302, 304]]),

f(id="RR-03", origin="review", severity="Medium", area="Volumes / authorization", status="Source verified",
  title="Cross-deployment mounts give read-write access to default-space volumes with no authorization check",
  cwe="CWE-285",
  impact="A deployment in any space can mount, read-write, the default volume of any same-node deployment in the default space, and an agent session can do it too. The validator checks locality only and its error messages return the source deployment's name and space to callers who may not be entitled to see it.",
  trigger="Create or update permission in any space on a node that also hosts default-space deployments.",
  evidence="validateCrossDeploymentMountSources allows a source in the caller's space or the default space, on the same node, with a default volume. No verb is checked on the source deployment, and use_host_mounts inspects only Runtime.Mounts. The runner honours READ_WRITE.",
  validation="Read at ef1f3508. The exempted space is the global space (1); the system space is 0. The other refusals in the same function act as existence, node and volume oracles by deployment id.",
  fix="Require view (or a dedicated mount verb) on the source deployment in its own space, default cross-space mounts to read-only, and drop the name from the refusal message for sources the caller cannot see.",
  close="A caller without access to the source deployment must be refused with a message that does not name it.",
  history=[["22 November 2026", "Still open. An existing test (TestDeploymentHostAccessDefaultsAndManagedVolumes) asserts the behaviour: a read-write cross mount succeeds without any host permission."]],
  sources=[["backend/app/primary/domain/deployments/validate.go", 885, 909], ["backend/app/primary/webuihandler/deployments.go", 100, 112], ["backend/lib/engine/runner/container.go", 1653, 1659]]),

f(id="RR-04", origin="review", severity="Medium", prior="High", area="Host networking / policy", status="Source verified",
  title="Host-network deployments bypass network policy and keep CAP_NET_RAW",
  cwe="CWE-284",
  impact="Selecting host networking now requires use_host_network, held by cluster_admin only, which is why the severity drops. The isolation gap itself is unchanged: a host-mode container shares the host netns, so it reaches every loopback listener, every other space's and node's workload addresses, and can sniff with CAP_NET_RAW. No nftables rule can match it.",
  trigger="use_host_network, or an operator-authored wildcard template that inherited it (RR-21).",
  evidence="The gate is enforced on create, on update against both the saved and the proposed spec, and on space moves, and agent rules exclude the verb. The input chain matches only the build interface set and its policy is accept; host-mode containers have no veth to match on. The containerd client sets no capability option, so containerd's default set applies.",
  validation="Gate tests pass at ef1f3508. Policy behaviour was traced in source; no Linux enforcement test was run.",
  fix="Document host mode as host-administrator trust, drop CAP_NET_RAW from host-mode workloads, and consider an input-chain rule set keyed on the workload's uid or cgroup for the listeners it must not reach.",
  close="A host-mode workload must be unable to reach the enrollment and cluster listeners on loopback.",
  history=[["22 November 2026", "Still open. The permission gate was ported and holds; the isolation gap is identical."]],
  sources=[["backend/app/primary/webuihandler/deployments.go", 100, 129], ["backend/lib/network/filter.go", 141, 155]]),

f(id="RR-05", origin="review", severity="Medium", prior="High", area="Host ports / ingress plan", status="Narrowed; fix committed, not released",
  title="A port forward can still take a port above 1023 that a host service uses",
  cwe="CWE-284 / CWE-362",
  impact="A forward claims its port on every address of the node. The platform now refuses a port another deployment forwards and its own listeners, and requires a cluster-admin permission below 1024, but it cannot know about other services the host runs. A deployer can still forward a port of 1024 or above that such a service uses, for example an sshd moved to 2222, a database or a monitoring agent, and traffic arriving for that port on the node's addresses then goes to the deployer's container. Connections to the service over loopback are no longer affected.",
  trigger="Create or update permission on a deployment in any space, and a host service listening on a port of 1024 or above on a node the deployment can be placed on.",
  evidence="The reservation list is built from the cluster settings and the WireGuard port only, and the permission check looks at the port number. A forward's prerouting rule matches fib daddr type local, so it takes precedence over a socket the host has bound on the same port. Nothing lets an administrator name further ports to protect.",
  validation="Read at commit 73f163c on 23 November. The closed part is covered by unit tests, a closure check, a kernel test run in a Linux container and a passing run of the VM harness; the residual was not executed.",
  fix="Let an administrator reserve further host ports per cluster or per node, or allow non-admin forwards only inside a configured port range.",
  close="A deployer without a host permission must not be able to forward a port the administrator has reserved for a host service.",
  history=[["22 November 2026", "Still open. The ingress plan was rewritten around per-node, per-port selector sets and forward handling is equivalent: only a forward against an ingress claim is rejected."],
           ["23 November 2026", "Most of this finding was fixed in commit fa23e93, not released; that part is in the closed table as RR-05 (part). What remains is narrower and is described here."]],
  sources=[["backend/app/primary/domain/deployments/ingress_plan.go", 15, 21], ["backend/app/primary/webuihandler/deployments.go", 132, 153]]),

f(id="RR-06", origin="review", severity="Medium", area="Ingress proxy", status="Source verified",
  title="Ingress path-prefix routing forwards un-normalised paths across tenant prefixes",
  cwe="CWE-22 / CWE-436",
  impact="Prefix matching runs on the decoded request path without cleaning, and forwarding sends either the raw bytes or a decoded-and-stripped path. /api/../secret routes on the /api prefix and reaches that prefix's backend, which will normalise it to /secret. Because each prefix is a cross-deployment claim, the routing decision and the served resource can disagree across a tenant boundary.",
  trigger="An HTTPS ingress hostname shared by two prefixes owned by different deployments, and an upstream that normalises paths.",
  evidence="routePrefixMatch is HasPrefix plus a segment-boundary check on r.URL.Path. The handler is the server itself, so no ServeMux cleaning applies. With strip enabled the trim operates on the decoded path and RawPath is discarded; without it the raw path is forwarded byte for byte. Route definitions are cleaned at admission; requests are not.",
  validation="Read at ef1f3508. No fuzzing of encoded or dot-segment paths was run.",
  fix="Reject requests whose decoded path contains dot segments or whose cleaned form differs, match and forward the same representation, and derive X-Forwarded-Prefix from the matched prefix.",
  close="A request for /api/../secret must be refused or routed by its cleaned path, never forwarded to the /api backend.",
  history=[["22 November 2026", "Still open; the netproxy diff since 16 September is type-level only."]],
  sources=[["backend/app/netproxy/https.go", 73, 80], ["backend/app/netproxy/https.go", 172, 188], ["backend/app/netproxy/https.go", 230, 246]]),

f(id="RR-07", origin="review", severity="Medium", area="Cluster networking", status="Source verified; kernel effect inferred",
  title="Duplicate WireGuard keys and underlay addresses are not rejected",
  cwe="CWE-345",
  impact="Nothing compares a node's reported WireGuard public key or underlay address with other nodes'. An enrolled node can report another node's key; both are published as distinct peers to every node whose map holds both, and the kernel keys peers by public key, so the later configuration overwrites the earlier one and the victim's routes collapse onto the impostor.",
  trigger="A member node, via its own report. It needs the victim's public key, which it receives only when the victim hosts a placement in one of the spaces its own map covers.",
  evidence="NormalizeNodeUnderlay checks parse, zone and address family only. ReportNode writes the reported underlay and key onto the node row with no comparison to other nodes, and the node table has no uniqueness constraint on either column. The node publisher copies the reported key into each projection unchecked.",
  validation="Source traced end to end at ef1f3508; the peer-collapse step rests on WireGuard's documented per-key peer identity and was not executed in the VM harness.",
  fix="Enforce uniqueness of WireGuard public keys and underlay addresses at enrollment and on report, and bind the reported key to the node's enrollment identity.",
  close="A report carrying another node's public key must be rejected and logged.",
  history=[["22 November 2026", "Still open, with a narrower prerequisite. The publisher that distributed every key to every node was replaced on 8 October; maps are now scoped per node. The render-time checks that the old publisher had were removed and no write-time uniqueness check replaced them."]],
  sources=[["backend/app/primary/domain/nodes/nodes.go", 168, 185], ["backend/app/primary/domain/nodes/nodes.go", 186, 207], ["backend/app/primary/nodepublisher/render.go", 72, 79]]),

f(id="RR-08", origin="review", severity="Medium", area="Agent sessions", status="Source verified",
  title="Agent-session approval never checks the approval code and request-start is unauthenticated",
  cwe="CWE-306 / CWE-451",
  impact="Anyone who can reach the web listener can open the single pending agent-session slot for any user by sequential id, and the request it plants looks identical to a legitimate one except for a code the API never verifies. Approving it hands the attacker a delegated token that acts as the approver within the delegable rules. The slot can also be kept occupied to block the real agent.",
  trigger="Network reachability and a guessable user id (ids are dense from 1, and an unknown id answers with a distinct 404). For token theft, an operator approving without comparing the code.",
  evidence="AgentSessionApproveRequest carries only session_id and the handler never reads ApprovalCode; the frontend renders the code read-only. request-start is NO_AUTH, keyed by user_id, and returns 409 while a pending request younger than ten minutes exists. The limiter allows a burst of three and then one request per twenty seconds per address; one request per ten minutes is enough to hold a user's slot.",
  validation="Read at ef1f3508. The earlier wording of the rate limit (3 per 10 minutes) was wrong and is corrected here; auth.md repeats the error.",
  fix="Require the approval code in the approve request and compare it server-side, bind request-start to a short-lived challenge issued to the operator, and allow more than one pending request per user so a planted request cannot block the real one.",
  close="Approving with a wrong or missing code must fail; a request planted by a third party must not be approvable by accident.",
  history=[["22 November 2026", "Still open. The handlers and contract were rewritten with the same behaviour; existing tests pin the single pending slot."]],
  sources=[["backend/app/primary/webuihandler/agent_sessions.go", 241, 262], ["backend/app/primary/webuihandler/agent_sessions.go", 116, 137], ["api-contract/model_sessions_operations.proto", 59, 61]]),

f(id="RR-09", origin="review", severity="Medium", area="Cluster PKI / availability", status="Source verified",
  title="The primary's cluster leaf certificate expires after one year and nothing reissues it",
  cwe="CWE-298",
  impact="Worker leaves renew from 90 days out, but the primary's own leaf is minted once at bootstrap with a 365-day validity and never renewed. Workers verify the full chain, so on day 366 every cluster connection fails and, because renewal rides that connection, nothing self-heals. A cluster-wide outage on a known date.",
  trigger="Time. The first affected installs reach the date one year after bootstrap.",
  evidence="GenerateNodeCertificateWithServerName sets NotAfter to now plus 365 days. BootstrapPrimary returns early whenever material exists, and run.go only loads it. The Web UI local TLS material has a self-renew path; the cluster leaf does not.",
  validation="Traced in source at ef1f3508. No test advances the clock.",
  fix="Reissue the primary leaf under the existing CA before expiry using the same window logic as workers, and hot-swap the listener's certificate via GetCertificate.",
  close="A primary whose leaf is within the renewal window must present a fresh certificate without restart.",
  history=[["22 November 2026", "Still open; nothing reissues the leaf. A fix should keep the key, because the enrollment pin is derived from this certificate."]],
  sources=[["backend/util/certu/sign.go", 126, 136], ["backend/app/primary/domain/pki/material.go", 138, 154]]),

f(id="RR-10", origin="review", severity="Medium", prior="Low", area="Authentication", status="Source verified",
  title="No re-authentication for passkey enrolment or master-password rotation, and the session token lives in localStorage",
  cwe="CWE-306 / CWE-922",
  impact="Any live human session token can add a passkey to the account and overwrite the master password without a fresh assertion or the old password. The master password no longer signs anyone in, but it opens a root session that can create users with any grants and open a session for any user, so the consequence is unchanged. The token is stored in localStorage and echoed back by the current-session endpoint.",
  trigger="A session token obtained through XSS, a shared machine or a logged response. Bearer headers mean there is no CSRF exposure.",
  evidence="Passkey register endpoints require only requireHuman. PostV1AuthMasterPasswordSave requires human plus cluster update and never calls verifyMasterPassword; the separate verify endpoint is not bound to the save. login.js persists the token under authSession. Sessions are now server-side rows the owner can list and revoke, but revoking a session does not remove a passkey added through it, and signing out clears local storage without revoking the session.",
  validation="Read at ef1f3508. RR-31 covers the password-change route, which also acts as an unthrottled oracle for the current password.",
  fix="Require a fresh passkey assertion or the current master password within the same request for enrolment and rotation, and stop echoing the token from the current-session endpoint.",
  close="Rotation without the current password, and enrolment without a recent assertion, must both fail.",
  history=[["22 November 2026", "Still open; both closure conditions fail. One new control exists on the unreleased branch: changing or clearing an existing account password requires the current one. Setting a first password and deleting a passkey do not."]],
  sources=[["backend/app/primary/webuihandler/auth.go", 69, 98], ["backend/app/primary/webuihandler/passkey.go", 180, 204], ["frontend/src/state/login.js", 104, 115]]),

f(id="RR-11", origin="review", severity="High", prior="Medium", area="Ingress / ACME", status="Source verified",
  title="ACME certificates and private keys are shared by hostname across spaces",
  cwe="CWE-284 / CWE-522",
  impact="ACME issuance sweeps every deployment's HTTPS routes and stores certificates under a global hostname key. A node then receives the private key for any hostname its scheduled routes name. A deployment in space X that declares a route for space Y's hostname, on another node or under another path prefix, obtains Y's ACME private key and can serve Y's traffic.",
  trigger="Create or update permission in any space, and a hostname another space already uses. Claims collide only on the same node, address, port, hostname and prefix.",
  evidence="acmeHostnames sweeps every deployment's HTTPS routes with no space filter. The bundle is stored as the global-space secret acme.cert.<hostname>; that name is not reserved, so a deployment in any space can also bind it as an ordinary secret. addIngressCertRefs grants the secret to a node by hostname match on its scheduled routes. resolveClaim compares hostname, kind and prefix on the same node and port with intersecting listen sets and has no space field, so another node or another prefix never conflicts.",
  validation="Read at ef1f3508; the key-delivery path was traced across the functions and not exercised end to end.",
  fix="Record the owning space for each hostname on first claim and reject routes from other spaces, key ACME secrets by space and hostname, and deliver a key only to routes of the owning space.",
  close="A second space claiming an existing hostname must be rejected at write time and must never receive the key.",
  history=[["22 November 2026", "Still open. Claim resolution was rewritten and still has no notion of space. One addition: the bundle is an ordinary global-space secret whose name is not reserved."]],
  sources=[["backend/app/primary/domain/acmeissue/acmeissue.go", 105, 126], ["backend/app/primary/clusterhandler/handler.go", 240, 258], ["backend/lib/ingressplan/ingressplan.go", 400, 421]]),

f(id="RR-12", origin="review", severity="Medium", area="Source resolver / SSRF", status="Source verified",
  title="The repository resolver accepts local paths, git@ SSH and any HTTP host",
  cwe="CWE-918 / CWE-200",
  impact="Anyone who can create a deployment gets outbound HTTP and SSH from the primary and a filesystem-existence oracle: an existing local path is passed to git and fails with \"not a git repository\", a missing one fails with a parse error, and a local git repository is cloned and built. The clone runs on the host as the agent user, on the primary during validation and on workers at prepare.",
  trigger="Create permission in any space, which agent sessions hold.",
  evidence="resolveCloneURL returns any existing path and any git@ prefix verbatim, and accepts http and https for any host; only option injection and non-http schemes are rejected. Deployment validation adds no host allowlist, and the repo-validate endpoint returns git's error text.",
  validation="Read at ef1f3508.",
  fix="Accept only https URLs to an operator-configured host allowlist, reject local paths and git@ outright, and run validation fetches from a dedicated netns with the same egress policy as builds.",
  close="A repo of /etc/passwd or of an internal http host must be rejected before any process is started.",
  history=[["22 November 2026", "Still open; backend/lib/repo has an empty diff since 16 September."]],
  sources=[["backend/lib/repo/git/gitmanager.go", 67, 90], ["backend/app/primary/webuihandler/repo_validate.go", 60, 70]]),

f(id="RR-14", origin="review", severity="Medium", area="Backup / restore", status="Source verified",
  title="Backup restore accepts a tampered database",
  cwe="CWE-345",
  impact="Restore validates that the secrets store unlocks with the recovery code, that cluster TLS material decrypts and that the Web TLS bundle parses. Encrypted rows are authenticated individually, but users with their password hashes, grants, rule templates, the system config holding the master-password hash, every deployment spec, and the write log and tables themselves are plaintext. Anyone with bucket write access can add an admin or a hostile deployment to a genuine backup and it restores cleanly with the real CA.",
  trigger="Write access to the backup bucket and an operator performing a disaster-recovery restore.",
  evidence="Restore is stock litestream followed by unlockRestoredSecrets and primarybootstrap.Validate; no checksum, signature or manifest is checked, and nothing reconciles the tables against the write log at restore or start. Secret seals now bind the secret id only: the associated data no longer carries the system class or name, so relabelling a row's space or name is not detected. A system secret relabelled into the global space becomes revealable, and a known plaintext relabelled as the cluster CA would be loaded at the next start.",
  validation="No verification code exists in backup/ or installer/restore.go; the tamper paths are inferred from that absence, the schema and the seal's associated data, not executed.",
  fix="Sign or HMAC the backup manifest with a key derived from the recovery code, verify it before unlock, print the restored admin list and deployment count for operator confirmation, and put the secret's class and system name back into the seal's associated data.",
  close="A backup with one plaintext row altered must fail restore.",
  history=[["22 November 2026", "Still open. The data-model rewrite widened what is plaintext, and a change to how secrets are sealed removed one thing that used to be authenticated."]],
  sources=[["backend/app/installer/restore.go", 99, 116], ["backend/app/primary/backup/process.go", 161, 182], ["backend/app/primary/domain/secrets/secrets.go", 673, 678]]),

f(id="RR-15", origin="review", severity="Medium", area="Cross-space authorship", status="Source verified",
  title="Secret and config rotation writes deployments across spaces, and delete refusals leak cross-space names",
  cwe="CWE-863 / CWE-200",
  impact="Rotating a shared secret enumerates every deployment in the cluster and writes a new event for each referencing one, authored as the caller and bypassing the deployment update path and its host-access gate. The caller needs only update on the secret. Separately, the delete refusal for a referenced secret, config or asset lists referencing deployments as space / node / name cluster-wide, with no visibility filter.",
  trigger="Update on a secret that deployments in other spaces reference (any space may reference default-space secrets), or delete on any referenced value.",
  evidence="Rotation lists every active deployment with no space or visibility filter and appends a deployment mutation per match in the same commit, authored as the caller and bypassing the deployment handlers and their host-access gate. RefDetails renders every referencing deployment's space, node and name into the client-visible message, and panics on a query error inside the write transaction.",
  validation="Read at ef1f3508. Count mismatches surface only as a fixed 409, and an expected_seq of 0 skips the staleness check.",
  fix="Restrict rotation to deployments the caller can update and report the rest as skipped, route the writes through the deployment service, and filter refusal details to deployments the caller can see.",
  close="A caller without update in space Y must not author events there, and must not see Y's deployment names in a refusal.",
  history=[["22 November 2026", "Still open in both halves. Rotation now appends deployment mutations to the same commit instead of inserting events, with the same reach; existing tests assert the cluster-wide rewrite."]],
  sources=[["backend/app/primary/domain/values/references.go", 92, 105], ["backend/app/primary/domain/values/references.go", 60, 69], ["backend/app/primary/domain/deployments/refs.go", 131, 161]]),

f(id="RR-16", origin="review", severity="Low", area="Filesystem hygiene", status="Source verified",
  title="Asset cache, volume and store roots are world-readable and the mode is re-applied",
  cwe="CWE-732",
  impact="The asset cache, volumes root, per-deployment volume directories, releases and the new Nix store root are 0755 and asset files 0644, so any local user on the node reads asset plaintext, asset-backed env values and volume data. The mode is re-applied at every agent start, install and prepare, so tightening it by hand is silently undone.",
  trigger="An unprivileged local shell on a node.",
  evidence="ainit ensures the roots at 0755 on every start via MkdirAll plus an unconditional Chmod; the runner creates volume directories at 0755 and only chowns the leaf.",
  validation="Read at ef1f3508; the unconditional chmod is in the goutil helper the roots are created with.",
  fix="Create roots at 0750 owned by the opendeploy group, add the workload uid to that group or chown per directory, and stop re-applying modes to existing directories.",
  close="A user outside the opendeploy group must be unable to list the asset cache or a volume directory.",
  history=[["22 November 2026", "Still open. The installer repeats the same modes."]],
  sources=[["backend/ainit/ainit.go", 78, 95], ["backend/lib/engine/runner/container.go", 1243, 1254]]),

f(id="RR-17", origin="review", severity="Low", area="Installer", status="Source verified",
  title="Restore credentials and the recovery code are passed on argv",
  cwe="CWE-214",
  impact="The install command takes the S3 secret access key and the secrets-store recovery code as flags, so both are visible in the process list and land in shell history for the duration of a restore. The litestream child already receives its configuration over stdin; the CLI hop is the gap.",
  trigger="A local user during the install window, or later access to shell history.",
  evidence="installer.go declares --restore-s3-secret-access-key and --recovery-code, and restore validation requires both with no env or file alternative.",
  validation="Read at ef1f3508.",
  fix="Read both from environment variables or a file descriptor, and print a warning if they arrive on argv.",
  close="A restore must be possible without either secret appearing in argv.",
  history=[["22 November 2026", "Still open."]],
  sources=[["backend/app/installer/installer.go", 107, 113]]),

f(id="RR-18", origin="review", severity="Low", area="Audit trail", status="Source verified",
  title="Secret reveals are not audited and the generated audit hook is unused",
  cwe="CWE-778",
  impact="Reveal authorises, decrypts and returns with no log line and no row. Writes are recorded in the write log with an author, but reads leave no trace, so a compromised session can drain a space's secrets undetected. The mux exposes an Audit callback that nothing wires up or calls.",
  trigger="Any principal with reveal.",
  evidence="PostV1SecretsReveal and RevealByRef contain no logging. MuxConfig.Audit is declared, never set in run.go and never invoked by the generated mux, and the mux writes no access log. Writes made from a root session are recorded as author 0, so they cannot be attributed to a particular root session.",
  validation="Read at ef1f3508.",
  fix="Append a reveal event with actor, secret id and source address to a retained audit table and wire the mux Audit hook for privileged verbs.",
  close="Every reveal must be attributable to a session after the fact.",
  history=[["22 November 2026", "Still open for reveals. One statement from September no longer holds: settings changes and user creation now carry an author in the write log."]],
  sources=[["backend/app/primary/webuihandler/secrets.go", 274, 290], ["backend/apigen/mux.gen.go", 20, 24]]),

f(id="RR-19", origin="review", severity="Medium", area="Log storage / availability", status="Source verified",
  title="There is no per-node log volume cap",
  cwe="CWE-770",
  impact="Retention is by age only (30 days) and ingestion has no rate limit or backpressure; drops happen only after a write already failed. A deployment logging more than the disk can hold in 30 days fills the volume, at which point compaction stops because the free-space check lives inside it. The log archive shares /var/lib with the primary database and containerd on a default install.",
  trigger="One chatty or looping workload.",
  evidence="retentionDays is the only pruning parameter; rollupTargetBytes is an output size target. ensureFreeSpace is called from compaction only.",
  validation="Read at ef1f3508. Whether the agent stays up on a full volume was not traced through the collector and commit paths.",
  fix="Add a per-node byte budget that evicts oldest files first, a per-deployment ingestion rate cap with drop accounting, and run the free-space check on the write path.",
  close="A workload writing at line rate must not consume more than its budget, and the agent must keep running when the log volume is full.",
  history=[["22 November 2026", "Still open; the maintenance, free-space and writer code the finding rests on is untouched."]],
  sources=[["backend/lib/log/logmanager/maintenance.go", 17, 26], ["backend/lib/log/logmanager/maintenance.go", 116, 119], ["backend/lib/log/v2/writer.go", 38, 54]]),

f(id="RR-20", origin="new", severity="Medium", area="DNS / workload PKI", status="Source verified",
  title="Deployment names that collide under DNSLabel merge DNS endpoints and yield same-name certificates",
  cwe="CWE-706",
  impact="Names are unique on the raw string per node and space, but the DNS identity is the lossy DNSLabel: Api, api_x and api-x, or the same name on two nodes, collapse onto one label. Colliding services are merged rather than rejected, so a second deployment receives a share of the victim's traffic and, because its own DNS name is byte-identical, a legitimate issued-TLS certificate for the victim's exact name with no extra names at all.",
  trigger="Create permission in the victim's space.",
  evidence="Name validation requires non-emptiness only and uniqueness includes the node. DNSLabel lower-cases, maps underscores and drops other characters. The netproxy catalog appends endpoints to an existing service of the same label, and the DNS server answers with all of them.",
  validation="Traced in source at ef1f3508; not exercised.",
  fix="Enforce uniqueness of DNSLabel(name) per space across nodes at write time, and reject names that change under DNSLabel.",
  close="Creating api_x in a space that already has api-x must fail.",
  history=[["22 November 2026", "Still open. The DNS catalog now comes only from the published map, which emits one entry per deployment under the lossy label."]],
  sources=[["backend/lib/network/names.go", 10, 31], ["backend/app/primary/domain/deployments/validate_layers.go", 167, 177], ["backend/app/netproxy/netstate.go", 194, 220]]),

f(id="RR-21", origin="new", severity="Medium", area="Authorization / upgrade", status="Source verified; conditional",
  title="Operator-authored wildcard rules silently gained the host verbs",
  cwe="CWE-276",
  impact="An all-verbs-excluding selector matches any verb not on its list, and start-up rewrites only the two built-in templates. Any template, direct-rule grant or allow-mode global rule an operator wrote before the change with such a selector now grants use_host_mounts and use_host_network to its holders without anyone having decided that.",
  trigger="An existing cluster with at least one custom wildcard template. Whether any such template exists must be checked on each live cluster.",
  evidence="verbMatches returns true for an all_verbs_excluding selector unless the verb is listed; authz.Open upserts only the built-in templates (ids 1 and 2). No migration at any point added the host verbs to stored exclusion lists.",
  validation="Inference from the evaluator and the start-up code at ef1f3508; no live cluster was inspected.",
  fix="Add the two verbs to the exclusion list of every persisted all-verbs-excluding selector, and require new dangerous verbs to be opted into explicitly rather than matched by wildcard.",
  close="After upgrade, no template other than cluster_admin may match use_host_network.",
  history=[["22 November 2026", "Still open and still conditional. auth.md states that no custom-rule migration accompanies the host permissions. RR-27 is the same shape for a newer verb."],
           ["23 November 2026", "RR-27, cited in the note above, was closed on 23 November. The fix for RR-05 adds a third host permission, use_privileged_ports, and a custom rule written as all verbs except a list picks it up the same way. This finding is otherwise unchanged."]],
  sources=[["backend/app/primary/domain/authz/evaluate.go", 54, 62], ["backend/app/primary/domain/authz/authz.go", 69, 81]]),

f(id="RR-22", origin="new", severity="Medium", area="Build network", status="Source verified",
  title="Build containers can reach the node's private network",
  cwe="CWE-284",
  impact="The documented build policy is public egress only. The IPv4 deny list is loopback and link-local, plus the cluster prefix and peer underlays; RFC1918 and other LAN ranges fall through to the forward chain's accept. A hostile flake's build, which any deployment author can trigger, reaches databases, storage and management interfaces on the node's private network.",
  trigger="Create or update permission on a Nix deployment and a private network reachable from the node.",
  evidence="buildDenied4 lists 169.254.0.0/16 and 127.0.0.0/8 only; buildEgressRules adds the cluster prefix and underlays and then accepts. Build attachments are masqueraded out the default interface.",
  validation="Read at ef1f3508; not checked on a Linux node.",
  fix="Deny 10/8, 172.16/12, 192.168/16, non-cluster ULA and the node's own subnets by default, with an operator allow-list for legitimate private build inputs.",
  close="A build must be unable to connect to an RFC1918 address that is not explicitly allowed.",
  history=[["22 November 2026", "Still open; the filter rules are unchanged. Non-cluster ULA space is likewise not denied on IPv6."]],
  sources=[["backend/lib/network/filter.go", 37, 42], ["backend/lib/network/filter.go", 157, 194]]),

f(id="RR-23", origin="new", severity="Low", area="Enrollment / availability", status="Source verified",
  title="Unauthenticated enrollment creates permanent node rows, throttled only per source address",
  cwe="CWE-770",
  impact="A first hello inserts a node row and ending the request only flips its status; nothing deletes it. The enrollment listener has no client authentication, no cap on pending requests and no global limit, so anyone reaching :9444 from many addresses can mint keys and grow the node table and the write log without bound. The CSR requirement adds one keygen per row.",
  trigger="Network reachability of the enrollment port.",
  evidence="UpsertEnrollmentRequest creates a node on first sight; EndEnrollmentRequest sets ENROLLMENT_CANCELLED or EXPIRED and keeps the row. The only limit is PerIP at 0.2 requests per second with a burst of 5, keyed on the exact source address.",
  validation="Traced in source at ef1f3508.",
  fix="Cap the number of pending enrollments, add a global hello budget, key the limiter on a /64 for IPv6, and garbage-collect cancelled and expired rows after a grace period.",
  close="A hello flood must be throttled and must not leave permanent rows.",
  history=[["22 November 2026", "Still open, with a correction: the September text said there was no rate limit. A per-address limiter (one hello per five seconds, burst five) has been on the enrollment listener since July. Rows are still permanent, and each hello now also appends commits to a write log that is never compacted."]],
  sources=[["backend/app/primary/domain/nodes/enrollment.go", 49, 63], ["backend/app/primary/domain/nodes/enrollment.go", 171, 193], ["backend/app/primary/run.go", 131, 133]]),

f(id="RR-24", origin="new", severity="Medium", area="PKI lifecycle", status="Source verified",
  title="No revocation exists for cluster or workload certificates: 100-year CAs and 10-year leaves",
  cwe="CWE-299",
  impact="Both CAs are valid for a century and workload leaves for a decade, with no CRL, OCSP or serial denylist anywhere. OD-04 and OD-07 are now closed at the application layer, which is where containment lives: once a leaf under either CA is issued or stolen it stays cryptographically valid, and the only certificate-level remedy is re-bootstrapping the CA, which invalidates every node and workload certificate at once.",
  trigger="Any leaf compromise or mis-issuance.",
  evidence="caValidity is 100 years for both CAs, issuedtls.Validity is 10 years, and KeyUsageCRLSign is set on the CA templates but never used.",
  validation="Traced in source at ef1f3508.",
  fix="Shorten workload leaves to days with automatic reissue on rollover, introduce a serial denylist distributed with the netmap, and plan CA rotation with an overlap window.",
  close="Revoking one workload leaf must not require touching the CA.",
  history=[["22 November 2026", "Still open; lifetimes and the absence of any revocation list are unchanged."]],
  sources=[["backend/util/certu/sign.go", 55, 58], ["backend/lib/issuedtls/issuedtls.go", 10, 10]]),

f(id="RR-25", origin="new", severity="Low", area="Secret rotation", status="Source verified",
  title="Secret rotation misses ingress TLS certificate references",
  cwe="CWE-672",
  impact="Rotation scans only container env vars, while delete-blocking and the runtime input set also cover ingress HTTPS cert sources. Rotating a secret used as an ingress certificate leaves the route pinned to the old version silently, so a revoked key stays live.",
  trigger="Normal rotation of a certificate secret.",
  evidence="deploymentUsesReferences and replaceDeploymentReferences iterate Runtime.EnvVars only; runtimeinputs.SecretRefs includes CertSource.Secret.",
  validation="Traced in source at ef1f3508.",
  fix="Use runtimeinputs.SecretRefs for both the match and the rewrite.",
  close="Rotating an ingress certificate secret must update the route's secret version.",
  history=[["22 November 2026", "Still open. Delete and move protection were moved onto the shared collectors, with a comment noting the env-only scan missed ingress certificate secrets; rotation was not moved over. The rotation dialog's reference count has the same blind spot."]],
  sources=[["backend/app/primary/domain/values/references.go", 130, 156], ["backend/lib/engine/prepare/runtimeinputs/secrets.go", 252, 260]]),

f(id="RR-26", origin="new", severity="Low", area="Build ingest", status="Source verified; inference",
  title="The nix2container tar rewrite relies on containerd's unpack for path safety",
  cwe="CWE-22",
  impact="The layer tar builder applies a flake-controlled regex rewrite to entry destinations and splits on slashes without rejecting dot segments. The bytes become a layer blob that containerd 2.3.5 unpacks, so traversal safety rests on containerd's extraction protections rather than on this code.",
  trigger="A hostile flake with a rewrite rule, and a containerd unpack regression.",
  evidence="tarPath applies the flake-supplied regex rewrite to the destination and splitPath cleans the result and splits on slashes. Cleaning collapses dot segments inside an absolute path, but a rewrite that yields a relative path with leading .. survives and is emitted as entry names. Validation requires only that the source is a store path and that the regexes compile.",
  validation="Inference from reading tar.go at ef1f3508; no malicious layer was built.",
  fix="Reject rewritten destinations containing dot segments or absolute paths before writing the tar, and add a test that a hostile rewrite cannot produce an escaping entry.",
  close="A rewrite producing ../ must fail the build.",
  history=[["22 November 2026", "Still open; the package is unchanged and has no tests."]],
  sources=[["backend/lib/engine/prepare/nix2container/tar.go", 75, 104]]),

f(id="RR-28", origin="recheck", severity="High", area="Dependencies / availability", status="Fixed in 12f2d8c; not released",
  title="The release toolchain and HTTP modules carry denial-of-service advisories reachable on the public listeners",
  cwe="CWE-1395 / CWE-400",
  impact="The published v0.0.617 binary is built with Go 1.27.1 and golang.org/x/net v0.55.0. Advisories fixed in Go 1.27.2 to 1.27.4 and x/net v0.60.0 let an unauthenticated client exhaust memory through HTTP/2 Trailer headers, crash an HTTP/2 server through an HPACK encoder race, and burn CPU with repeated window updates. The affected servers are the Web UI, the cluster listener and the netproxy ingress that fronts every tenant's HTTPS traffic. The containerd daemon that release bundles, and its client library, are 2.3.5, one advisory behind (image-pull amplification through a crafted OCI index, fixed in 2.3.6), which a deployer can trigger by pointing a deployment at a registry they control.",
  trigger="Network reachability of :443 on the primary or of any ingress listener. For the containerd advisory, create or update permission on a deployment.",
  evidence="At ef1f3508 go.mod declared go 1.27.0 with no toolchain line and the release workflow asked setup-go for 1.27, so the patch level was whatever was current on the build day; go version on the downloaded v0.0.617 linux/amd64 asset reports go1.27.1. govulncheck reported 22 advisories with symbol-level traces on both targets at that commit, up from 3 in September, with traces into the netproxy HTTPS server, the generated mux and the cluster server. OD-10 compounds this: none of the listeners sets a header or handshake deadline. The excerpts below are commit 73f163c, which carries the fix.",
  validation="govulncheck v1.8.0 run on 22 November against the 11 November database for host and Linux/amd64 with Go 1.27.0; the release asset's embedded toolchain and module versions read with go version -m. No exploit was run; the ECH, CONNECT and MaxBytesReader advisories have preconditions that were not established for OpenDeploy's handlers. On 23 November the same scanner and database were run on the fix with Go 1.27.4 for host, Linux/amd64 and Linux/arm64 and found nothing, the 58 backend packages passed, and the four runtime checksums were compared with the upstream checksum files. The VM harness passed against the new runtime. The workflow change has not run in CI.",
  fix="Cut a release from 12f2d8c or later. Tell operators that every node restarts containerd once when it takes that release.",
  close="govulncheck must report no symbol-level advisory for either target, and the release binary's go version must be the current patch release.",
  history=[["23 November 2026", "Fixed in commit 12f2d8c, not released. go.mod now requires Go 1.27.4, so a build uses that patch release or a newer one. golang.org/x/net, x/text, grpc, containerd/v2, klauspost/compress, brotli, moby/sys/user and the S3 client are bumped. The bundled runtime pins move to containerd 2.3.7 and runc 1.5.3, with checksums that match the ones published with each release. The release workflow asks setup-go for the latest patch and runs govulncheck for the target architecture before the build. govulncheck now reports no advisory at symbol or module level for host, Linux/amd64 and Linux/arm64. The finding stays open because v0.0.617 is still the published release, and the second closure criterion needs a release binary. The VM harness passed on 23 November with the nodes running containerd 2.3.7 and runc 1.5.3."]],
  sources=[["backend/go.mod", 1, 3], [".github/workflows/build.yml", 40, 44], [".github/workflows/build.yml", 52, 58], ["backend/lib/runtimebin/runtimebin.go", 44, 69]],
  refs=[["GO-2026-6603", "https://pkg.go.dev/vuln/GO-2026-6603"], ["GO-2026-6617", "https://pkg.go.dev/vuln/GO-2026-6617"], ["GO-2026-6611", "https://pkg.go.dev/vuln/GO-2026-6611"], ["GO-2026-6597", "https://pkg.go.dev/vuln/GO-2026-6597"]]),

f(id="RR-29", origin="recheck", severity="Medium", area="Cluster protocol / availability", status="Reproduced against HEAD",
  title="One status report with an epoch timestamp from a worker makes the opening snapshot unencodable",
  cwe="CWE-20 / CWE-754",
  impact="A worker's status report is validated only for the presence of updated_at. A report whose timestamp is the Unix epoch is stored as clock 0, and 0 reads back as absent, so every later opening snapshot contains a status without its required field and fails to encode. Every user who can see that instance, which includes every administrator, loses the event stream and with it the Web UI, until the row is repaired outside the UI. Workloads keep running.",
  trigger="Root on one enrolled worker, and a scheduled instance on that node that has no status yet, which every new deployment version placed there provides. Present in v0.0.617.",
  evidence="DecodeTimestamp of an empty submessage yields a present time at the epoch. handleStatusWrite checks only that the instance belongs to the calling node. The clock is stored as UnixNano and nanosToClock maps 0 to not present, so the row read back for the snapshot fails the generated required-field check and EncodeChecked ends the stream; the non-stream route answers 500 the same way. An instance that already has a positive clock cannot be poisoned, and evicting the node writes a newer row.",
  validation="Reproduced on 22 November (TestRecheckEpochStatusClockBreaksTheOpeningSnapshot): the snapshot encodes before the report, the report passes request validation and commits, and the next opening snapshot fails with \"scheduled_instance_status.updated_at: is required\". The effect on the frontend was not run in a browser.",
  fix="Reject node-reported clocks that are zero, negative or far in the future in handleStatusWrite, store presence separately from the clock value, and make the snapshot drop and log an entity that fails validation instead of failing as a whole.",
  close="A status write with an epoch updated_at must be refused, and a test must show the opening snapshot still encodes afterwards.",
  history=[],
  sources=[["backend/app/primary/clusterhandler/session.go", 290, 299], ["backend/storage/primarydb/pq/clock.go", 9, 21], ["backend/app/primary/domain/scheduledinstances/status.go", 83, 96]]),

f(id="RR-30", origin="recheck", severity="Medium", area="Cluster protocol / availability", status="Source verified",
  title="A worker can grow the primary's write log without bound, and worker-driven writes panic the primary on a commit error",
  cwe="CWE-770 / CWE-248",
  impact="Every status report with a clock no older than the last one, and every hello, is one commit appended to a write log that is never compacted, fanned out to the publisher and every open browser stream. The status and hello strings have no length rules, so a single message can be close to the 16 MB frame limit. A worker that loops them fills the primary's disk, and its backups. The helpers on this path panic on any commit error from a goroutine with no recover, so the first failed commit takes the whole primary down, and it cannot restart cleanly while the disk is full.",
  trigger="Root on one enrolled worker. Present in v0.0.617.",
  evidence="handleStatusWrite and handleClusterHello commit on every frame with no deduplication, rate limit or size limit beyond MaxRequestBodySize. WriteReplicatedStatus, ReportNode and UpdateNodeObservedMeta panic on a commit error, and the session reads frames on a bare goroutine. No statement deletes from write_event_mutations.",
  validation="Traced in source at ef1f3508. No input was found that makes a commit fail deterministically, so the crash is tied to disk-full or busy conditions; nothing was executed.",
  fix="Add length rules to the status and hello strings in the contract, drop a status that equals the stored row apart from its clock, rate-limit frames per session, and return or recover commit errors on worker-driven paths so only that session closes. Longer term, compact observed-status history.",
  close="Oversized or high-rate status and hello frames from one session must be rejected or coalesced, and a commit error while handling a worker frame must close only that session.",
  history=[],
  sources=[["backend/app/primary/clusterhandler/session.go", 228, 260], ["backend/app/primary/domain/scheduledinstances/status.go", 70, 80], ["backend/app/primary/clusterhandler/session.go", 126, 135]]),

f(id="RR-31", origin="recheck", severity="Medium", area="Authentication / availability", status="Source verified",
  title="Password change verifies Argon2 inside the global write lock, outside the credential rate limits",
  cwe="CWE-667 / CWE-307",
  impact="The self-service password route verifies the current password inside the commit callback, so each attempt holds the store's write mutex and an open transaction for one 64 MiB Argon2 computation. The route is not under the credential limiter, only the general 40 requests per second per address. Any signed-in user, with no grants at all, can queue attempts faster than they are served and stall every other write: sign-ins, deployment changes, node status reports and stream openings. The same route answers a wrong current password with a distinct error, so a stolen session token can test passwords for the account far faster than the login route allows.",
  trigger="Any human session on an account that has a password; a user can set one first. Applies to the unreleased bckup-1 branch; the route does not exist in v0.0.617.",
  evidence="PostV1AccountPassword calls authu.VerifyPassword inside the function passed to users.Update, which runs as the mutate step of state.Commit with the mutex held. Opening a stream snapshot takes the same mutex. The prefix limiters in run.go cover /v1/auth routes only.",
  validation="Lock scope, limiter coverage and the distinct error were read at ef1f3508. Hash duration and the resulting queue growth were not measured, so the availability effect is unquantified.",
  fix="Verify the current password before Commit, then re-read the stored hash inside the commit and abort if it changed. Put /v1/account/password under the same limiter as password login, and under the semaphore OD-09 recommends.",
  close="A burst of wrong-current requests must not delay an unrelated commit, and must be throttled like login attempts.",
  history=[],
  sources=[["backend/app/primary/webuihandler/account.go", 79, 96], ["backend/storage/primarydb/state/commit.go", 20, 34], ["backend/app/primary/run.go", 140, 150]]),

f(id="RR-32", origin="recheck", severity="Medium", area="Sessions", status="Source verified",
  title="An open event stream outlives its session's revocation and expiry, including the ten-minute root session",
  cwe="CWE-613",
  impact="A session is validated once, when the stream request arrives. Revoking the session, or letting it expire, stops new requests with that token, but a stream that is already open keeps delivering every commit the user's grants allow: deployment specs, config values, secret metadata, nodes and grants. For a root session the stream keeps delivering the user roster and every grant past the ten minutes that are meant to bound it. The stream ends only when the client disconnects or the primary restarts, and the listeners set no write or idle timeout (OD-10).",
  trigger="A token that was valid when the stream was opened: a stolen user or agent token, or a root session someone left open.",
  evidence="VerifyAuth resolves the session at request start and records its expiry on the context, but the stream loop selects only on client disconnect, updates, side channels and a five-second heartbeat. Grant changes do reset the stream; the session row is never re-checked and no timer is armed at the expiry.",
  validation="Read at ef1f3508; the same loop is in v0.0.617 for agent sessions. Not executed.",
  fix="Arm a timer at the session's expiry, and close the stream when a mutation revokes the connection's own user or agent session.",
  close="Revoking a session must close its open streams within one commit, and no stream may outlive its session's expiry.",
  history=[],
  sources=[["backend/app/primary/webuihandler/state_stream.go", 167, 190], ["backend/app/primary/webuihandler/auth.go", 161, 177]]),

f(id="RR-33", origin="recheck", severity="Medium", area="Assets / integrity", status="Source verified",
  title="Asset content is served and installed without checking it against the recorded sha256",
  cwe="CWE-345 / CWE-494",
  impact="Since asset content moved out of the database, the primary streams an asset from the large-asset root or from S3 by storage key and the worker writes whatever arrives into its cache. The sha256 recorded in the write log is not checked on either side, and the worker has nothing to check against because the reference carries no digest. Anyone who can overwrite the object in the bucket, or the file on the primary, substitutes the content of files and executables mounted into every deployment that uses the asset, and the substituted copy stays in each worker's cache for that version.",
  trigger="Write access to the asset bucket (by default the backup bucket) or to the large-asset root on the primary. No database change or restore is needed, which distinguishes this from RR-14.",
  evidence="OpenAsset opens the local file or the S3 object and returns the database size. GetV1ClusterAsset copies the body to the worker. EnsureAssetsReady trusts an existing cache file by name and otherwise copies the stream to a temporary file and renames it. The reconciler's S3-to-local copy does verify size and sha256, so the check exists but is not on the serving path.",
  validation="Traced in source at ef1f3508; no tampered object was served. S3 credentials stay on the primary.",
  fix="Hash while streaming in OpenAsset and fail the transfer on a mismatch, send the sha256 to the worker in the projection or a header and verify before the rename, and verify cached files at least once per agent start.",
  close="A worker must refuse to install an asset whose bytes do not match the sha256 recorded for that version.",
  history=[],
  sources=[["backend/app/primary/domain/assets/store.go", 267, 295], ["backend/app/primary/clusterhandler/handler.go", 194, 205], ["backend/lib/engine/prepare/runtimeinputs/assets.go", 36, 52]]),

f(id="RR-34", origin="recheck", severity="Low", area="Cross-space disclosure", status="Source verified",
  title="Write-time validation discloses other spaces' names and probes their certificate secrets",
  cwe="CWE-200 / CWE-209",
  impact="A caller who may create or update a deployment in one space can submit references to value ids in any other space and read the refusal: it names the secret, config or asset and its space. For an ingress certificate reference the validator decrypts the referenced secret before any space check and reports whether it holds a PEM pair, whether it covers a hostname the caller chose, and when it expires. Separately, creating a network policy answers \"redundant\" before either access check, which maps deployment ids to spaces for a caller with no grants at all. The same class as the name leaks in RR-03 and RR-15, through different sinks.",
  trigger="Create or update on a deployment in any one space, agent sessions included; for the network-policy case, any signed-in session.",
  evidence="validateCertSecret reveals the secret by reference in the pre-lock validation and returns distinct messages for an unreadable value, a non-PEM value, a hostname mismatch and an expired certificate; system-space secrets are excluded from that path. validateRefSpaces formats the referenced entity's key and space into DisplayErr. validateNetworkPolicyContent compares the two peers' spaces and returns RedundantErr before calling requireEntityAccess.",
  validation="Messages and call order read at ef1f3508; not executed. The network-policy ordering predates the rewrite.",
  fix="Check the reference's space before touching the value, return the same message for an entity the caller cannot view as for an unknown id, and run the access checks before the same-space comparison.",
  close="A reference to an entity the caller cannot view must read the same as an unknown id on every write route.",
  history=[],
  sources=[["backend/app/primary/domain/deployments/validate.go", 383, 402], ["backend/app/primary/domain/deployments/validate_refs.go", 18, 35], ["backend/app/primary/webuihandler/network_policies.go", 57, 77]]),

f(id="RR-35", origin="recheck", severity="Low", area="Agent sessions", status="Source verified",
  title="An agent's event stream carries its owner's other agent-session rows, including the pickup secret",
  cwe="CWE-200",
  impact="Agent-session rows are filtered by owner only, so a delegated connection receives every agent-session row of the user it acts for. The row carries the session id, which is the secret the unauthenticated pickup route is keyed on. An agent watching the stream can collect the token of the next request its owner approves before the intended agent does, and so hold a fresh six-hour token that survives the revocation of its own session. The authority gained is the same delegated authority it already had, for longer.",
  trigger="An approved agent token, and the owner approving another agent request while it is connected.",
  evidence="The visibility rule for agent sessions compares the row's user id with the connection's and has no exclusion for delegated connections. The stream entity includes SessionID, which the handler describes as the pickup secret. Listing agent sessions is human-only and a delegated revoke is limited to its own session, so the stream is the only place an agent sees its siblings.",
  validation="Read at ef1f3508; the filter predates the rewrite. Not executed.",
  fix="Hide agent-session and user-session rows from delegated connections, or strip the session id from rows that have not been collected.",
  close="A delegated stream must carry no session row other than, at most, its own.",
  history=[],
  sources=[["backend/app/primary/webuihandler/visibility.go", 306, 312], ["backend/storage/primarydb/pq/agent_sessions.go", 44, 50], ["backend/app/primary/webuihandler/agent_sessions.go", 138, 140]]),

f(id="RR-36", origin="recheck", severity="Low", area="Cluster protocol", status="Source verified",
  title="A node keeps a retired instance's entitlements for as long as it withholds the final status",
  cwe="CWE-672",
  impact="A node may fetch secrets, configs, assets, GitHub credentials and issued TLS for every instance of its own that is not finalized, and an instance is finalized only when the node itself reports it stopped. A compromised node that never reports the final status after a deployment is stopped or moved away keeps minting certificates for that deployment's identity and keeps fetching the current GitHub token and renewed ACME bundles for its hostnames, until an administrator evicts the node.",
  trigger="Root on one enrolled worker that has hosted the deployment.",
  evidence="finalizeStopped moves an instance from TERMINATE to FINALIZED only when the runner status the node reported is STOPPED or NO_DEPLOYMENT; there is no deadline. The entitlement set is every instance whose state is not FINALIZED. Eviction finalizes the node's instances.",
  validation="Traced in the scheduler and the cluster handler at ef1f3508. Whether the UI makes a stuck terminating instance obvious was not checked.",
  fix="Finalize a terminating instance after a deadline whatever the node reports, or key entitlement on the instance being wanted plus a short grace period.",
  close="An instance in TERMINATE must stop granting cluster-route access within a bounded time.",
  history=[],
  sources=[["backend/app/primary/scheduler/scheduler.go", 322, 335], ["backend/storage/primarydb/pq/scheduled_instances.go", 199, 201]]),

f(id="RR-37", origin="recheck", severity="Low", area="Authentication / upgrade", status="Source verified",
  title="An install that had password login off accepts passwords after the upgrade",
  cwe="CWE-1188",
  impact="The old setting auth.password_login_enabled is accepted and ignored, and the new auth.require_passkey defaults to off when it is absent from stored settings. An install that ran passkey-only therefore starts accepting per-user password sign-in on the public listener as soon as any account has a password, and any session on a passwordless account can set one without re-authentication (RR-10).",
  trigger="An upgrade of an install that ran with password login off, followed by a user, or a holder of that user's token, setting a password. Applies to the unreleased bckup-1 branch.",
  evidence="FillClusterSettingDefaults fills require_passkey with false; nothing maps the old field to the new one. Password login is refused only when require_passkey is on. upgrade_log.md has no entry for the change.",
  validation="Read at ef1f3508; no upgrade was run.",
  fix="At the first start after the upgrade, set require_passkey when the stored password_login_enabled was false and at least one passkey exists, or call the change out in the upgrade log.",
  close="An install that had password login off must still refuse password sign-in after the upgrade until an administrator opts in.",
  history=[],
  sources=[["backend/apigen/model_ext.go", 426, 443], ["backend/app/primary/webuihandler/password.go", 72, 75]]),
]


CLOSED = [
  dict(id="RR-05 (part)", prior="High", title="Port forwards can claim reserved and co-tenant host ports",
       how="Fixed in commit fa23e93 on 23 November; not released. A save is now refused when another deployment on the node forwards the same protocol and port, with UDP checked for the first time, and when the port belongs to the platform: the Web UI, cluster and enrollment listeners on the primary and the WireGuard port on every node. A forward on a port below 1024, or a TLS passthrough route on one other than 443, needs the new use_privileged_ports permission, which cluster admins hold and space admins and agent sessions do not; it is checked on every update like the other host permissions. A forward's DNAT rules now exclude loopback. A closure check shows a second TCP or UDP forward and a forward on the WireGuard port rejected at write time and a space admin denied port 22 (TestRecheckPortForwardClaimsRejectedAtWriteTime); unit tests cover the evaluator, the handler on every update kind and the settings change. One statement of the finding was wrong: a kernel test on Linux 6.12 shows a forward did not capture loopback traffic, it made the host's own service on that port time out on 127.0.0.1 and ::1; with the exclusion the service answers (TestForwardLeavesHostLoopbackAlone, run in a container). The VM harness passed with the new rules on the forwards it creates. Two forwards that already share a port keep running and neither can be saved until one moves. Still open as RR-05 at Medium: a port of 1024 or above that a host service uses.",
       commit="73f163c6671d498cb7038375bcd8a49db93ffe8b",
       sources=[["backend/lib/ingressplan/ingressplan.go", 239], ["backend/app/primary/domain/deployments/ingress_plan.go", 15], ["backend/app/primary/webuihandler/deployments.go", 122], ["backend/lib/network/nft_linux.go", 578], ["backend/app/primary/webuihandler/port_forward_claims_test.go", 22], ["backend/lib/netaudit/kernel_linux_test.go", 137]]),
  dict(id="RR-27", prior="High", title="user:update alone issues a sign-in link for any account, including a cluster admin",
       how="Fixed in commit ca3ff94 on 23 November. The route exists only on the unreleased branch, so no release carried the defect. PostV1UsersLink now requires create on user and on access, the gate user creation already had and the one auth.md documents. The 22 November reproduction no longer passes: the user holding only user:update is refused. A closure check gives a user every verb on the user type and no access management and finds it refused a link for a cluster admin, while an admin can still issue a link that redeems (TestRecheckSignInLinkRefusedWithoutAccessCreate). The project's own TestLinkIssueNeedsAccessCreate covers an admin target and a plain one. The rule explainer now lists create for the user type and says it also needs create on access, and the plan document's endpoint table matches. Two things were left as they are: the check is not target-aware, so issuing links cannot be delegated without access management, and user:update is now checked by no handler.",
       commit="73f163c6671d498cb7038375bcd8a49db93ffe8b",
       sources=[["backend/app/primary/webuihandler/enrol.go", 121], ["backend/app/primary/webuihandler/enrol_test.go", 132], ["frontend/src/lib/authzExplain.js", 186], ["docs/future-work/user-enrolment-and-passwords.md", 157]]),
  dict(id="RR-13", prior="Medium", title="Space ids are reused after delete and nothing is cleaned up",
       how="Closed in v0.0.617 by f22f158 and 87ae82c, confirmed on 22 November. Ids for every entity type now come from a per-type counter that only moves forward and is rebuilt from the never-compacted write log, so deleting the highest space no longer frees its id. DeleteSpace refuses, under the write lock, while the space still has a deployment, secret, config, asset, folder or network policy, or is named by an access grant, a grant template or a global rule, and the refusal says what stands in the way. A closure check deletes the highest space and gets a new id for the next one, and is refused the delete of a space holding a secret or named by a grant (TestRecheckSpaceIDNotReusedAndDeleteRefusedWhileReferenced); the project's own TestSpaceDeleteIsRefusedWhileInUse covers each kind. Not verified: an install that deleted a space before the v0.0.616 conversion, whose conversion code is no longer in the tree.",
       commit="ef1f3508acdb7478f13fa695e7f02a3de8e4046f",
       sources=[["backend/storage/primarydb/pq/materialise.go", 62], ["backend/app/primary/domain/nodes/spaces.go", 162], ["backend/app/primary/domain/nodes/spaces.go", 102], ["backend/app/primary/domain/authz/space_refs.go", 21]]),
  dict(id="OD-12 (part)", prior="Medium", title="Passkey login updates append duplicate credentials and retain stale state",
       how="Closed in v0.0.614 by 80b8fbd, confirmed on 22 November. The shared save callback replaces the credential with the same id in place and stamps it as used, so the record no longer grows and the verifier compares against the latest counter. A closure check saves one credential twice through the service callback and finds one row with the second counter (TestRecheckPasskeySaveReplacesByCredentialID). The clone warning is still never acted on; that half stays open as OD-12 at Low.",
       commit="ef1f3508acdb7478f13fa695e7f02a3de8e4046f",
       sources=[["backend/app/primary/domain/users/users.go", 174], ["backend/app/primary/webuihandler/passkey.go", 60]]),
  dict(id="OD-07", prior="High", title="A stolen worker key can renew its access without an effective revocation boundary",
       how="Closed after the review by 60d73bc (v0.0.609) on 15 September. Nodes can now be evicted: the node moves to EVICTED in one commit, its placements are finalized, its system deployments are deleted and the scheduler never places on it again. Every cluster endpoint, including certificate renewal, resolves the client certificate's CN against member statuses only, so an evicted node's still-valid certificate is refused with 403, a reconnect is refused with node_evicted (410) and a live session receives a final evicted frame. The identifier is refused at enrollment forever; a reinstall is the only way back. Renewal still re-signs the presented key and there is no PKI-level serial denylist: on 15 September the project recorded the member-status check at the handler layer as the accepted revocation boundary for cluster certificates. The certificate-lifetime half of the problem remains open as RR-24. Unit tests cover the refusal without force, forced finalization, permanent re-enrollment refusal, the 403 on cluster endpoints and the session frame.",
       commit="60d73bcb152cf52a4650b394d9ff505dc71f63cc",
       sources=[["backend/app/primary/domain/nodes/evict.go", 81], ["backend/app/primary/clusterhandler/handler.go", 413], ["backend/app/primary/clusterhandler/handler.go", 439], ["backend/app/primary/domain/nodes/enrollment.go", 33], ["backend/app/secondary/eviction.go", 32]]),
  dict(id="OD-04", prior="High", title="Workload certificates can carry another space's names",
       how="Closed after the review by 23ae086 on 13 September. Extra names are now checked against the deployment's space at create, update and space move, and again in the issuer: a .internal name must lie in the deployment's own space-<id>.internal zone and a cluster-prefix address must be the deployment's own; external names are untouched. The audit's issuer reproduction no longer passes. Its deployments reproduction still passes because it calls the syntax-only mount validator, which has no space context; the corrected check through the create handler passes (od-04-closure-results.txt). Unit tests cover the helper, the validator, the issuer and the handler.",
       commit="23ae0864b0e350f8ae91a50c25dd149464c6444e",
       sources=[["backend/lib/network/names.go", 42], ["backend/app/primary/domain/deployments/validate.go", 757], ["backend/app/primary/domain/deployments/validate_layers.go", 128], ["backend/app/primary/domain/pki/issuer.go", 49]]),
  dict(id="OD-01", prior="Critical", title="Nix image exporters execute with control-plane privileges",
       how="b6ce56b moved Nix builds into a containerd container: default seccomp and capabilities, egress-only network, per-repository store, memory/CPU/pids limits, no agent environment. The host exec of the flake output is gone; layers are digest-verified on ingest.",
       commit="2ea3af1e8f141b0fff85012d1ed766af6c35b16f",
       sources=[["backend/lib/engine/prepare/nixstore/build.go", 69], ["backend/lib/engine/prepare/nix2container/ingest.go", 153]]),
  dict(id="OD-02 (part)", prior="Critical", title="Host-mount denylist bypassed with parent paths; space_admin could mount host paths",
       how="The denylist now rejects parents of protected roots and /. Custom host mounts require use_host_mounts, held by cluster_admin only and excluded from agents. The audit's two mount reproductions no longer pass. The lexical symlink case remains open as OD-02 at Low.",
       commit="2ea3af1e8f141b0fff85012d1ed766af6c35b16f",
       sources=[["backend/app/primary/domain/deployments/validate.go", 910], ["backend/app/primary/domain/authz/builtin.go", 108], ["backend/app/primary/webuihandler/deployments.go", 44]]),
  dict(id="OD-03", prior="High", title="The bundled container runtime has published escape and DoS vulnerabilities",
       how="Pinned containerd 2.3.5 and runc 1.5.1, the newest stable releases on the review date; the agent reconciles installed binaries against the pin at every start and never downgrades. The September containerd advisories are fixed in 2.3.5 or confined to the CRI plugin, which is not used.",
       commit="2ea3af1e8f141b0fff85012d1ed766af6c35b16f",
       sources=[["backend/lib/runtimebin/runtimebin.go", 46], ["backend/lib/runtimebin/runtimebin.go", 60]]),
  dict(id="OD-08", prior="High", title="Netproxy uses an HTTP/2 transport with a known infinite-loop vulnerability",
       how="golang.org/x/net moved from v0.52.0 to v0.55.0; GO-2026-4918 was fixed in v0.53.0 and no longer appears in govulncheck for either target.",
       commit="2ea3af1e8f141b0fff85012d1ed766af6c35b16f",
       sources=[["backend/go.mod", 28]]),
  dict(id="12 Sep", prior="High", title="Unauthenticated enrollment hello rewrites a member node's identity",
       how="Hellos for member identifiers are rejected inside the commit transaction, and the identifier is now the SHA-256 of the CSR's public key, verified on every hello, so only the key holder can act on an identifier. X-Forwarded-For is no longer trusted.",
       commit="2ea3af1e8f141b0fff85012d1ed766af6c35b16f",
       sources=[["backend/app/primary/domain/nodes/enrollment.go", 30], ["backend/util/certu/sign.go", 395]]),
  dict(id="12 Sep", prior="High", title="Host networking has no admin gate",
       how="use_host_network is enforced on create, v2 update (including the saved spec) and space moves; only cluster_admin holds it. The policy-bypass half stays open as RR-04 at Medium.",
       commit="2ea3af1e8f141b0fff85012d1ed766af6c35b16f",
       sources=[["backend/app/primary/webuihandler/deployments.go", 100], ["backend/app/primary/domain/authz/builtin.go", 30]]),
  dict(id="12 Sep", prior="Low", title="The Nix build and exporter inherit the full service environment",
       how="The build container's environment is constructed explicitly (TMPDIR, HOME and the CA bundle variables); no host environment, token or credential is forwarded, and the checkout is read-only with .git masked.",
       commit="2ea3af1e8f141b0fff85012d1ed766af6c35b16f",
       sources=[["backend/lib/engine/prepare/nixstore/build.go", 88]]),
]

ACCEPTED = [
  dict(id="OD-05", prior="High", title="Agent secret restrictions can be bypassed through controlled workloads",
       position="AP-1 / AP-2",
       why="The behaviour is present and reproduced (corrected test): a delegated session denied reveal still binds a secret into a workload it controls. The project records this as documented authority: secret : reveal bounds the direct path only, and deployment create or update in a space is a second, intended path to every secret bindable from that space. The builtin agent defaults withhold reveal and view_logs as a guard rail against accidental disclosure, not as an isolation boundary. Operators who need a value kept from an agent must scope its deployment permissions away from the secret's space. Under security-severity.md this is Informational. The positions were written into docs/engineering/auth.md on 13 September, after the reviewed commit, so the pinned source links below show the code paths only.",
       sources=[["backend/app/primary/domain/deployments/validate_refs.go", 34], ["backend/app/primary/domain/authz/builtin.go", 37]]),
]


# ================================================================ 29 November 2026 re-check
# Every open finding was read again at v0.0.633. `note` becomes the dated
# history entry; the other keys replace the finding's fields.
RECHECK_COMMIT = "5738fcdc7b3ef48274da8a76b3fd348343aafe83"
RECHECK_TAG = "v0.0.633"
RECHECK_DATE = "29 November 2026"
PREVIOUS_RECHECK_COMMIT = "ef1f3508acdb7478f13fa695e7f02a3de8e4046f"
FIX_COMMIT = "73f163c6671d498cb7038375bcd8a49db93ffe8b"
CLOSED_IDS = {"RR-28"}

UPDATES = {
"OD-02": dict(
  note="Still open. The validator and the runner are unchanged, and the check that passes a symlink into /var/lib/opendeploy was rerun and still reproduces. The agent runs as root since v0.0.620; containerd made the bind mount as root before and after, so the reach is the same.",
  validation="Reproduced at the validator at v0.0.633 on 29 November (TestRecheckMountParentRejectedSymlinkAccepted, TestRecheckSpaceAdminHostMountDenied). No mount was executed."),

"OD-06": dict(
  note="Still open; the handler body is the same. Two things changed around it. The agent runs as root since v0.0.620, so any escape from a workload to the host reaches the agent's memory, where the token is cached. Node access policies (v0.0.625) let an administrator narrow which nodes may run a space, and so which nodes become eligible; the default policy allows every node every space.",
  trigger="Root on a worker, which any workload escape to the host now gives, since the agent runs as root. Eligibility needs only one scheduled instance that uses GitHub, including one the node is withholding the final status for (RR-36).",
  evidence="GetV1ClusterGithubCredentials returns the raw token after a coarse usesGithub check, which any scheduled Nix image build or ghcr.io remote image satisfies. The worker caches it in memory. Host-side git runs as root with HOME set to the Git cache directory and receives the token as a github.com-scoped extraHeader through GIT_CONFIG variables, so it never reaches .git/config or argv, and the build container's env is TMPDIR, HOME and the CA bundle only.",
  validation="Read at v0.0.633. The containerized build and its egress rules are unchanged since 16 September.",
  sources=[["backend/app/primary/clusterhandler/handler.go", 162, 175], ["backend/app/primary/clusterhandler/handler.go", 277, 289], ["backend/lib/repo/git/gitmanager.go", 109, 131], ["backend/lib/engine/prepare/nixstore/build.go", 88, 92]]),

"OD-09": dict(
  note="Still open. Per-user password login shipped in v0.0.619, so two unauthenticated routes hash on demand in every release since.",
  validation="Read at v0.0.633. Load impact was not measured. RR-31 covers the authenticated hashing route that sits outside these limits.",
  sources=[["backend/app/primary/run.go", 140, 156], ["backend/lib/middleware/ratelimit/ratelimit.go", 67, 83], ["backend/app/primary/webuihandler/auth.go", 44, 67], ["backend/app/primary/webuihandler/password.go", 72, 97]]),

"OD-10": dict(
  note="Still open on all four listeners; the server literals have no diff. The toolchain advisories that made this more pressing on 22 November are fixed in the release (RR-28, closed).",
  validation="Read at v0.0.633; no runtime probe was run.",
  sources=[["backend/app/primary/clusterserver/server.go", 42, 52], ["backend/app/primary/clusterserver/server.go", 84, 89], ["backend/app/primary/webui/server.go", 266, 286], ["backend/app/netproxy/ingress.go", 267, 281]]),

"OD-11": dict(
  note="Still open. Both loopback reproductions were rerun unchanged at v0.0.633 and pass; the package has no diff.",
  validation="Both audit reproductions pass against v0.0.633 on loopback. The repo-validate route returns a generic message for images, so that entry point is a blind request; the deployment versions route returns the error text."),

"OD-12": dict(
  note="Still open. CloneWarning is still referenced nowhere in the backend and go-webauthn is still v0.16.3. The closure of the duplicate-row half holds; its check was rerun.",
  validation="Closure of the duplicate-row half executed again on 29 November (TestRecheckPasskeySaveReplacesByCredentialID); the clone-warning half was traced in source and in go-webauthn v0.16.3."),

"OD-13": dict(
  note="Still open and unchanged: 20 advisories on 29 November, the same set as a week earlier. pnpm-lock.yaml has no commit since the last re-check; package.json gained a pnpm version pin and test entries only.",
  validation="pnpm audit and pnpm audit --prod were rerun read-only on 29 November; the inventory is preserved in the evidence directory."),

"RR-01": dict(
  note="Still open; the workload spec still sets no Resources and the contract has no resource fields. One addition, read from the unit files and not observed: the agent's root unit (v0.0.620) sets no memory or task limit and no OOM score adjustment, while the containerd unit has OOMScoreAdjust=-999, so under memory pressure the agent is a likelier victim than containerd.",
  validation="Read at v0.0.633. The resource wiring added for builds applies only when Resources is non-nil."),

"RR-02": dict(
  note="Still open; the containerd client code has no diff. The pinned containerd module is now v2.3.7 and CAP_NET_RAW is still in its default capability list. The same default set lets a workload change owners, set the setuid bit and create device nodes, which matters for RR-16.",
  validation="Read at v0.0.633. CAP_NET_RAW was confirmed in the default capability list of the pinned containerd v2.3.7 module source, not on a running container."),

"RR-03": dict(
  note="Still open and unchanged. One new consequence: since v0.0.621 a deployment cannot be deleted while another deployment mounts its volume. The mount needs no permission on the source, so a caller with create in any space can pin a same-node deployment of the global space against deletion, and the refusal names the mounting deployments (RR-15).",
  validation="Read at v0.0.633. The exempted space is the global space (1); the system space is 0. The other refusals in the same function act as existence, node and volume oracles by deployment id."),

"RR-04": dict(
  note="Still open; the permission gate holds and the filter rules have no diff.",
  validation="Gate tests pass at v0.0.633. Policy behaviour was traced in source; no Linux enforcement test was run.",
  sources=[["backend/app/primary/webuihandler/deployments.go", 100, 121], ["backend/lib/network/filter.go", 141, 155]]),

"RR-05": dict(
  status="Narrowed; fix released in v0.0.619",
  note="The fix of 23 November is released: it is in every release from v0.0.619, and the closure check passes at v0.0.633. The residual is unchanged: the reservation list still comes from the cluster settings and the WireGuard port only.",
  validation="Read at v0.0.633. The closed part is covered by unit tests, a closure check rerun on 29 November, a kernel test run in a Linux container on 23 November and a passing run of the VM harness that day; the residual was not executed.",
  sources=[["backend/app/primary/domain/deployments/ingress_plan.go", 15, 21], ["backend/app/primary/webuihandler/deployments.go", 132, 153], ["backend/lib/ingressplan/ingressplan.go", 243, 275]]),

"RR-06": dict(
  note="Still open; https.go has no diff. Two deployments can still share one hostname under different path prefixes on a node. Across spaces, an administrator can now prevent that with a domain policy that allows the hostname to one space (v0.0.622); the default policy allows it. Two deployments of one space can always share.",
  trigger="An HTTPS ingress hostname shared by two path prefixes owned by different deployments on the same node, with the same certificate source, and an upstream that normalises paths. Across spaces this also needs the domain policies to allow both spaces the hostname, which the default policy does.",
  validation="Read at v0.0.633. No fuzzing of encoded or dot-segment paths was run.",
  sources=[["backend/app/netproxy/https.go", 73, 80], ["backend/app/netproxy/https.go", 172, 188], ["backend/app/netproxy/https.go", 230, 246], ["backend/lib/ingressplan/ingressplan.go", 409, 423]]),

"RR-07": dict(
  note="Still open; ReportNode, the node table and the publisher are unchanged at v0.0.633. Which spaces a node's map covers now follows the node access policies instead of the per-node list; under the default policy every node may run every space, so the prerequisite is as before.",
  validation="Source traced end to end at v0.0.633; the peer-collapse step rests on WireGuard's documented per-key peer identity and was not executed in the VM harness.",
  sources=[["backend/app/primary/domain/nodes/nodes.go", 168, 185], ["backend/app/primary/domain/nodes/nodes.go", 186, 207], ["backend/app/primary/nodepublisher/render.go", 72, 79], ["backend/storage/primarydb/pq/sql/schema_nodes.sql", 4, 19]]),

"RR-08": dict(
  note="Still open; the handlers and the contract have no diff. auth.md still gives the request-start limit as 3 per 10 minutes.",
  validation="Read at v0.0.633."),

"RR-09": dict(
  note="Still open; nothing reissues the leaf. The date is one year after each cluster's bootstrap, and no live cluster's leaf was inspected.",
  validation="Traced in source at v0.0.633. No test advances the clock."),

"RR-10": dict(
  note="Still open; both closure conditions fail. The password work is released (v0.0.619): changing or clearing an existing account password needs the current one, while setting a first password and deleting a passkey do not.",
  validation="Read at v0.0.633. RR-31 covers the password-change route, which also acts as an unthrottled oracle for the current password."),

"RR-11": dict(
  note="Still open at High, and narrowed in two ways. Since v0.0.621 a hostname collides on a node and port whatever the listen addresses, and the proxy no longer pools backends across deployments. Since v0.0.622 space domain policies let an administrator say which space may publish which hostname, checked under the write lock on create, on every update and on a space move. The default policy, seeded on new and upgraded clusters, allows every space every hostname, so an install that has written no policy behaves as before. Where a policy gives a hostname to one space, another space can no longer claim a route for it. The policies do not cover the second path to the key: the bundle is still a global-space secret with an unreserved name that a deployment in any space can bind. Under security-severity.md a control that is off by default does not lower the rating.",
  impact="ACME issuance sweeps every deployment's HTTPS routes and stores certificates under a global hostname key. A node then receives the private key for any hostname its scheduled routes name. A deployment in space X that declares a route for space Y's hostname, on another node or under another path prefix, has Y's key delivered to its node, whose proxy then serves Y's hostname for X's deployment. X can also bind the bundle as an ordinary secret and read the key in its workload.",
  trigger="Create or update permission in any space, and a hostname another space already uses. Under the default domain policy any space may claim it; a claim collides only with the same hostname on the same node and port, and for HTTPS the same path prefix. Binding the bundle as a secret needs no route at all.",
  evidence="acmeHostnames sweeps every deployment's HTTPS routes with no space or policy filter. The bundle is stored as the global-space secret acme.cert.<hostname>; that name is not reserved, so a deployment in any space can bind it as an ordinary secret. addIngressCertRefs grants the secret to a node by hostname match on its scheduled routes. resolveClaim compares hostname, kind and prefix on the same node and port and has no space field, so another node or another prefix never conflicts. validateIngressDomains checks the deployment's space against the domain policies, and the seeded default allows everything.",
  validation="Read at v0.0.633; the key-delivery path was traced across the functions and not exercised end to end. The project's tests cover the new collision rule and the policy check (ingressplan_test.go, space_domain_policies_test.go).",
  fix="Reserve the acme.cert. name prefix so the bundle cannot be bound as an ordinary secret, and deliver it only for routes of a space the domain policies allow the hostname. Make ownership the default: record the owning space on first claim, or seed no allow-everything policy on new clusters. Key ACME secrets by space and hostname.",
  close="Under the default configuration, a second space claiming an existing hostname must be rejected at write time, and must never receive the key, as a route certificate or as a bound secret.",
  sources=[["backend/lib/ingressplan/ingressplan.go", 400, 423], ["backend/lib/domainpolicy/domainpolicy.go", 169, 183], ["backend/app/primary/domain/deployments/ingress_domains.go", 17, 44], ["backend/app/primary/domain/acmeissue/acmeissue.go", 105, 126], ["backend/app/primary/clusterhandler/handler.go", 240, 258]]),

"RR-12": dict(
  note="Still open. One thing changed around it: host-side git runs as root since v0.0.620, with HOME set to the Git cache directory. File reach did not grow, because the old unit already gave git the capabilities to read any path. What moved is the SSH identity, now root's keys and known_hosts under /root/.ssh (the upgrade log tells operators to move deploy keys there), and git's ownership check, which now accepts a repository owned by root, including one a root workload writes into its own volume. On a node whose /root/.ssh holds a key for repositories that deployers should not read, this finding is High.",
  impact="Anyone who can create a deployment gets outbound HTTP and SSH from the primary and a filesystem-existence oracle: an existing local path is passed to git and fails with \"not a git repository\", a missing one fails with a parse error, and a local git repository is cloned and built. Git runs on the host as root with root's SSH identity: validation on the primary is an ls-remote or a fetch into the Git cache, and the clone and checkout happen on the node that prepares the build.",
  validation="Read at v0.0.633. The behaviour of the host's git and ssh versions (ownership check, unknown host keys without a terminal) was not tested.",
  sources=[["backend/lib/repo/git/gitmanager.go", 67, 90], ["backend/lib/repo/git/gitmanager.go", 109, 131], ["backend/app/primary/webuihandler/repo_validate.go", 60, 70]]),

"RR-14": dict(
  note="Still open. restore.go changed only with the root-agent work: the ownership changes were removed and the database is left owned by root at 0600. No checksum, signature or manifest was added. The plaintext a tampered backup can alter now also holds the space domain policies and node access policies, so it can drop a hostname deny or a node restriction. The log and metrics archive shares the bucket, but nothing reads it back, so it is not a restore input.",
  sources=[["backend/app/installer/restore.go", 99, 120], ["backend/app/primary/backup/process.go", 161, 182], ["backend/app/primary/domain/secrets/secrets.go", 673, 678]]),

"RR-15": dict(
  note="Still open in both halves; the files have no diff. One more sink of the same kind: the refusal to delete a deployment whose volume another deployment mounts (v0.0.621) lists the mounting deployments as space, node and name with no visibility filter.",
  validation="Read at v0.0.633. Count mismatches surface only as a fixed 409, and an expected_seq of 0 skips the staleness check.",
  sources=[["backend/app/primary/domain/values/references.go", 92, 105], ["backend/app/primary/domain/values/references.go", 60, 69], ["backend/app/primary/domain/deployments/refs.go", 131, 161], ["backend/app/primary/domain/deployments/validate_layers.go", 304, 313]]),

"RR-16": dict(
  severity="High", prior="Low", status="Source verified; consequence not executed; provisional",
  title="Volume, asset and store roots are open to local users, and a root workload can leave a setuid file there",
  cwe="CWE-732 / CWE-269",
  note="Re-rated from Low to High, provisionally, on a closer reading; the code is unchanged. Until now this finding recorded read access for a local user. The same path is writable from inside a workload: a workload runs as real root and can create a setuid-root program or a device node in its volume, and the volume path is open to every local user. A workload and an unprivileged local account on the same node together give root on that node. Under security-severity.md that is severe impact behind an exceptional prerequisite, a cell the matrix keeps at High. The step was not executed. The recommended fix also changed: it named an opendeploy group, and the account and group were removed in v0.0.620.",
  impact="The volumes root and each deployment's volume directory are mode 0755, as are the asset cache, the releases and the Nix store root, with asset files at 0644. Any local user on a node can read asset plaintext, asset-backed env values and volume data. The volume is also writable from inside its workload, which runs as real root with no user namespace and keeps the capabilities to change owners, set the setuid bit and create device nodes (RR-02). A workload can leave a setuid-root program or a device node in its volume, and a local unprivileged user who runs or opens it through the host path becomes root on the node. The mode is re-applied at every agent start, install and prepare, so tightening it by hand is silently undone.",
  trigger="An unprivileged local shell on a node, for reading. For root on the node, also a workload on that node which the same party controls or has compromised, and a filesystem under /var/lib mounted without nosuid and nodev, which is the usual case.",
  evidence="ainit ensures the roots at 0755 on every start through a helper that calls MkdirAll and then Chmod unconditionally; the runner creates each volume directory at 0755 and changes the owner of the leaf only. The installer repeats the modes. Its comment gives the reason as the in-container user having to reach the bind mount, but containerd resolves a mount source as root, and the container does not walk the host path. Since v0.0.620 the roots are owned by root and there is no opendeploy account or group.",
  validation="Modes read at v0.0.633. The setuid and device-node step follows from standard kernel behaviour and the capability set recorded in RR-02; it was not executed, which is why the rating is provisional. It needs a Linux node.",
  fix="Create the volume, asset, release and Nix store roots at 0700 owned by root and stop re-applying modes to existing directories. Dropping the setuid, chown and mknod capabilities from workloads (RR-02) removes the write side.",
  close="A local non-root user must be unable to list the asset cache or enter a volume directory, so that a setuid file a workload creates in its volume cannot be reached from a local account.",
  sources=[["backend/ainit/ainit.go", 78, 95], ["backend/lib/engine/runner/container.go", 1240, 1254], ["backend/app/installer/containerd.go", 46, 55]]),

"RR-17": dict(
  note="Still open; the flags are unchanged and there is still no environment or file alternative.",
  validation="Read at v0.0.633."),

"RR-18": dict(
  note="Still open for reveals. One addition: the routes that write network policies, space domain policies and node access policies record the author as the plain user id, where every other write records a delegated session as the negated id. A write an agent makes through those routes is logged as its owner's. By default an agent reaches only the network policy routes; the two newer kinds need a custom delegable rule at the cluster level.",
  validation="Read at v0.0.633.",
  sources=[["backend/app/primary/webuihandler/secrets.go", 274, 290], ["backend/apigen/mux.gen.go", 20, 24], ["backend/app/primary/webuihandler/network_policies.go", 46, 56], ["backend/apigen/context.go", 28, 38]]),

"RR-19": dict(
  note="Still open; retention is still by age only and the free-space check still runs only in roll-up. Sealing and the archive (v0.0.632) add no cap and delete nothing locally. The Nodes page now shows disk usage, which makes a filling volume visible and does not bound it.",
  validation="Read at v0.0.633. Whether the agent stays up on a full volume was not traced through the collector and commit paths.",
  sources=[["backend/lib/log/logmanager/maintenance.go", 17, 28], ["backend/lib/log/logmanager/maintenance.go", 116, 119], ["backend/lib/log/v2/writer.go", 38, 54]]),

"RR-20": dict(
  note="Still open; names.go and the name validation are unchanged. The change that stops the proxy merging across deployments (v0.0.621) covers ingress routes, not DNS services.",
  validation="Traced in source at v0.0.633; not exercised."),

"RR-21": dict(
  title="Operator-authored wildcard rules silently gain each new permission",
  note="Still open, and wider. Two permissions were added since the last re-check and existing rules pick both up: use_privileged_ports (v0.0.619) through all-verbs-excluding selectors, and the domain_policy kind (v0.0.622) through all-entity-types-excluding selectors that cover the cluster level. Node access policies (v0.0.625) sit under the existing access kind, so every holder of access at the cluster level now also decides which node may run which space, and deny rules never apply to access. The upgrade log calls out the first two under Before upgrading, which is the documentation half of a fix; nothing rewrites a stored rule. One more effect of the id scheme: an exact rule naming grant template, grant or global rule N also matches node access policy N, because the match compares kind and id, and ids are numbered per type.",
  impact="An all-verbs-excluding selector matches any verb not on its list, an all-entity-types-excluding selector any kind not on its list, and start-up rewrites only the two built-in templates. Any template, direct-rule grant or allow-mode global rule an operator wrote with such a selector gains each permission added later without anyone having decided that: use_host_mounts and use_host_network in September, use_privileged_ports in v0.0.619, and the domain_policy kind in v0.0.622 for rules whose spaces cover the cluster level.",
  evidence="verbMatches returns true for an all_verbs_excluding selector unless the verb is listed, and the entity-type match works the same way; authz.Open upserts only the built-in templates (ids 1 and 2). No migration at any point added a verb or kind to stored exclusion lists. The upgrade log tells operators to check such rules for use_privileged_ports and for domain_policy; it has no such note for the two host verbs of September, which auth.md covers.",
  validation="Inference from the evaluator, the start-up code and the upgrade log at v0.0.633; no live cluster was inspected.",
  fix="Add each new verb and kind to the exclusion list of every persisted excluding selector when it is introduced, starting with the three host verbs and domain_policy, or require new dangerous permissions to be opted into explicitly rather than matched by wildcard.",
  close="After upgrade, no template other than cluster_admin may match use_host_mounts, use_host_network or use_privileged_ports, and no stored rule may gain domain_policy, unless an administrator added it.",
  sources=[["backend/app/primary/domain/authz/evaluate.go", 54, 82], ["backend/app/primary/domain/authz/evaluate.go", 31, 52], ["backend/app/primary/domain/authz/authz.go", 69, 81], ["backend/app/primary/domain/authz/builtin.go", 84, 107]]),

"RR-22": dict(
  note="Still open; filter.go has no diff.",
  validation="Read at v0.0.633; not checked on a Linux node."),

"RR-23": dict(
  note="Still open. One new cost: every node write makes each open browser stream rebuild its node access list over the node rows of every status and re-send it when it changed, so under the default policy the rows a hello flood leaves behind are carried to every viewer.",
  validation="Traced in source at v0.0.633.",
  sources=[["backend/app/primary/domain/nodes/enrollment.go", 49, 63], ["backend/app/primary/domain/nodes/enrollment.go", 171, 193], ["backend/app/primary/run.go", 131, 133], ["backend/app/primary/webuihandler/node_access.go", 52, 66]]),

"RR-24": dict(
  note="Still open; lifetimes and the absence of any revocation list are unchanged.",
  validation="Traced in source at v0.0.633."),

"RR-25": dict(
  note="Still open; rotation still scans environment values only.",
  validation="Traced in source at v0.0.633."),

"RR-26": dict(
  note="Still open; the package has no diff and still no tests. The bundled containerd is now 2.3.7. One addition on the input side, read in source and not executed: a layer may name a layer path, which only has to start with /nix/store/, and the agent opens it on the host, as root, with a call that follows symlinks. A flake output that is a symlink to a host file makes the agent read that file. The digest check keeps the content out of the image, but the mismatch error in the build log carries the SHA-256 and byte count of what was read, and a symlink to /dev/zero streams until the disk fills or the prepare is cancelled.",
  impact="The layer tar builder applies a flake-controlled regex rewrite to entry destinations and splits on slashes without rejecting dot segments. The bytes become a layer blob that containerd 2.3.7 unpacks, so traversal safety rests on containerd's extraction protections rather than on this code.",
  validation="Inference from reading tar.go and image.go at v0.0.633; no malicious layer was built.",
  fix="Reject rewritten destinations containing dot segments or absolute paths before writing the tar, add a test that a hostile rewrite cannot produce an escaping entry, and open a layer path without following symlinks out of the store.",
  sources=[["backend/lib/engine/prepare/nix2container/tar.go", 75, 104], ["backend/lib/engine/prepare/nix2container/image.go", 175, 183], ["backend/lib/engine/prepare/nix2container/tar.go", 237, 246]]),

"RR-29": dict(
  note="Still open; the reproduction passes at v0.0.633. No newer worker-supplied timestamp has the same problem: chunk times are plain integers and chunk records are left out of the opening snapshot. One correction to the fix: what is stored is the nanosecond count, so by Go's wrap-around arithmetic a clock far enough in the future to wrap to zero would behave like the epoch. That case was not executed.",
  trigger="Root on one enrolled worker, and a scheduled instance on that node that has no status yet, which every new deployment version placed there provides. Present in v0.0.617 and in every release since.",
  validation="Reproduced again at v0.0.633 on 29 November (TestRecheckEpochStatusClockBreaksTheOpeningSnapshot): the snapshot encodes before the report, the report passes request validation and commits, and the next opening snapshot fails with \"scheduled_instance_status.updated_at: is required\". The effect on the frontend was not run in a browser.",
  fix="In handleStatusWrite, reject a node-reported clock whose stored nanosecond value is zero, negative or far in the future, store presence separately from the clock value, and make the snapshot drop and log an entity that fails validation instead of failing as a whole."),

"RR-30": dict(
  note="Still open. One correction: a hello identical to the stored row writes nothing, so a looping worker has to change a field each time. The chunk listing added in v0.0.632 is a further worker-driven write path and a larger one; it is tracked as RR-38. The panics on a commit error are unchanged at v0.0.633. The unpushed commit 01a1775f on branch apply-commit-contract rewrites every commit callback and keeps those panics; it was not reviewed.",
  impact="Every status report with a clock no older than the last one, and every hello that differs from the stored row, is one commit appended to a write log that is never compacted, fanned out to the publisher and every open browser stream. The status and hello strings have no length rules, so a single message can be close to the 16 MB frame limit. A worker that loops them fills the primary's disk, and its backups. The helpers on this path panic on any commit error from a goroutine with no recover, so the first failed commit takes the whole primary down, and it cannot restart cleanly while the disk is full.",
  trigger="Root on one enrolled worker. Present in v0.0.617 and in every release since.",
  evidence="handleStatusWrite and handleClusterHello commit with no rate limit or size limit beyond MaxRequestBodySize; an identical hello is the only frame that writes nothing. WriteReplicatedStatus, ReportNode and UpdateNodeObservedMeta panic on a commit error, and the session reads frames on a bare goroutine. No statement deletes from write_event_mutations.",
  validation="Traced in source at v0.0.633. No input was found that makes a commit fail deterministically, so the crash is tied to disk-full or busy conditions; nothing was executed."),

"RR-31": dict(
  note="Still open, and now released: the route shipped in v0.0.619. account.go and the commit path have no diff at v0.0.633.",
  trigger="Any human session on an account that has a password; a user can set one first. Present in every release from v0.0.619; the route does not exist in v0.0.617.",
  validation="Lock scope, limiter coverage and the distinct error were read at v0.0.633. Hash duration and the resulting queue growth were not measured, so the availability effect is unquantified."),

"RR-32": dict(
  note="Still open; the loop gained the node access list and still never re-checks the session or arms a timer at its expiry. A stream that outlives its session now also carries the node access list and, where the grants allow, the domain and node access policies.",
  validation="Read at v0.0.633. Not executed.",
  sources=[["backend/app/primary/webuihandler/state_stream.go", 167, 217], ["backend/app/primary/webuihandler/auth.go", 161, 177]]),

"RR-33": dict(
  note="Still open; the asset and runtime-input packages have no commit since the last re-check. The archive (v0.0.632) gives workers presigned uploads into the same bucket, but only for keys the primary builds under the archive prefix from numbers, so it does not let a worker overwrite an asset object.",
  validation="Traced in source at v0.0.633; no tampered object was served. S3 credentials stay on the primary."),

"RR-34": dict(
  note="Still open; the three validators are unchanged. The newer checks add refusals of the same kind: a save refused by a domain policy or a node access policy names the denying policy, which the caller may not be able to view, and the certificate probe still answers before the domain check runs.",
  validation="Messages and call order read at v0.0.633; not executed. The network-policy ordering predates the rewrite."),

"RR-35": dict(
  note="Still open; the rule is still owner-only with no exclusion for delegated connections.",
  validation="Read at v0.0.633; the filter predates the rewrite. Not executed."),

"RR-36": dict(
  note="Still open; the scheduler and the entitlement query are unchanged. Node access policies do not end an entitlement: the cluster handler never reads them, and the check that refuses a policy write looks at live deployments only. An administrator can delete a deployment and then deny the node that space, and an instance the node is withholding the final status for keeps granting that space's pinned inputs. A deployment cannot change node, so 'moved away' in the earlier wording could only mean a move to another space.",
  impact="A node may fetch secrets, configs, assets, GitHub credentials and issued TLS for every instance of its own that is not finalized, and an instance is finalized only when the node itself reports it stopped. A compromised node that never reports the final status after a deployment is stopped, deleted or moved to another space keeps minting certificates for that deployment's identity and keeps fetching the current GitHub token and renewed ACME bundles for its hostnames, until an administrator evicts the node. A later node access policy that denies the node the space does not end it.",
  validation="Traced in the scheduler and the cluster handler at v0.0.633. Whether the UI makes a stuck terminating instance obvious was not checked.",
  fix="Finalize a terminating instance after a deadline whatever the node reports, or key entitlement on the instance being wanted plus a short grace period, and require that the node may currently run the instance's space.",
  sources=[["backend/app/primary/scheduler/scheduler.go", 322, 335], ["backend/storage/primarydb/pq/scheduled_instances.go", 199, 201], ["backend/app/primary/clusterhandler/handler.go", 84, 100], ["backend/app/primary/domain/nodeaccesspolicies/nodeaccesspolicies.go", 226, 239]]),

"RR-37": dict(
  status="Source verified; documented in the upgrade log",
  note="Still open in code, and now documented. The upgrade log entry for v0.0.619 says under Before upgrading that password sign-in is on unless auth.require_passkey is set, and to set it after the upgrade to stay passkey-only. That is the second option of the recommended fix. Nothing maps the old setting, so the closure criterion is not met, and an install upgraded without reading the note is exposed as described.",
  trigger="An upgrade from v0.0.617 or earlier to v0.0.619 or later of an install that ran with password login off, followed by a user, or a holder of that user's token, setting a password.",
  evidence="FillClusterSettingDefaults fills require_passkey with false; nothing maps the old field to the new one. Password login is refused only when require_passkey is on. The upgrade log entry for v0.0.619 calls the change out and tells the operator to set require_passkey.",
  validation="Read at v0.0.633; no upgrade was run.",
  fix="At the first start after the upgrade, set require_passkey when the stored password_login_enabled was false and at least one passkey exists. The upgrade log now covers the operator who reads it.",
  sources=[["backend/apigen/model_ext.go", 426, 443], ["backend/app/primary/webuihandler/password.go", 72, 75], ["upgrade_log.md", 820, 823]]),
}

NEW = [
f(id="RR-38", origin="nov29", severity="Medium", area="Cluster protocol / archive", status="Reproduced against v0.0.633",
  title="A node's chunk listing has no limit on count or size, and one oversized record breaks the archive status",
  cwe="CWE-770 / CWE-190",
  impact="Since v0.0.632 each node lists its sealed log and metrics files to the primary, which keeps one record per file in the write log. The listing accepts any number of records over any day range, with the archive on or off, and writes them in one commit that holds the write lock. A listing of 20,000 records is 1.5 MB, so one request under the 16 MB limit can carry about 200,000, and a second listing of different files logs a delete and a create for each. A compromised worker can stall every other write on the primary and fill its disk and backups faster than through status reports (RR-30). A record's byte count is not bounded either: two records whose sizes sum past the 64-bit range make the archive status fail for every node, and with the archive on the primary signs an upload of whatever size a record claims, into the backup bucket.",
  trigger="Root on one enrolled worker. Present from v0.0.632. The bucket writes need the archive to be on.",
  evidence="listed checks that each record's day is inside the requested range, that the hash is 32 bytes, that the time range is not inverted and that no file is listed twice. Nothing bounds the number of records, the day range, the row count or size_bytes, and deployment_id is not compared with the node's placements. Sync applies the whole listing in one Commit. ChunkTotals sums size_bytes in SQL, which fails on overflow, and Status returns that error. UploadWork presigns a PUT with the recorded size. The records stay scoped to the calling node: a node cannot touch another node's records or an archived one, and every part of an object key is a number the primary formats.",
  validation="Reproduced on 29 November (TestRecheckChunkSyncIsUnboundedAndAnOversizedRecordBreaksArchiveStatus): with the archive off, one listing of 20,000 records from one node is accepted and becomes 20,000 rows in one commit, and two further records with a size of 2^63-1 make the archive status return an integer overflow error. The lock hold time and the disk growth were not measured, and no presigned upload was made.",
  fix="Bound the records per listing and per node and the day range, reject a size, row count or time outside what a sealed file can have, check deployment_id against the node's instances, rate-limit the three chunk routes per node, and make the status sum tolerate large values.",
  close="A listing above the per-call or per-node limit must be refused, and no record a node can write may make the archive status fail.",
  rating="Held at Medium to match RR-29 and RR-30, which have the same starting access and the same kind of effect on the primary. Read literally, the matrix gives High for a compromised worker causing substantial disruption of a shared service; see the note on severity under Validation.",
  history=[],
  sources=[["backend/app/primary/domain/chunks/chunks.go", 101, 118], ["backend/app/primary/domain/chunks/chunks.go", 121, 133], ["backend/storage/primarydb/pq/chunks.go", 243, 249]]),

f(id="RR-39", origin="nov29", severity="Medium", area="Workload isolation / host filesystem", status="Reproduced at function level; provisional",
  title="Resuming a warming rollover candidate changes a file mode through a path the container controls",
  cwe="CWE-367 / CWE-59",
  impact="When the agent restarts while a rollover candidate is still starting, it listens again on the readiness socket inside that run's directory and then sets the socket's mode by path. The directory is mode 0777 and is mounted read-write into the running container, so a process in the container can rename a symlink over the socket between the two steps, and the agent, running as root, sets mode 0666 on whatever host file the link names. From the workload alone that can make a host binary or a key file unusable and break the node until it is repaired by hand. With an unprivileged local account on the node it makes files such as /etc/shadow writable, which is root on the node.",
  trigger="Create or update permission on a deployment that uses the rollover strategy, and an agent restart while its candidate is warming. The tenant can keep a candidate warming for as long as the readiness timeout allows, which has no upper bound, and every agent upgrade restarts the agent. One attempt per candidate per restart. Present from v0.0.628.",
  evidence="resumeReadinessListener removes the dead socket and calls listenForReadiness, which binds the socket and then calls os.Chmod on its path; chmod follows a symlink. startReadinessListener creates the run directory with mode 0777, and the run loop mounts it into the container at /run/opendeploy. On a fresh start the same two calls run before any container holds the directory, so only the resume path added in v0.0.628 is exposed. Losing the race only fails that candidate.",
  validation="Reproduced at function level on 29 November (TestRecheckReadinessResumeChmodFollowsASwappedSymlink): the test calls the real listenForReadiness as the resume path does while a goroutine plays the container, and a file outside the run directory that started at 0600 ends at 0666. With that plain polling loop the swap landed about once in 250 to 550 resumes on macOS. It was not run against a live agent, in a container or as root, and the odds for a tuned attacker on Linux were not measured, so the rating is provisional.",
  fix="Do not operate on the socket by path once the container can reach the directory: create the socket with its final mode through the umask, or bind and chmod it in a directory only root can write and rename it into place. Give the run directory a mode that does not let the container replace entries.",
  close="A container that swaps a symlink over the readiness socket during a resume must not change the mode of any file outside the run directory.",
  rating="Medium: material impact from the workload alone, behind an exceptional prerequisite (an agent restart and a won race). On a node with unprivileged local accounts the consequence is root on the node, which the matrix rates High.",
  history=[],
  sources=[["backend/lib/engine/runner/container.go", 1031, 1054], ["backend/lib/engine/runner/container.go", 1017, 1029], ["backend/lib/engine/runner/container.go", 575, 580]]),

f(id="RR-40", origin="nov29", severity="Low", area="Node placement / upgrade", status="Source verified; documented in the upgrade log",
  title="Upgrading to v0.0.625 removes every node's allowed-space list",
  cwe="CWE-1188",
  impact="Node access policies replaced the per-node list of allowed spaces in v0.0.625. The migration drops the column without converting it, and the built-in policy that allows every space on every node starts enabled. From the first start on that release, a node that was limited to some spaces may run any space, and a user limited to some spaces sees every node, until an administrator recreates each restriction as a policy. An install that used the lists to keep a space off a node loses that boundary on upgrade.",
  trigger="An upgrade from v0.0.624 or earlier of an install with at least one narrowed node, and a caller with create or update on a deployment in a space the node did not allow. The upgrade log describes the step; an operator who misses it is exposed.",
  evidence="migrations.sql drops nodes.allowed_spaces with the comment that the lists are not converted. nodeaccess.Builtins seeds the default policy enabled for every space on every node, and validateNodeAllowsSpace therefore accepts the placement. The upgrade log entry for v0.0.625 says to write down every narrowed node before upgrading and to recreate each as a deny afterwards. The same shape as RR-37.",
  validation="Read at v0.0.633; no upgrade was run and no live cluster was inspected.",
  fix="Convert each narrowed list into a deny policy in the migration. For installs already upgraded, report at start-up the nodes whose list was narrowed in the write log and that no policy names.",
  close="A node that allowed only some spaces before the upgrade must refuse the others after it without operator action.",
  rating="Low, like RR-37: the step is documented and needs an operator to miss it. On an install where keeping a space off a node is a stated isolation boundary, treat it as Medium.",
  history=[],
  sources=[["backend/storage/primarydb/pq/sql/migrations.sql", 23, 25], ["backend/lib/nodeaccess/nodeaccess.go", 180, 187], ["backend/app/primary/domain/deployments/validate_layers.go", 134, 153], ["upgrade_log.md", 387, 395]]),
]

CLOSED_NOW = [
  dict(id="RR-28", prior="High", title="The release toolchain and HTTP modules carry denial-of-service advisories reachable on the public listeners",
       how="Closed on 29 November. The fix of 23 November (12f2d8c) is in every release from v0.0.619. v0.0.618 was tagged and never published: the new scan step stopped its build on GO-2026-6974 in OpenTelemetry, which 0a3c3c3 fixed with a bump, so the release workflow's scan has run in CI and has stopped a release once. Both closure criteria are met at v0.0.633. govulncheck v1.8.0 with Go 1.27.4 and the vulnerability database of 24 November reports no advisory at symbol or module level for host, Linux/amd64 and Linux/arm64. The published v0.0.633 linux/amd64 binary matches its published checksum and reports go1.27.4, the current patch release, with golang.org/x/net v0.63.0 and containerd v2.3.7. The runtime pins are containerd 2.3.7 and runc 1.5.3, the newest patch of each line; runc 1.6.0 of 27 November and the containerd 2.4 line were not evaluated. Releases before v0.0.619 keep the advisories.",
       commit=RECHECK_COMMIT,
       sources=[["backend/go.mod", 3], [".github/workflows/build.yml", 40], [".github/workflows/build.yml", 57], ["backend/lib/runtimebin/runtimebin.go", 44]]),
]

# Sentences added to rows that were closed on 23 November, when the fixes were not yet released.
CLOSED_AMEND = {
  "RR-05 (part)": " Released in v0.0.619; the closure check passes at v0.0.633.",
  "RR-27": " The route first shipped in v0.0.619, with the fix; the closure check passes at v0.0.633.",
}


def _apply():
    by_id = {x["id"]: x for x in FINDINGS}
    unknown = (set(UPDATES) | CLOSED_IDS) - set(by_id)
    assert not unknown, unknown
    for fid, changes in UPDATES.items():
        changes = dict(changes)
        by_id[fid]["history"] = by_id[fid]["history"] + [[RECHECK_DATE, changes.pop("note")]]
        by_id[fid].update(changes)
    FINDINGS[:] = [x for x in FINDINGS if x["id"] not in CLOSED_IDS] + NEW
    missing = [x["id"] for x in FINDINGS if x["origin"] != "nov29" and x["history"][-1][0] != RECHECK_DATE]
    assert not missing, missing
    closed_by_id = {c["id"]: c for c in CLOSED}
    for cid, sentence in CLOSED_AMEND.items():
        closed_by_id[cid]["how"] += sentence
    CLOSED[:0] = CLOSED_NOW


_apply()


# ================================================================ Fix of 29 November 2026, released in v0.0.635
# RR-16 was fixed after the re-check. The open findings above still describe
# v0.0.633; this layer moves RR-16 to the closed table and records what the
# fix leaves to RR-02.
FIX2_COMMIT = "e9bc9afc58fb2970c0a20c020d9c267f91f3f8dd"
FIX2_TAG = "v0.0.635"
FIX2_DATE = "29 November 2026 (v0.0.635)"

FIX2_NOTES = {
"RR-02": "RR-16 was fixed in v0.0.635 by closing the volume, asset and Nix store roots to local users. What that leaves is part of this finding. A workload still runs as real root with the capability to create device nodes and no user namespace, so a host account whose uid and gid equal those of a process in a container reaches that container's files through /proc/<pid>/root. The kernel does not honour a setuid bit reached that way, because it treats a mount of another mount namespace as nosuid, but a device node the workload created can be opened. A party that controls a root workload and an unprivileged local account on the same node can therefore still reach the node's disks. This was reasoned from the kernel's rules and not executed. The owner's position on 29 November is that nodes are dedicated machines with no other local users, and that the root and user-namespace part of this finding is probably acceptable long term on that basis. That position does not cover the missing seccomp profile or CAP_NET_RAW, and it is not yet written as an accepted position. Dropping CAP_MKNOD from workloads closes the device-node route at little cost.",
}


def _apply_fix():
    by_id = {x["id"]: x for x in FINDINGS}
    rr16 = by_id["RR-16"]
    for fid, note in FIX2_NOTES.items():
        by_id[fid]["history"] = by_id[fid]["history"] + [[FIX2_DATE, note]]
    FINDINGS[:] = [x for x in FINDINGS if x["id"] != "RR-16"]
    CLOSED.insert(0, dict(
        id="RR-16", prior="High", title=rr16["title"],
        how="Closed on 29 November by " + FIX2_COMMIT[:7] + " (v0.0.635), the day it was re-rated. The volume, asset cache and Nix store roots are created at 0700 and set to that mode at every agent start, so an existing node is converted when its agent restarts. A local account can no longer list the asset cache or enter a volume directory, and a setuid file or device node a workload leaves in its volume cannot be reached by path. Checked on the three nodes of the VM harness in a full run at the fix: the roots are 0700 and owned by root, an unprivileged user cannot list them, a host user whose uid equals a container's cannot reach that container's volume by path, and the container still writes its volume. A container is not affected, because it reaches a mount through its own mount namespace. The releases root stays 0755: it holds the public release binaries and no workload writes there. The same commit takes the owner of a volume from the container's resolved spec in place of a lookup among the node's accounts. One route is left and belongs to RR-02: a host account with the uid and gid of a container's process reaches that container's files through /proc/<pid>/root, where the kernel ignores a setuid bit and still opens a device node.",
        commit=FIX2_COMMIT,
        sources=[["backend/ainit/ainit.go", 84], ["backend/app/installer/containerd.go", 51], ["backend/lib/engine/runner/container.go", 1229], ["testing-vms/test-orchestrator/volumecheck.go", 10]],
    ))


_apply_fix()


# ================================================================ Fix of 1 December 2026, v0.0.637
# RR-11 is closed by one commit and one change of methodology, recorded apart
# in its closure entry. The ACME work moves certificate issuance to the nodes
# and closes the bound and the planted secret. Methodology version 2 rates a
# boundary a policy sets on what the policy enforces, and AP-3 in auth.md makes
# the route through the built-in domain policy documented authority. A policy
# write that left an older version serving a hostname was found while the
# control was checked and is fixed in the same commit. reproduce_rr11.py runs
# the checks against the tree it sits in.
FIX3_COMMIT = "dbb37411a1559f3211b501c5c5d01eeaf6a6ef97"
FIX3_TAG = "v0.0.637"
FIX3_DATE = "1 December 2026 (v0.0.637)"


def _apply_fix3():
    by_id = {x["id"]: x for x in FINDINGS}
    rr11 = by_id["RR-11"]
    FINDINGS[:] = [x for x in FINDINGS if x["id"] != "RR-11"]
    CLOSED.insert(0, dict(
        id="RR-11", prior="High", title=rr11["title"],
        how="Closed on 1 December by " + FIX3_COMMIT[:7] + " (" + FIX3_TAG + "), for two reasons that are recorded apart. The first is a fix. Certificate issuance moved to the nodes. The certificate of a hostname is now the internal secret internal.acme.cert.<hostname> of space 0, which the primary alone writes: no user reveals it, and a deployment that binds it is refused at write time. A node is given the certificate that the issued attempt of a hostname names, and only while it publishes a route of that hostname, so a secret a user writes under the old name acme.cert.<hostname> is not served. The primary reads a secret under the old name as a certificate in one case alone: the pass after the upgrade that carries its own certificates over, which runs while its old ACME account key exists and deletes that key when it is done. The second is a revised methodology. Version 2 of security-severity.md, of the same day, rates a boundary that an administrator's policy sets on what the policy enforces and not on the value the policy starts with, and accepted position AP-3 in auth.md records that the space domain policies decide which space may publish a hostname, and so which node holds its certificate. Under the built-in policy a second space can claim a hostname on another node or under another path prefix, and its node is then given the certificate. That is documented authority and no longer part of a finding: an administrator who wants a hostname kept to one space writes a policy, and a route from another space is then refused at write time. The entry of 29 November cited security-severity.md for the rule that a control that is off by default does not lower the rating. Version 1 did not state that rule; it was the reviewer's reading. One gap in the control was found while it was checked and is fixed in the same commit: a policy write read the current version of each deployment, so a policy that took a hostname away was accepted while an instance ran an older version that routed it. A policy write is now refused while any instance that is not final runs a version that holds the hostname. What an operator should know: each node holds an ACME account key of its own; an evicted node that does not follow the eviction keeps an account for which the CA holds authorisations for a time; and a certificate secret that a deployment or a cluster setting bound under the old name before the upgrade stays readable by that deployment, with the key in use, until it is unbound and deleted or the certificate is renewed. The upgrade log says so. Checked by rr11-checks.txt: three closure checks pass, the check that a policy keeps a hostname to one space passes, and the route under the built-in policy behaves as AP-3 says. The VM harness ordered a certificate by each ACME method from a test CA. No certificate was ordered from a real CA, and no live cluster was read.",
        commit=FIX3_COMMIT,
        sources=[["backend/app/primary/domain/secrets/secrets.go", 109], ["backend/app/primary/domain/secrets/node_access.go", 18], ["backend/app/primary/domain/acmeissue/manager.go", 154], ["backend/app/primary/domain/spacedomainpolicies/spacedomainpolicies.go", 212]],
    ))


_apply_fix3()


# ================================================================ Fix of 6 December 2026, commit f404d9ef (it replaced 25ad8727), not released
# Node invites replace the enrollment listener. A request for enrolment is a
# write that the invite of its token authors, so RR-23 closes: a caller with
# no token creates no node. Three open findings named the enrollment listener
# and are given a note. Only the enrolment paths of the commit were read; the
# commit also holds other work, which this layer does not cover.
# reproduce_rr23.py runs the checks against the tree it sits in.
FIX4_COMMIT = "f404d9ef45f6fdc98d1f7b65010c1f77447fbc9a"
FIX4_DATE = "6 December 2026 (f404d9e)"

FIX4_NOTES = {
"OD-10": "The enrollment listener is removed in f404d9e, a local commit that is not released, so port 9444 is no longer open. Three listeners are left: the Web UI over HTTPS and over plain HTTP, and the cluster listener. Their server literals still set no ReadHeaderTimeout, ReadTimeout or WriteTimeout at that commit. The two enrolment routes of a machine are now on the Web UI listener.",
"RR-04": "The enrollment listener is removed in f404d9e, not released. The loopback listeners a host-mode container reaches on the primary are now the Web UI and the cluster listener. The enrolment routes are on the Web UI listener: the request needs the token of a node invite, and the certificate read answers a caller that holds the key of a member with a certificate for that key. The closure criterion reads as the Web UI and cluster listeners from that commit on.",
"RR-09": "One part of the note of 22 November no longer holds from f404d9e, not released. A worker no longer pins the primary's leaf. The link of a node invite carries the SHA-256 of the public key of the cluster CA, and the worker takes no certificate of another CA. A fix can therefore give the primary's leaf a new key. Nothing reissues the leaf at that commit.",
}

FIX4_OBSERVATIONS = [
    "A worker sends the token of its node invite and its certificate request to the Web UI listener without authenticating that listener, because the link may name a listener with a certificate of a local authority. It checks the reply instead: the certificate it stores must chain to the CA whose fingerprint the link carries and must hold its own key. A party on the path between a new worker and that listener can therefore read the token and create nodes that wait for a user, up to the limit of the invite. It cannot obtain a certificate for the worker's key, and a node is a member only after a user accepts it by the identifier the worker logs. Before node invites such a request needed no token at all. The owner accepted this on 6 December; it is not written as an accepted position.",
    "A node invite with no limit lets a holder of its link create one waiting node for each key, at one request every five seconds for each source address after a burst of five, until a user revokes it. A rejected node keeps its row for good. The limit and the expiry of an invite are optional and the dialog leaves both empty. The limiter is still keyed on the exact source address and not on a /64.",
    "The certificate read of a machine carries no credential. It answers any certificate request with the state of the node whose identifier is the hash of its key, and signs a leaf for the key of a member on every read. The limiter allows ten reads a second for each source address after a burst of 40.",
    "The link of a node invite stays in the environment file of a worker after it has joined (mode 0600), and is in the install command a user pastes. Root on one worker therefore holds a token that creates waiting nodes until the invite is revoked or reaches its limit.",
]


def _apply_fix4():
    by_id = {x["id"]: x for x in FINDINGS}
    rr23 = by_id["RR-23"]
    for fid, note in FIX4_NOTES.items():
        by_id[fid]["history"] = by_id[fid]["history"] + [[FIX4_DATE, note]]
    FINDINGS[:] = [x for x in FINDINGS if x["id"] != "RR-23"]
    CLOSED.insert(0, dict(
        id="RR-23", prior="Low", title=rr23["title"],
        how="Closed on 6 December. The fix is in " + FIX4_COMMIT[:7] + ", a local commit of 7 December that is not released and that replaced 25ad872, the commit of 6 December on which the checks first ran. The enrollment listener and port 9444 are gone. A machine asks to join on the Web UI listener with the token of a node invite, which a user with node:create makes and can revoke. The handler checks the token before anything is written, so a caller with no token, or with a token no invite holds, is refused and creates no node and no block. The request is a write that the invite authors, and the engine refuses it when the invite is revoked, expired or at its limit. A machine has one request: the identifier of a node is the hash of its key, the request must carry a certificate request of that key, and a second request of an identifier is refused without a write, so repeating a request no longer appends to the log. A request waits for a user and no longer expires, so a waiting machine writes once. The route keeps the limiter of one request every five seconds for each source address after a burst of five. Three closure checks were run at 25ad872 and again at " + FIX4_COMMIT[:7] + " on 7 December, and pass. What is left is no longer open to a party that only reaches a port, and is recorded as observations under the limits: an invite with no limit bounds its holder by the limiter and a revoke alone, a rejected node keeps its row for good, nothing collects such rows, and the limiter is keyed on the exact source address. A fourth check states these as they are at the commit. No run of the VM harness is recorded with this re-check.",
        commit=FIX4_COMMIT,
        sources=[["backend/app/primary/webuihandler/node_enrol.go", 112], ["backend/app/primary/webuihandler/node_enrol.go", 135], ["backend/storage/primarydb/state/write_enrollment.go", 83], ["backend/storage/primarydb/state/write_enrollment.go", 139], ["backend/app/primary/run.go", 140]],
    ))


_apply_fix4()


# ================================================================ Re-check of 9 December 2026 at v0.0.650
# Every finding still open was read again at v0.0.650, 17 releases after the
# commit the layers above describe. The layer is in recheck_20261209.py: one
# entry per open finding, three rows that leave the open list (RR-15 and RR-17
# fixed, RR-40 retired), and the accepted position rewritten for the engine.
# Closed rows keep the commit they were recorded against; CLOSED_RECHECK in the
# same file says where each closure stands at v0.0.650.
from recheck_20261209 import (  # noqa: E402
    DEC9, DEC9_ACCEPTED, DEC9_CLOSED, DEC9_CLOSED_RECHECK, DEC9_CLOSED_SUMMARY, DEC9_CLOSED_TITLES, DEC9_COMMIT, DEC9_DATE, DEC9_TAG, DEC9_TESTED_COMMIT,
)

DEC9_KEPT_SOURCES = set()


def _apply_dec9():
    by_id = {x["id"]: x for x in FINDINGS}
    leaving = {c["id"] for c in DEC9_CLOSED}
    unknown = (set(DEC9) | leaving) - set(by_id)
    assert not unknown, unknown
    assert not set(DEC9) & leaving, set(DEC9) & leaving
    missing = set(by_id) - set(DEC9) - leaving
    assert not missing, missing
    for fid, changes in DEC9.items():
        changes = dict(changes)
        by_id[fid]["history"] = by_id[fid]["history"] + [[DEC9_DATE, changes.pop("note")]]
        if "sources" not in changes:
            DEC9_KEPT_SOURCES.add(fid)
        by_id[fid].update(changes)
    FINDINGS[:] = [x for x in FINDINGS if x["id"] not in leaving]
    closed_by_id = {c["id"]: c for c in CLOSED if c["id"] != "12 Sep"}
    for cid, title in DEC9_CLOSED_TITLES.items():
        closed_by_id[cid]["title"] = title
    seen = set()
    for c in CLOSED:
        key = c["title"] if c["id"] == "12 Sep" else c["id"]
        again = DEC9_CLOSED_RECHECK[key]
        seen.add(key)
        c["how"] += " Read again on " + DEC9_DATE + " at " + DEC9_TAG + ": " + again["note"]
        if "sources" in again:
            c["sources"], c["commit"] = again["sources"], DEC9_COMMIT
    assert seen == set(DEC9_CLOSED_RECHECK), set(DEC9_CLOSED_RECHECK) - seen
    CLOSED[:0] = [dict(c, commit=DEC9_COMMIT) for c in DEC9_CLOSED]
    accepted_by_id = {a["id"]: a for a in ACCEPTED}
    for aid, changes in DEC9_ACCEPTED.items():
        accepted_by_id[aid].update(changes, commit=DEC9_COMMIT)


_apply_dec9()


# ================================================================ Fix of RR-38 on 9 December 2026, after the re-check
# The re-check above describes v0.0.650. RR-38 was fixed in part the same day
# and the fix was released that day in v0.0.651, as one commit on v0.0.650.
# The finding stays open for what the fix leaves, and its text and sources
# describe that release.
FIX5_TAG = "v0.0.651"
FIX5_DATE = "9 December 2026 (v0.0.651)"
FIX5 = {
"RR-38": dict(
  severity="Medium", prior="High", status="Narrowed in v0.0.651", commit=FIX5_TAG,
  title="A node can list any number of chunk records over many requests",
  note="Narrowed by a fix on the day of the re-check, and re-rated from High to Medium. Released in v0.0.651: the size, the row count and the deployment id of a chunk are value laws of the data model (a size and a row count of at most 2^40, a deployment id of at most 31 bits), and the listing checks the value laws of each record before the write. A request that lists more than 10,000 chunks is refused. The archive status sums sizes with a function that cannot overflow. Both stops of the primary that were reproduced in the morning are closed: the two reproductions were run unchanged at the release and neither reaches the stop. What is left is the total: nothing bounds the records of one node, the days it lists or the rate of its requests. The text below describes v0.0.651. A cluster on v0.0.650 has the stop until it is upgraded.",
  impact="Each node lists its sealed log and metrics files to the primary, which keeps one record per file in the write log and as a leaf of a state tree in memory. Since v0.0.651 one request lists at most 10,000 chunks and each record is checked against its value laws. Nothing bounds the records of one node, the days it lists or the rate of its requests, with the archive on or off. A compromised worker can send one request for each day, day after day, and fill the primary's disk, memory and backups, and each request is one block that holds the engine while it is written. A full disk is a storage error, which stops the primary (RR-30). With the archive on, the primary presigns an upload of whatever size a record states, up to one tebibyte.",
  trigger="Root on one enrolled worker. The bucket writes need the archive to be on.",
  evidence="Sync refuses a request of more than 10,000 chunks over its three types, and listed refuses a chunk that breaks a value law: a size or a row count above 2^40, a deployment id above 31 bits, an inverted time range, a hash that is not 32 bytes. Nothing counts the records a node already has, the day of a chunk is any 32-bit number, deployment_id is not compared with the instances of the node, and the cluster listener has no rate limit. Each request is one operation of the engine. ChunkTotals sums sizes with TOTAL, which does not overflow. The records stay scoped to the calling node: a node cannot touch another node's records.",
  validation="Checked on 9 December at the tree of v0.0.651 (rr38-fix-checks.txt). The two reproductions of the morning were run unchanged and no longer reproduce: the listing of 20,000 chunks and the record of 2^63 bytes are both refused as an invalid listing, and neither reaches the engine's stop of the process. The first now ends at its count, so the record of 2^63-1 bytes and the sum past the range of an integer are covered by the tests the fix added, which pass. What is left was executed: three requests of 10,000 chunks, for three days, left 30,000 records of one node. The growth of disk and memory was not measured, the routes of the cluster listener were not driven, and no presigned upload was made.",
  fix="Bound the records of one node and the days a node may list, compare deployment_id with the deployments the node has run, and limit the rate of the three chunk routes per node. A day of more than 10,000 files needs a listing that can split a day.",
  close="A node that lists more records than its limit must be refused, over any number of requests.",
  rating="Back to Medium on 9 December, after the fix in v0.0.651. It was re-rated from Medium to High that morning, when the stop of the primary was reproduced, and the stop no longer reproduces. What is left is the growth of the primary's disk, memory and backups from a compromised worker, which is the rating the finding had on 29 November and the one RR-30 has. Both changes are the reviewer's; the owner has not confirmed them.",
  sources=[["backend/app/primary/domain/chunks/chunks.go", 124, 131], ["backend/app/primary/domain/chunks/chunks.go", 102, 119], ["backend/apigen/value_laws_chunk_ext.go", 56, 66], ["backend/storage/primarydb/pq/chunks.go", 240, 246]]),
"RR-30": dict(
  note="The two writes of a worker that reached a storage error under RR-38 are refused before the write since v0.0.651. This finding is unchanged: the rate and the size of what a worker writes are unbounded, and a full disk stops the primary."),
}


def _apply_fix5():
    by_id = {x["id"]: x for x in FINDINGS}
    for fid, changes in FIX5.items():
        changes = dict(changes)
        by_id[fid]["history"] = by_id[fid]["history"] + [[FIX5_DATE, changes.pop("note")]]
        by_id[fid].update(changes)


_apply_fix5()
