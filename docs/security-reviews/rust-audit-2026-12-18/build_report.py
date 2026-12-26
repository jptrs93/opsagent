#!/usr/bin/env python3
"""Builds the HTML report of the Rust implementation audit. Usage: build_html.py <out.html>"""
import html
import re
import sys

E = "rust/crates/engine/src/"
R = "rust/crates/runtime/src/"
G = "rust/reconciler/"

READ = "Read twice"
AREA = "Area review"

F = []


def f(title, impact, opp, sev, kind, status, who, what, ev, fix, note="", earlier="", *, id):
    F.append(dict(title=title, impact=impact, opp=opp, sev=sev, kind=kind, status=status,
                  who=who, what=what, ev=ev, fix=fix, note=note, earlier=earlier, id=id))


NEW, DESIGN, KNOWN = "New", "Design decision", "Known limit"
PLANNED = {
    "R-17": "Releases will move to an artifact repository that the project hosts, with signed builds under its own control. This finding stays open until then and no interim change is made for it.",
}

# ---------------------------------------------------------------- High

f("An unknown caller with addresses in several blocks can fill the places of unauthenticated tunnels or the sockets of the listener",
  "Material", "Broad", "High", NEW, READ,
  "Anyone who can reach the public listener from 8 address blocks (a /24 or an IPv6 /64 each) for the tunnels, or 16 for the sockets. One IPv6 /60 holds 16 blocks. No session, link or account.",
  "A tunnel without a session takes one of 128 guest places of its tenant, at most 16 for one address block, and is closed after 60 seconds without a message from the client, or 300 seconds while it has an open exchange. A caller who keeps 16 tunnels open from each of 8 blocks and sends one request a minute on each holds every guest place. Every new tunnel starts as a guest, so a new page load, sign-in, agent or CLI is answered 503 for as long as the caller stays. Tunnels that are already signed in and member tunnels keep working. Separately, an HTTP/2 connection has no deadline for its preface and none while it carries no stream, so 256 idle connections from each of 16 blocks fill the 4,096 sockets of the public listener.",
  [(R + "admission.rs:214-234", "a guest place needs room in the tenant count and in the count of its address block"),
   (R + "admission.rs:98-109", "a block is a /24 or an IPv6 /64"),
   ("rust/crates/application/src/limits.rs:68-71", "128 guest tunnels, 16 for a block, 60 s without a message, 300 s with an open exchange"),
   (R + "application/wire.rs:374-400", "the deadline is measured from the last client message, of any kind"),
   ("rust/crates/edge/src/lib.rs:204-222", "a deadline for the HTTP/1 header and a keepalive, none for an idle HTTP/2 connection")],
  "Count IPv6 guests and sockets by a wider prefix (/56 or /48). Add a deadline for the HTTP/2 preface and for a connection that carries no stream. A caller with many unrelated addresses is then what remains, and a limit in the primary cannot remove that.",
  "Reduced after the review: one address could hold all 1,024 tunnels of a tenant with no deadline. Not run against a listener.",
  id="R-02")

f("Every node that runs one Nix build or one `ghcr.io` image is given the whole cluster GitHub token",
  "Material", "Restricted", "High", KNOWN, AREA,
  "One compromised member worker on which a deployment of either kind is placed.",
  "The cluster has one GitHub token. A node is eligible for it when any of its running instances is a Nix image build or has an image under `ghcr.io/`, which is wider than \"a private source\". The reply is the whole token, not scoped to a repository or a space. It reads every repository and package it covers, including those of spaces that never ran on that node. A build container does not see it: the token is passed to host-side git in the environment, scoped to `https://github.com/`.",
  [(E + "resources.rs:74-106", "eligibility: any Nix image build or `ghcr.io/` image"),
   (E + "resources.rs:168-187", "the reply is the one `settings.repo.github_token` secret"),
   (R + "node.rs:338-348", "the call that serves it"),
   (G + "lib/repo/git/gitmanager.go:109-154", "its use on the node")],
  "Hold the credential per space or per repository and release only those of a node's pins, or have the primary mint short-lived repository-scoped tokens (a GitHub App installation token).",
  "", "SEC-13, Medium",
  id="R-11")

f("Uploaded content has no quota and is never deleted, so one asset writer can fill the primary's data directory",
  "Material", "Restricted", "High", KNOWN, AREA,
  "A user, agent or instance session with `asset.write` in one space. The built-in space template grants it.",
  "The only size rule is 4 GiB per upload. Each upload gets a fresh key and is stored under the data directory or in the bucket; nothing counts the bytes of a session, a space or the cluster. An unclaimed content expires after 24 hours, which only stops a claim: nothing removes the bytes, and the deleting state is never set. The transfer body is not charged to the write-byte budget. The asset directory and the block log share the data directory, so a full disk stops writes for every space. Deletion and storage quotas are listed as not built in the areas of work.",
  [(R + "application/transfer.rs:17,110", "4 GiB per upload is the only rule"),
   ("rust/crates/application/src/assets.rs:148-183", "each upload is stored under a fresh key"),
   (E + "assets.rs:197", "expiry stops a claim only"),
   ("rust/crates/primary/src/lib.rs:273", "the asset directory is under the data directory"),
   ("docs/future-work/areas-of-work.md:32-35,102", "deletion and quotas are not built")],
  "Count the stored bytes per space with a limit, remove unclaimed content at expiry, and delete content that no asset version names.",
  "The stop of the primary on a full disk is inferred; `ENOSPC` was not traced through the block log.",
  id="R-12")

f("The phrase of a root signer reaches the page the primary serves, and the root signs both a control decision and a new administrator",
  "Severe", "Exceptional", "High", KNOWN, AREA,
  "A compromised primary in a verified-writes cluster that sees the phrases of the threshold of root signers: in the root phrase page or the cluster CA dialog of the browser, or, where the operator chose them, in the phrase file of `root replace-leader-identity` or in the installer of a cluster founded without `--root-bundle`. A root of one signer, which is what the installer makes, needs one phrase.",
  "The root of a cluster is a set of signers with a threshold in the control state. The primary process generates, stores and receives no root secret, and a cluster founded with `--root-bundle` has its phrase made on the holder's device. A control decision is prepared, signed and submitted from the device of a holder with `root propose`, `root sign` and `root submit`, and the replacement of the leader's identity takes a decision file that the signers signed elsewhere. Two paths still bring a phrase to code that the primary controls. The admission and the recovery of an administrator are prepared only in the browser, in the page the primary serves, from the 24 words typed into it. No native command prepares either. With a threshold above one the page returns a root write file, and `root sign` adds the signatures of the other signers on their own devices. The cluster CA dialog takes the phrase in the same way, and a native command exists for it. Two choices of the operator bring a phrase to the leader's host: `root replace-leader-identity` with `--phrase-file` in place of `--submission`, and an installer without `--root-bundle`, which generates the phrase on the server, prints it and says that the server has seen it. One phrase derives a signer and two recovery keys. The threshold of root signers signs the admission of an administrator with a chosen key, which a verifier accepts, and it authorises any control decision, including one that lowers the write trust to trusted leader. Under a trusted leader the seal of a block may be empty and a block is not refused for a write that has no signature. A pinned worker pins the cluster ID or a control checkpoint and refuses a subscription mode below the minimum of the verification policy. It does not refuse a decision that lowers the write trust or that minimum. The phrase that gives the recovery keys of a wrapping recipient opens every recovery copy sealed to that recipient in a copy of the log.",
  [("frontend-rust/src/pages/rootKey.js:73-86,122,143", "the page takes the 24 words for the admission or recovery of an administrator"),
   ("frontend-rust/core/src/signing/admin.rs:92-129,145-200", "the WASM core of that page derives the keys from the phrase, signs, and submits or returns a root write file"),
   ("frontend-rust/src/components/clusterCaRotate.js:27-37", "the cluster CA dialog takes the phrase"),
   ("rust/crates/node/src/root/replace.rs:18-27", "`root replace-leader-identity` takes `--phrase-file` or `--submission`"),
   ("rust/crates/primary/src/replacement.rs:129-139", "a phrase file is read on the leader's host"),
   ("rust/crates/node/src/root.rs:351-361", "without `--root-bundle` the installer generates the phrase on the server and prints it"),
   ("rust/crates/node/src/main.rs:148-151", "the primary is given the public keys of the bundle in both cases"),
   ("rust/crates/auth/src/vault/root.rs:107-114", "`RootKeys::of`: one phrase gives the signer and both recovery keys"),
   ("rust/crates/control/src/authorise.rs:69-130", "`authorise`: the threshold of root signers authorises any decision"),
   (E + "control.rs:109-125,513-520", "`verify_seal` and `Engine::authenticate`: an empty seal is valid under a trusted leader, and a signature must be present under verified writes only"),
   (E + "verifier/proof.rs:118-160", "`verify_root_write`: a write that the threshold of root signers signed is accepted"),
   (E + "verifier/authority.rs:156-158", "the admission and the recovery of an administrator take that proof"),
   ("rust/crates/worker/src/store.rs:241-281,926-956", "`accept` and `anchor`: a worker pins the cluster ID or a control checkpoint"),
   ("rust/crates/worker/src/session.rs:183-206", "`check_minimum`: a worker refuses a mode below the minimum of the policy in force")],
  "Add a native command that admits and recovers an administrator from the device of a holder. Let a pinned worker refuse a decision that lowers the write trust or its minimum unless its own configuration allows it.",
  "Read again on 25 December against the working tree, which holds the control sequence. Reduced since the earlier check of that day: a decision and a write of the root are signed and submitted with `root sign` and `root submit`, the replacement of the leader's identity takes a decision file in place of the phrase, and a root may have several signers. The phrase the installer generates and the phrase file of the replacement are choices with a documented alternative and do not carry the rating.",
  id="R-14")

f("Restore accepts any well-formed block log, and under a trusted leader a rewritten log then starts cleanly",
  "Severe", "Exceptional", "High", KNOWN, READ,
  "Write access to the backup bucket or the block files, followed by an operator's restore.",
  "Restore replays the log with a verifier that accepts every block. Frames carry a CRC and the stream hashes and state roots are reproduced, but no secret enters them. Replay verifies every control decision against the control state before it, so a rewritten log holds no decision that the root or a grantee did not sign, and it cannot change the signers, the leader, the write trust or the cluster CA. Replay also verifies the writes of the root, the custody records, the revocations, the agent signing-key operations and the request window. It does not verify the signature of an ordinary or a credential write. Under a trusted leader an empty seal is valid, so a log whose later blocks were rewritten, with an added user key and a cluster administrator rule, restores and starts. Under verified writes a rewrite needs the leader key for the head seal, so what remains is truncation: a log cut at an earlier block restores, and a revoked key or an evicted node is live again. Nothing compares the head with an independent record. The backup note says to use a trusted copy and that a missing suffix is not detectable. For a trusted leader the rating is High; for verified writes it is Medium.",
  [(R + "restore.rs:19", "`engine.recover_log(log, id, |_, _| Ok(()))`"),
   ("rust/crates/node/src/restore.rs:1-3", "\"cannot authenticate a source with no host keys\""),
   ("rust/crates/blocklog/src/frame.rs:14-15", "CRC32C only"),
   (E + "control.rs:109-125", "`verify_seal`: an empty seal is valid under a trusted leader, except on the block of a leader replacement"),
   (E + "control.rs:536-581", "`replay_control`: a decision of a replayed block is accepted with its signatures"),
   (E + "replay.rs:299-345", "`replay_writes`: what else replay verifies"),
   (E + "commit.rs:325-340", "`recover_controlled`: the start checks the cluster ID and the seal of the head"),
   ("docs/engineering/primary-log-backup.md:133", "\"Use a trusted copy\"")],
  "Keep a signed head statement (sequence and seal digest) outside the bucket, or under a key the bucket never holds, and have restore check the head against it. Under verified writes, run the full author verification at restore.",
  "The accept-all verifier was read. That a rewritten log is constructible is inferred, and a restore onto another machine was not traced. Read again on 25 December against the working tree for the control decisions.",
  "SEC-24",
  id="R-15")

f("Release binaries and the hashes they are compared with come from the same unsigned GitHub release",
  "Severe", "Exceptional", "High", KNOWN, AREA,
  "Someone who can replace the assets of a GitHub release: the publisher's account or token, repository write access, or a moved tag of a third-party action in the release job.",
  "A file the primary does not hold is read from the published release, and with no stated hash the expected hash is the `.sha256` file from the same place. The releases the UI offers take their hashes from the GitHub API. The staged binaries then run as root. The workflow names every action by a mutable tag, its publish job has `contents: write`, and a manual dispatch takes a tag input and builds the dispatched ref, so it can publish under an existing version name. The build image is named by tag, not by digest. There is no signature or attestation check anywhere on the path. A network attacker, a scoped user or another node cannot state or alter a release: that needs `node.upgrade`, and hashes are checked before execution.",
  [("rust/crates/installer/src/lib.rs:151-186,274-310", "the binary and its expected hash from the same source, then run"),
   ("rust/crates/sources/src/github.rs:212-255", "offered releases take their hashes from the GitHub API"),
   ("rust/crates/edge/src/web.rs:171-192", "`/download/` redirects to GitHub when the primary lacks the file"),
   (".github/workflows/build.yml:7-11,32-114", "mutable action tags; a dispatch with a tag input"),
   ("rust/scripts/build-linux.sh:43", "the build image by tag")],
  "Sign the release manifest with a key held outside the repository and its CI, and pin that key in the node binary and the installer. Pin the actions and the build image by digest.",
  "The mechanism was read; no compromise is shown. If the publisher is taken as fully trusted this is Informational.",
  id="R-17")

# ---------------------------------------------------------------- Medium

f("The server never checks the approval code of an agent request, and approval is one click",
  "Material", "Exceptional", "Medium", NEW, READ,
  "A holder of a user's agent link. The user must click Approve on the attacker's request.",
  "The code of a request is eight characters, returned to the requester and stored in the row. The approval is a write the approver signs, in both modes, that creates the signing key of the agent. The server matches it to the approver's one unexpired pending request by owner and public key; no code is an input, and the page shows no fingerprint of the key. The request records no source address, so the page shows \"unknown\" and the code is the only thing that tells two requests apart, shown read-only beside a single Approve button. Once writes are enabled in the tab the approval is one click. A user has one unexpired pending request, and a link has up to 1,000 uses, so a link holder can also occupy that slot.",
  [(R + "access.rs:123-133,154", "the code; `requesting_address: String::new()`"),
   (E + "verifier/agent.rs:33-109", "the approval is matched by owner and public key, no code"),
   ("frontend-rust/src/pages/sessions.js:62-80", "one Approve button beside the displayed code"),
   (E + "operators/sessions.rs:26-33", "one unexpired pending request per user")],
  "Have the approver type the code the agent shows, and check it on the server. Record the source address of a request.",
  "", "The earlier report had the same behaviour for the Go primary (Low)",
  id="R-21")

f("The console is served with no framing protection and no other security header",
  "Material", "Exceptional", "Medium", NEW, AREA,
  "Control of a web page on the same site as the primary (for example a hostname the cluster publishes for a workload beside the primary's), a pending request the attacker opened, and a signed-in user who visits that page.",
  "The site sends content type, length, cache control, vary and encoding. There is no `X-Frame-Options`, no `Content-Security-Policy` (so no `frame-ancestors`), no `nosniff`, no `Referrer-Policy` and no HSTS. The page resumes the session from `localStorage` on load, and the approvals of an agent request, a node enrolment and an invited user are clicks. A same-site page can frame the console and collect the clicks of an approval. No script injection path was found: no state string reaches an HTML sink.",
  [("rust/crates/edge/src/web.rs:82-93,258-273", "the only response headers"),
   ("frontend-rust/src/state/login.js:11-14", "the session resumes on load"),
   ("frontend-rust/src/pages/sessions.js:73-80", "Approve is one click once writes are enabled in the tab")],
  "Send `Content-Security-Policy` with `frame-ancestors 'none'` and a script policy, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and HSTS.",
  "The absence of the headers was read. The framing was not exercised in a browser; a current browser may partition storage for a framed cross-site page.",
  id="R-24")

f("The approval of an invited or recovering user shows nothing that identifies the credential it admits",
  "Material", "Exceptional", "Medium", NEW, AREA,
  "A copy of an invite or recovery link, which is a bearer secret sent by chat or mail: a key seed and the registration its issuer signed. An invite admits up to 1,000 users for seven days by default. A copy works while the temporary signing key of its issuer is live, at most 12 hours, and a recovery for 24 hours.",
  "The approval dialog shows the name the link holder chose, the label of the invite and the grants. For a recovery it says to approve only if you know that the user did this. The signature of the approver covers a digest of the keys of the candidate, which the browser takes from the primary and shows to nobody. Neither side is shown a fingerprint of the new key, so the administrator and the real user have nothing to compare. Whoever redeems the link first is what the administrator approves, and in a recovery the account can be a cluster administrator.",
  [("frontend-rust/src/components/userLinks.js:217-243", "what the approval dialog shows"),
   ("frontend-rust/src/pages/linkLanding.js:73-76", "the link holder sees no fingerprint"),
   ("frontend-rust/core/src/signing.rs:80-102", "the browser signs the keys the primary lists"),
   (E + "verifier/admission.rs:289-309", "the approval covers a digest of the active keys of the candidate")],
  "Show a short fingerprint of the admitted key on both the landing page and the approval dialog.",
  "Reduced after the review: a pinned worker accepted an unsigned invite redemption by default. A redemption now always needs a proof by the registered key of the copy.",
  id="R-25")

f("The IPv4 pair of a container is its deployment id modulo 8,192, so two deployments on a node can share an address",
  "Material", "Exceptional", "Medium", NEW, AREA,
  "Two deployments on one node whose ids differ by a multiple of 8,192. Ids are sequential and never reused.",
  "The /30 of a container is derived from `deploymentID & 0x1FFF`, and the code's own comment notes that ids collide modulo 8,192. No conflict check runs before the address is added. Return traffic and an IPv4 port forward of one deployment would then reach the other. Builds use an id that is 8,191 modulo 8,192, so deployment 8,191 collides with every build.",
  [(G + "lib/network/v4.go:35-48", "`deploymentID & 0x1FFF`"),
   (G + "lib/network/manager_linux.go:122-130,179-180", "no conflict check"),
   (G + "lib/network/manager.go:476-500", "the id that builds use")],
  "Allocate the pair from the free pairs of the node, or refuse a pair that is in use.",
  "Unconfirmed: the collision is in the code; what the kernel does with it is inferred.",
  id="R-27")

f("A workload reaches the node's own listeners, the link-local metadata address and the node's LAN",
  "Material", "Exceptional", "Medium", NEW, AREA,
  "Code in a container, or deployment create or update in one space. It matters on a node with a cloud instance role, or with an unauthenticated service on the node or its LAN.",
  "The input chain and the drops for private and link-local ranges exist for build veths only. A workload's egress is masqueraded to any destination outside the container ranges, and a network policy has no egress or host term. A container can connect to 169.254.169.254, to the node's LAN address and to LAN hosts.",
  [(G + "lib/network/filter.go:164-175,182-213", "the input filter and the range drops are for builds"),
   (G + "lib/network/nft_linux.go:500-545", "workload egress is masqueraded to any destination")],
  "Give workloads the input drop that builds have, allowing only what a workload needs from the host. Drop link-local, and private ranges by a cluster setting.",
  id="R-28")

f("The key of an ACME certificate stays valid for a node that no longer publishes the hostname, and the primary records any chain reported",
  "Material", "Exceptional", "Medium", NEW, AREA,
  "A worker that is, or was, the publisher of a hostname, with a network position between clients and that hostname.",
  "The node that starts an issuance generates the key and registers the certificate. When that node is evicted or the deployment moves, the next publisher is given the same key and chain, and nothing revokes or replaces it: renewal is due at two thirds of the lifetime, and a change of publisher starts no new attempt. The former publisher keeps a valid key until expiry. Separately, a reported certificate is checked for its validity window, canonical form, leaf hostname and a size of 64 KiB, not for its issuer or lifetime, so a compromised initiator can register a self-signed chain valid for decades, and the hostname serves it until an operator steps in.",
  [("rust/crates/application/src/certificate.rs:95-112", "`matches_report`: window, form and hostname"),
   (E + "operators/certificates/reports.rs:96-192", "the initiator registers certificate and key"),
   (E + "operators/certificates/routes.rs:82-121", "the last issued attempt goes to the current publisher")],
  "Start a new attempt when the publisher that generated the key stops publishing or is evicted, and bound the accepted lifetime.",
  id="R-29")

f("The public and member listeners share the socket and accept counts of an address block",
  "Material", "Exceptional", "Medium", NEW, AREA,
  "A workload on a node, whose connections leave through the node's address, or any host in the same /24 as worker nodes.",
  "The connection count and the accept bucket of an address block are one value for both listeners, taken before TLS. A container that connects to the primary's public port in a loop keeps the block's accept bucket empty, or holds its 256 sockets with idle HTTP/2 connections. A worker in that block that has to reconnect to the member listener is then closed at accept. The caller cannot cause the reconnect; it bites at a primary restart, an upgrade or a certificate renewal. The credential bucket is shared in the same way.",
  [(R + "admission.rs:61-66,183-203", "one count and one bucket per block, over all listeners"),
   ("rust/crates/edge/src/web.rs:289", "the public listener's accept"),
   ("rust/crates/edge/src/cluster.rs:123", "the member listener's accept, on the same state")],
  "Keep the per-block counts per listener, and return the member listener's allowance to a block once its client certificate has verified.",
  id="R-30")

f("The backup is the block log in the clear",
  "Material", "Exceptional", "Medium", KNOWN, AREA,
  "Read access to the backup bucket; a network position when the endpoint is `http://`; or a session with `cluster.configure` that is not a cluster administrator and points the backup at an endpoint it runs.",
  "The backup uploads raw byte ranges of the block log, with no encryption or signature of its own. A reader gets the metadata of every space, plain values, deployment specifications, user names, the hashes of session tokens, the control sequence with the public keys of every principal, and the recovery copies of the guard key and of the scope keys, which only the recovery keys of the wrapping recipients open (the first Informational item). Secret values stay sealed. No link can be redeemed from the log: an invite, a recovery and each copy of a link are stored with a public key, and the private key of a copy is never in the log. A self-hosted settings update needs `cluster.configure` only, so a holder of it who is not otherwise a cluster administrator can read plain values and specifications of spaces they have no grant in. Any S3 endpoint is accepted, including `http://`.",
  [("rust/crates/backup/src/lib.rs:213-227", "raw log bytes are uploaded"),
   ("rust/crates/application/src/assets/s3.rs:48-52", "the endpoint is used as configured, any scheme"),
   (E + "permissions/writes.rs:247-250", "a settings update needs `cluster.configure`"),
   ("datamodel/entities/core/agent_session_invite_key.dm, node_invite_key.dm", "a copy of a link is stored as a public key")],
  "Encrypt backup objects under a key that the bucket never holds, for example a key of the leader scope, and refuse an `http://` endpoint that is not loopback.",
  "Reduced after the review: the log held password hashes, the redeemable keys of user invites and recoveries, and the link keys of agent session invites and node invites in bearer form.",
  id="R-31")

f("Under verified writes the content of an asset is registered by the leader, and the signature of the user does not name its digest",
  "Material", "Exceptional", "Medium", NEW, AREA,
  "A compromised primary in a verified-writes cluster, at the time of an upload.",
  "The registration of an asset content is authored by the primary with a digest the primary computed, and a verifier asks only that the leader authored it. The page hashes the bytes it sends and refuses a reply that states another SHA-256 or size, but it compares with the reply of the primary and not with the registered record, and the user-signed `Asset` holds the content id only. The primary can answer the expected digest, store other bytes and register their digest; the user then signs an asset that names them. After registration the content is fixed, so the swap is possible only at upload.",
  [(E + "assets.rs:170-222", "the primary authors the registration with its own digest"),
   ("frontend-rust/src/lib/assetContent.js:28-35", "the page compares the digest in the reply of the primary"),
   ("rust/crates/datamodel/src/partitions.rs:365-371", "the signed `Asset` holds `content_id` only")],
  "Put the digest in the signed asset, or have the client read the registered content record and compare its digest before the claim.",
  "Likely: the worker's use of the digest was not traced. The review said the browser compared no digest; it compares with the reply.",
  id="R-32")

# ---------------------------------------------------------------- Low

LOW = [
    ("R-33", "Within its write budgets one member can add about 63 MiB of messages a day to the append-only log, about 210 MiB on disk in the worst case, and evicting the node does not give the space back", "Limited / Restricted", "rust/crates/application/src/limits.rs:103-134", READ),
    ("R-34", "The identity of the law that refuses an address reference of a deployment write tells a scoped author whether a deployment id exists, its space and whether its networking is virtual", "Limited / Restricted", E + "validation/deployment.rs:444-459,491-495", AREA),
    ("R-35", "`Subscribe` tells any authenticated session, with or without grants, when any series changes", "Limited / Restricted", R + "dispatch.rs:428-432", AREA),
    ("R-36", "Any worker may ask for Entities mode and is then sent the unredacted core history of every space (names and specifications, no secret value or link key)", "Limited / Restricted", R + "drains.rs:123-147", READ),
    ("R-37", "A deleted secret, and every older version of a live one, stays revealable to a holder of `secret.reveal` in the space", "Limited / Restricted", E + "permissions.rs:375-388", AREA),
    ("R-38", "Changing a secret's value in the browser repins deployment environment variables only, so an ingress keeps serving the old certificate and key", "Limited / Restricted", "frontend-rust/src/pages/secrets.js:198-202", AREA),
    ("R-40", "One session can hold all 32 transfer slots of the primary, with stalled uploads or downloads", "Limited / Restricted", "rust/crates/application/src/assets.rs:145-150", AREA),
    ("R-41", "A log query has no cap on its time range and no deadline or cancellation on the worker", "Limited / Restricted", "rust/crates/worker-logs/src/logs.rs:167-270", AREA),
    ("R-42", "Deployment history is unbounded and is built on the engine thread", "Limited / Restricted", E + "history.rs:77-109", AREA),
    ("R-43", "Replies of the object store are read into memory without a bound", "Limited / Exceptional", "rust/crates/application/src/assets/s3.rs:193-224", AREA),
    ("R-44", "A node bounds its log store by age only, and has no cap on the volume data a workload writes", "Limited / Restricted", "rust/crates/worker-logs/src/logs/collector.rs:457", AREA),
    ("R-45", "Workload containers have no pids limit; memory and CPU limits apply only where the deployment states them", "Limited / Restricted", G + "lib/engine/ctrd/cgroups.go:28-79", AREA),
    ("R-46", "The repository resolver on the node accepts a local path, `git@` and any HTTP host; git runs as root on the host", "Limited / Restricted", G + "lib/repo/git/gitmanager.go:78-97", AREA),
    ("R-47", "A port forward or a passthrough ingress can take a port above 1023 that a host service uses", "Limited / Restricted", E + "validation/deployment.rs:329-342", AREA),
    ("R-48", "On resuming a readiness listener the reconciler changes the socket's mode by path, inside a directory the container can write", "Limited / Exceptional", G + "lib/engine/runner/container.go:1165-1174", AREA),
    ("R-49", "A registry can point the node's image pull at internal addresses (bearer tokens are no longer forwarded)", "Limited / Restricted", G + "lib/engine/ctrd/client.go:113-128", "Area review, unconfirmed"),
    ("R-50", "An evicted node keeps volumes, logs, repository checkouts and its live WireGuard device", "Limited / Exceptional", G + "app/secondary/reconciler/eviction.go:23-40", AREA),
    ("R-51", "A bearer node invite with an `http://` origin sends the invite key and fetches the first binaries in the clear", "Limited / Exceptional", "rust/crates/worker/src/enrollment.rs:94-97,151-159", "Area review, unconfirmed"),
    ("R-52", "A standby replica and the leader's own recovery check that an author signature is present, not that it is valid, except for control decisions, writes of the root, custody records, revocations and agent signing-key operations", "Limited / Exceptional", E + "control.rs:513-520", AREA),
    ("R-53", "Several leader-only and node operations are checked by shape and not by target under verified writes", "Limited / Exceptional", E + "verifier/operation.rs:227-232,260-275", AREA),
    ("R-55", "Test hooks keep the last log and metric results on `window` after sign-out", "Limited / Exceptional", "frontend-rust/src/pages/logs.js:341", AREA),
    ("R-57", "A member may state any address of the members' family as its underlay, another node's included, and builds on the nodes that peer with it are then kept from that address", "Limited / Restricted", G + "lib/network/filter.go:203-211", READ),
    ("R-58", "The forward chains have policy accept and forwarding is on host-wide, so a node routes a neighbour's traffic that is neither to nor from the container ranges", "Limited / Restricted", G + "lib/network/nft_linux.go:70-81", READ),
]

INFO = [
    ("A change of the root stops new use and does not withdraw what the root could already open. The log and its backups keep every recovery copy, also one that was retired from the state since. The recovery keys of an earlier wrapping recipient, or the phrase that derives them, with a copy of the log of that time open the guard versions and the scope keys of that time, the cluster CA key in the leader scope among them, and every secret not replaced since. The owner accepts this as the normal limit of a revocation. After an exposed phrase the order is: replace the signer (`root propose signers`) and the key of each wrapping recipient (`root propose recipient`), which takes effect when the decision is accepted; have the copies sealed to the new key, by the holders of the material or with `root rewrap-recovery`, and retire the earlier copies with `root retire-recovery-copies`; then rotate the guard key (`RotateGuardKey`), the key of each scope (`RotateCustodialKeys`) and the cluster CA (`RotateClusterCa`), and replace the secret values at their source. A copied `node.seed` with the local store of the leader is replaced offline with `root replace-leader-identity`, which makes a new seed on the machine that holds the old one, followed by the same rotations. This was the High finding R-18.", "docs/future-work/control-and-custody.md, Rotation and reconciliation"),
    ("A storage or log error on the engine thread ends the thread instead of refusing the one write, so a full disk stops the primary for every space.", "rust/crates/runtime/src/engine_thread.rs"),
    ("Workloads run without a seccomp profile, as root unless the image says otherwise, without a user namespace, with `CAP_NET_RAW` and without `no_new_privileges`. No escape is established. The owner's position is that root in the container is probably acceptable long term on dedicated machines; it is not an accepted position.", G + "lib/engine/ctrd/client.go:323-361"),
    ("`use_host_mounts` is equivalent to root on the node. The protected list is lexical and lacks `/usr`, `/bin`, `/lib`, `/home`, `/opt` and the Nix store. Only `cluster_admin` holds the permission by default.", E + "validation/deployment.rs:19-39,202-213"),
    ("Reveals and certificate checks leave no record, so after a stolen session nobody can say which secrets were read.", E + "permissions.rs:375"),
    ("There is no revocation for cluster certificates. Membership is checked at each use, an evicted node is cut at the block of its eviction, the CA lasts 100 years and leaves one year.", "rust/crates/edge/src/cluster.rs:86-107"),
    ("The passkey signature counter is not read. This is documented.", "docs/engineering/signed-core.md:120-122"),
    ("The process keeps listening after a runtime thread has ended, and an accept error ends the listener and restarts the node.", "rust/crates/primary/src/lib.rs:348-362"),
    ("A client takes the public key of the scope it seals a secret to from the primary, and checks only that the answer names its cluster and the scope.", "rust/crates/client/src/secrets.rs:159-180"),
]

SOUND = [
    ("Edge", "A browser's `Origin` must equal the configured public origin, or the scheme and host of the request where none is configured, and there is no cookie, so a cross-site page cannot use a session."),
    ("Edge", "Static, release and download paths: a segment that starts with a dot is refused, the path is not percent-decoded, and no redirect is built from request data."),
    ("Edge", "Transfer tickets are 256 random bits, single use, bound to tenant, direction and size, and checked again by the engine at claim. Nothing is written before approval."),
    ("Edge", "A link check, registration or redemption that is out of form is refused, and the engine keeps serving."),
    ("Edge", "Frame handling: no allocation from a length prefix, bounded varints and recursion, capped fragments, exchange id reuse closes the tunnel."),
    ("Cluster", "Member identity comes from mutual TLS under the tenant's CA. A node certificate is client-auth only, so a node cannot act as the primary or as another node."),
    ("Cluster", "An evicted key is refused, and its open tunnel ends at the block of the eviction."),
    ("Cluster", "Only the threshold of root signers replaces the cluster CA: a grantee cannot change the cluster identity, and a fingerprint that the cluster held before is refused for good. A member is recognised by its own key in the state, so a certificate under the CA for another key opens no member tunnel. A worker takes a new certificate only with a control sequence that verifies from its trust pin, the cluster ID or a control checkpoint, holds the decisions it already accepted and ends at the CA fingerprint of that certificate."),
    ("Sessions", "An open stream ends at expiry, and a block that changes a user, session, instance, node or service account re-checks every bound tunnel."),
    ("Sessions", "An agent's stream no longer carries its owner's other agent sessions or a pickup secret."),
    ("Sign-in", "Sign-in with a key or a passkey answers an unknown name, a wrong key and an inactive user alike, after the signature is verified. Every remaining credential is a key or a random secret, none chosen by a person."),
    ("Accounts", "A user adds or revokes a permanent key only with a proof by a live permanent key, in both modes, and can change only the name of their own record."),
    ("Signed core", "A signed proposal names its operation, its tenant and a nonce, and covers every mutation in order. A signature made for one operation is not accepted under another, and a replay inside the 300 second window is refused."),
    ("Signed core", "A revoked key, session, invite or recovery cannot return to active, and none of them can be deleted."),
    ("Signed core", "The leader alone cannot leave verified writes: the verification policy changes only in a control decision that the threshold of root signers signs, and a grantee cannot change it. Every engine has a control state from its founding block, and a block with no control state before it is refused."),
    ("Access", "There are no permission wildcards, so a rule does not silently gain a new permission."),
    ("Access", "There is no server-side move preview, and deployment names that collide as DNS labels are refused within a space."),
    ("Access", "A link holder can only open an enrolment request, an agent request or a signed redemption, and a redemption must equal the one the primary computes. An agent cannot approve, create or extend its own access, and a workload cannot act as a service account other than the one its pinned deployment names."),
    ("Secrets", "Every plaintext path passes one gate. Sealed fields are stripped from viewers. A custodial ciphertext is bound to its secret and operation. A scoped session with view and no reveal gets no ciphertext."),
    ("Secrets", "Key files are created 0600 in 0700 directories, and almost nothing is logged."),
    ("Secrets", "A rotation of the guard key is reserved by an author with `custody.rotate` for the cluster, in a signed write, and no version is reserved while another is pending. Only the leader establishes the version, in a write that holds its recovery copy for the guard recipient in force. A secret write sealed under another version than the newest established one is refused."),
    ("Root", "A control decision needs the signatures of the threshold of root signers of the state before it, each signer counted once, or the signature of one grantee whose permissions cover the whole decision. A change of root signing also needs the threshold of the resulting signers, and their signatures do not count toward the earlier threshold. A write of the root names the control sequence number as its author and binds the control head: it is stale under another head and is refused seven days after its author time. The founding decision has no signature and is authenticated by the cluster ID alone."),
    ("Enrolment", "A node that follows an invite signs the cluster ID, the invite, its signing key, its TLS key fingerprint and its WireGuard key. A verifier checks that signature, and a later report that changes one of the three keys is refused."),
    ("Key transfer", "A principal signs its request for key material with a one-time recipient key, the control head it holds and the entitlement or the standby assignment it acts under. The sender seals the material to that key, bound to the digest of the request. The leader checks the control head, that the node is bound to the principal, that the entitlement covers the scope of the key or that the standby assignment is live, and the signature, before it supplies or relays a request. A custodian gives its share only for a request under its own control head, signed by the principal of an entitlement that covers the scope of the key. A custodian checks the signature of a transfer against the signing key of the sending principal in the control state it verified, and a standby accepts a transfer only under the head of its request and with the signature of the leader."),
    ("Assets", "Asset content is checked against its recorded SHA-256 before the primary serves it."),
    ("Node", "A network attacker, a scoped user or another node cannot state or alter a release or a profile. Release hashes are checked before any execution."),
    ("Node", "The instance session socket binds the identity to the listener and is rate limited; asset and session-socket mounts are read-only."),
    ("Network", "WireGuard only delivers sources in a peer's routed prefixes. Each veth has a source check in both families. Cross-space traffic between containers is dropped unless a policy allows it."),
    ("Network", "Builds cannot reach a host listener, the cluster prefix, the metadata address, loopback or a peer underlay."),
    ("Ingress", "The proxy answers ACME challenges itself; a workload cannot answer one for a hostname. One hostname is one ingress and one deployment."),
    ("Builds", "Git arguments: `--` before the URL, validated refs and flake paths, no transport helper. The GitHub token is in the environment only, scoped to `https://github.com/`, and bearer tokens are not forwarded to other registries."),
    ("Workloads", "Privileged mode, host PID or IPC, sysctls and added capabilities cannot be requested."),
    ("Browser", "No state string reaches an HTML sink. Asset content is never served as a document. Hostile links only show a form."),
]

NOT_REVIEWED = [
    "Nothing was run against a cluster, a node or a listener. Every scenario is from reading the code.",
    "The forward rules of R-07 on a kernel.",
    "In the re-check of 23 December, not read in full: the session rules of the verifier, the grant permissions, the enrolment runtime, the client crate, and the bulk of the migration and history rewrite tools.",
    "In the check of 25 December: every finding outside the root, the control sequence, the keys of the cluster, the transfer of key material and enrolment. Of the control sequence, the key reconciler, the rewrap of recovery copies and assisted recovery, only what the findings and the sound table cite was read.",
    "The restore of a lost leader, a custodian with no node, serving through a distributor and a promotion path for production are not built and were not reviewed. The conversion of an earlier cluster to the control model is not built either: the history rewrite and the migration tools refuse an earlier history.",
    "The `x-wing` crate and the envelope built on it, which have no independent review.",
    "The internals of the materialised state store.",
    "The soundness of the TDH2a proofs.",
    "The log and metric store of a node in full.",
    "The worker's verification in verified-writes mode beyond what the findings cite.",
    "Nix's builder handling with `sandbox = false`, and whether a builder can become root in the build container.",
    "The managed route with many tenants in one process.",
    "The primary migration tool beyond its key handling.",
    "A call-level scan of the reconciler's Go dependencies: only the module-level scan ran on this machine.",
]

CSS = """
:root{--bg:#f7f7f4;--paper:#fff;--ink:#192934;--muted:#50606b;--line:#ccd4d6;--soft:#edf1f3;--accent:#00635b;--link:#07569a;
--critical:#8f1d1d;--critical-bg:#fde0e0;--high:#8a3d10;--high-bg:#ffe9d9;--medium:#655000;--medium-bg:#f5edc9;--low:#2b4a7a;--low-bg:#e4ecf7;--info:#50606b;--info-bg:#e9edef;--code:#eef1f2}
@media (prefers-color-scheme:dark){:root{--bg:#11171d;--paper:#171f26;--ink:#e5ecf0;--muted:#afbec9;--line:#384953;--soft:#212e38;--accent:#7edccc;--link:#96cbff;
--critical:#ffb3b3;--critical-bg:#4d1f1f;--high:#ffbd94;--high-bg:#4a2c18;--medium:#f1d77a;--medium-bg:#3d3414;--low:#a9c6f2;--low-bg:#1f2f48;--info:#afbec9;--info-bg:#27333c;--code:#212e38}}
*{box-sizing:border-box}html{scroll-padding-top:1.5rem}
body{margin:0;background:var(--bg);color:var(--ink);font:15px/1.6 system-ui,-apple-system,"Segoe UI",sans-serif;overflow-wrap:anywhere}
.page{max-width:1240px;margin:auto;padding:40px 28px 96px;display:grid;grid-template-columns:190px minmax(0,1fr);gap:clamp(24px,4vw,56px)}
nav{position:sticky;top:28px;align-self:start;max-height:calc(100vh - 56px);overflow:auto;font-size:13px}
nav strong{display:block;font-size:11px;letter-spacing:.12em;text-transform:uppercase;color:var(--muted);margin-bottom:10px}
nav a{display:block;padding:4px 0;color:var(--ink);text-decoration:none}nav a:hover{color:var(--accent)}
a{color:var(--link);text-underline-offset:3px}
h1{font-size:clamp(28px,4vw,40px);line-height:1.12;letter-spacing:-.02em;margin:6px 0 14px}
h2{font-size:22px;line-height:1.25;margin:52px 0 14px;padding-top:18px;border-top:1px solid var(--line)}
h3{font-size:16px;line-height:1.4;margin:0 0 6px}
h4{font-size:11px;letter-spacing:.09em;text-transform:uppercase;color:var(--muted);margin:14px 0 4px}
p{margin:0 0 12px}ul{margin:0 0 12px;padding-left:20px}li{margin-bottom:5px}
.eyebrow{font-size:11px;letter-spacing:.14em;text-transform:uppercase;color:var(--accent);font-weight:700}
.lede{font-size:17px;max-width:860px}
.meta{font-size:13px;color:var(--muted);margin-bottom:22px}
code{font:12.5px/1.5 ui-monospace,SFMono-Regular,Consolas,monospace;background:var(--code);padding:1px 4px;border-radius:3px}
.counts{display:grid;grid-template-columns:repeat(auto-fit,minmax(120px,1fr));gap:10px;margin:22px 0;max-width:800px}
.count{background:var(--paper);border:1px solid var(--line);border-radius:8px;padding:12px 14px}
.count b{display:block;font-size:28px;line-height:1.1}.count span{font-size:12px;color:var(--muted)}
.count.critical b{color:var(--critical)}.count.high b{color:var(--high)}.count.medium b{color:var(--medium)}.count.low b{color:var(--low)}.count.info b{color:var(--info)}
.wrap{overflow:auto;border:1px solid var(--line);border-radius:8px;background:var(--paper)}
table{width:100%;border-collapse:collapse;font-size:13px}
th{text-align:left;font-size:11px;letter-spacing:.07em;text-transform:uppercase;color:var(--muted);background:var(--soft);padding:8px 12px;white-space:nowrap}
td{padding:7px 12px;border-top:1px solid var(--line);vertical-align:top}
td.id{white-space:nowrap;font-variant-numeric:tabular-nums}td.nw{white-space:nowrap}
.badge{display:inline-block;font-size:11px;font-weight:700;line-height:1.4;padding:2px 8px;border-radius:4px;white-space:nowrap}
.badge.critical{background:var(--critical-bg);color:var(--critical)}.badge.high{background:var(--high-bg);color:var(--high)}.badge.medium{background:var(--medium-bg);color:var(--medium)}
.badge.low{background:var(--low-bg);color:var(--low)}.badge.info{background:var(--info-bg);color:var(--info)}
.tag{display:inline-block;font-size:11px;line-height:1.4;padding:2px 7px;border-radius:4px;border:1px solid var(--line);color:var(--muted);white-space:nowrap}
.finding{background:var(--paper);border:1px solid var(--line);border-radius:10px;padding:20px 22px;margin:0 0 16px;scroll-margin-top:16px}
.finding .head{display:flex;flex-wrap:wrap;gap:8px;align-items:center;font-size:12px;color:var(--muted);margin-bottom:8px}
.finding .head .fid{font-weight:700;color:var(--ink);font-variant-numeric:tabular-nums}
.finding p{font-size:14px;max-width:940px}
.finding ul.ev{list-style:none;padding:0;font-size:13px}.finding ul.ev li{margin-bottom:4px}
.note{font-size:13px;color:var(--muted);border-left:3px solid var(--line);padding-left:12px;margin-top:12px}
.callout{background:var(--soft);border-left:3px solid var(--accent);border-radius:0 6px 6px 0;padding:12px 16px;margin:14px 0;font-size:14px;max-width:900px}
footer{margin-top:56px;font-size:12px;color:var(--muted)}
@media (max-width:860px){.page{grid-template-columns:minmax(0,1fr);padding:24px 16px 72px}nav{position:static;max-height:none}.counts{grid-template-columns:repeat(2,minmax(0,1fr))}}
@media print{nav{display:none}.page{display:block;padding:0}body{background:#fff;font-size:10pt}.finding{break-inside:avoid}}
"""


def t(text):
    out = html.escape(text, quote=False)
    return re.sub(r"`([^`]+)`", r"<code>\1</code>", out)


def badge(sev):
    cls = {"Critical": "critical", "High": "high", "Medium": "medium", "Low": "low"}.get(sev, "info")
    return f'<span class="badge {cls}">{sev}</span>'


RANK = {"Critical": 0, "High": 1, "Medium": 2}


def main(out):
    F.sort(key=lambda x: (RANK[x["sev"]], x["id"]))
    for x in F:
        x["planned"] = PLANNED.get(x["id"], "")
    critical = [x for x in F if x["sev"] == "Critical"]
    high = [x for x in F if x["sev"] == "High"]
    medium = [x for x in F if x["sev"] == "Medium"]
    low = [dict(id=i, title=a, rating=b, ref=c, status=d) for i, a, b, c, d in LOW]
    p = []
    w = p.append
    w('<!doctype html>\n<html lang="en">\n<head>\n<meta charset="utf-8">')
    w('<meta name="viewport" content="width=device-width, initial-scale=1">')
    w('<meta name="color-scheme" content="light dark">')
    w('<title>Security audit of the Rust implementation · OpenDeploy</title>')
    w(f"<style>{CSS}</style>\n</head>\n<body>\n<div class=\"page\">")
    w('<nav><strong>Contents</strong>'
      '<a href="#summary">Summary</a><a href="#method">Scope and method</a><a href="#table">All findings</a>'
      + ('<a href="#critical">Critical</a>' if critical else "") +
      '<a href="#high">High</a><a href="#medium">Medium</a><a href="#low">Low</a><a href="#info">Informational</a>'
      '<a href="#dependencies">Dependencies</a><a href="#sound">Found sound</a><a href="#limits">Not reviewed</a></nav>')
    w("<main>")
    w('<div class="eyebrow">OpenDeploy · Security review</div>')
    w("<h1>Security audit of the Rust implementation</h1>")
    w('<p class="meta">Reviewed 18 December 2026 at <code>01135b7b</code> (v0.0.666) · Checked again 23 December 2026 '
      'at the head of <code>main</code>, the commit after v0.0.666 · Findings on keys and control checked 25 December 2026 against the working tree · Severity by the '
      '<a href="../../engineering/security-severity.md">severity guidance</a>, version 4</p>')
    w('<h2 id="summary" style="border:0;margin-top:0;padding-top:0">Summary</h2>')
    w(f'<p class="lede">{t("No path was found that gives an unknown network caller control of the cluster. The worst outcome that needs no account is that new connections of users and agents are refused.")}</p>')
    w('<div class="counts">'
      + (f'<div class="count critical"><b>{len(critical)}</b><span>Critical</span></div>' if critical else "") +
      f'<div class="count high"><b>{len(high)}</b><span>High</span></div>'
      f'<div class="count medium"><b>{len(medium)}</b><span>Medium</span></div>'
      f'<div class="count low"><b>{len(low)}</b><span>Low</span></div>'
      f'<div class="count info"><b>{len(INFO)}</b><span>Informational</span></div></div>')
    w("<ul>")
    for line in [
        "An unknown caller with addresses in 8 or more address blocks can keep new users and agents from connecting (R-02). Signed-in tunnels keep working.",
        "One compromised worker is given the whole GitHub token (R-11).",
        "Five High findings are limits the design notes already state: the cluster-wide GitHub token, uploads without a quota, the root phrase reaching the browser page, restore without authenticity and unsigned releases.",
        "The root of a cluster is a set of signers with a threshold in the control sequence, and the primary holds no secret of the root. Custody of a key follows an entitlement that a control decision grants, and the admission of a node grants none. A root signer, a wrapping recipient, the guard key, the key of each scope and the cluster CA can each be replaced by a decision or an operation of their own. What an earlier root could already open is listed under Informational with the order of replacement.",
        "Passwords are gone, and with them the findings about guessing and hashing them. A user's core write and a change of a permanent key need a signature in both modes. An agent session begins with a request that the key of an agent invite signs, and the unsigned core write of an agent is refused in both modes.",
        "No script injection path was found in the browser, and no way for the leader alone to leave verified writes.",
    ]:
        w(f"<li>{t(line)}</li>")
    w("</ul>")
    w(f'<div class="callout">{t("Nothing was run against a cluster or a node. Every finding is from reading the code. The status of a finding says how far it was checked at the review: Read twice means the cited code was read again after the area review; Area review means it was read once. On 23 December every finding was read once more against the current tree.")}</div>')

    w('<h2 id="method">Scope and method</h2>')
    for para in [
        "In scope: the Rust crates and the replay database under `rust/`, the Go reconciler under `rust/reconciler` that a Rust node runs, the browser client and its WASM core under `frontend-rust/`, the specification under `datamodel/` for intent, and the release workflow. Out of scope: the Go primary under `backend/` and its browser client.",
        "The design was reviewed from scratch in ten areas: the network edge, authentication, authorization, the signed core, secrets and custody, the cluster protocol, the node as a host, the reconciler, the data paths outside the state stream, and the browser. Each area worked out its trust boundaries from the code and asked what each attacker position reaches beyond its documented authority. The titles of the earlier report's findings were used as a cross-check afterwards.",
        "The baseline is the one of the severity guidance: a privately administered cluster of one organisation, trusted cluster and host administrators, a node agent that runs as root, and dedicated machines with no other local users. The accepted positions AP-1 to AP-4 are not filed as findings.",
        "Ratings follow the matrix as written. The earlier report rated chunk records and the GitHub token Medium, where Material impact with Restricted opportunity gives High. Each such finding names the earlier rating.",
        "The review read tree `01135b7b`. On 23 December every finding, every row of the sound table and the changes since the review were read against the head of `main`, the commit after v0.0.666. That commit removes passwords, makes the listing of administrators by the root a signature, requires signed user links in both modes and continues the unified write history. The text and the line references of each finding are from that tree. R-57 is from that check.",
        "On 25 December the findings that concern the root, the keys of the cluster, the transfer of key material and enrolment were read against the working tree, twice. The first check followed the key design: one seed for the keys of a node, every secret sealed by its writer to the key of its scope, and versions of the guard key. The second followed the control sequence: signed decisions with a materialised control state, the root as signers with a threshold, custody by entitlement, wrapping recipients and the `root` commands for several signers. R-14, R-15, R-31 and R-52 were reworded, and R-36 and R-53 name the lines of that tree. R-09, R-19, R-20 and R-22 no longer exist. The admission of a node grants no custody, and a holder gives a key only to the principal of an entitlement that covers its scope. An agent session begins with a signed request. The root key and its unlock are gone. Six rows of the sound table are from that check: the cluster CA, verified writes, the guard key, the root, enrolment and key transfer. The other findings keep the text and the line references of 23 December.",
        "A fix removes its finding from this report, and ids are not reused: a missing id is a finding that was fixed, or whose behaviour no longer exists.",
        "A finding marked Planned is one the project has decided to address by later work. The finding says what that work is.",
        "Each finding has a kind. New: not in the earlier report or the design notes. Design decision: the behaviour is in the specification or a crate's own documentation. Known limit: the design notes or the areas of work already state it.",
    ]:
        w(f"<p>{t(para)}</p>")

    w('<h2 id="table">All findings</h2>')
    w('<div class="wrap"><table><thead><tr><th>Id</th><th>Severity</th><th>Finding</th><th>Kind</th><th>Status</th></tr></thead><tbody>')
    for x in F:
        w(f'<tr><td class="id"><a href="#{x["id"]}">{x["id"]}</a></td><td>{badge(x["sev"])}</td>'
          f'<td>{t(x["title"])}</td><td class="nw">{x["kind"]}</td>'
          f'<td class="nw">{t(x["status"])}{" · Planned" if x["planned"] else ""}</td></tr>')
    for x in low:
        w(f'<tr><td class="id"><a href="#low">{x["id"]}</a></td><td>{badge("Low")}</td>'
          f'<td>{t(x["title"])}</td><td class="nw"></td><td class="nw">{t(x["status"])}</td></tr>')
    w("</tbody></table></div>")

    for sev, items in (("Critical", critical), ("High", high), ("Medium", medium)):
        if not items:
            continue
        w(f'<h2 id="{sev.lower()}">{sev}</h2>')
        for x in items:
            w(f'<article class="finding" id="{x["id"]}">')
            w(f'<div class="head"><span class="fid">{x["id"]}</span>{badge(x["sev"])}'
              f'<span>{x["impact"]} / {x["opp"]}</span><span class="tag">{x["kind"]}</span>'
              f'<span class="tag">{t(x["status"])}</span>'
              + (f'<span class="tag">Earlier: {t(x["earlier"])}</span>' if x["earlier"] else "")
              + ('<span class="tag">Planned</span>' if x["planned"] else "") + "</div>")
            w(f'<h3>{t(x["title"])}</h3>')
            w(f'<h4>Starting access</h4><p>{t(x["who"])}</p>')
            w(f'<h4>What happens</h4><p>{t(x["what"])}</p>')
            w('<h4>Evidence</h4><ul class="ev">')
            for ref, note in x["ev"]:
                w(f"<li><code>{html.escape(ref)}</code> {t(note)}</li>")
            w("</ul>")
            w(f'<h4>Direction of a fix</h4><p>{t(x["fix"])}</p>')
            if x["planned"]:
                w(f'<h4>Planned</h4><p>{t(x["planned"])}</p>')
            if x["note"]:
                w(f'<p class="note">{t(x["note"])}</p>')
            w("</article>")

    w('<h2 id="low">Low</h2>')
    w('<div class="wrap"><table><thead><tr><th>Id</th><th>Finding</th><th>Rating</th><th>Reference</th><th>Status</th></tr></thead><tbody>')
    for x in low:
        w(f'<tr><td class="id">{x["id"]}</td><td>{t(x["title"])}</td><td class="nw">{x["rating"]}</td>'
          f'<td><code>{html.escape(x["ref"])}</code></td><td class="nw">{t(x["status"])}</td></tr>')
    w("</tbody></table></div>")

    w('<h2 id="info">Informational</h2>')
    w('<div class="wrap"><table><thead><tr><th>Observation</th><th>Reference</th></tr></thead><tbody>')
    for text, ref in INFO:
        w(f"<tr><td>{t(text)}</td><td><code>{html.escape(ref)}</code></td></tr>")
    w("</tbody></table></div>")

    w('<h2 id="dependencies">Dependencies and build</h2>')
    w('<div class="wrap"><table><thead><tr><th>Set</th><th>Result</th></tr></thead><tbody>')
    for a, b in [
        ("Scans", "The scans ran on 18 December and were not run again. Since then `bip39`, `bitcoin_hashes`, `hex-conservative` and `arrayvec` were added to both Rust sets and `zeroize_derive` to the WASM core, and no version changed. The npm packages and the Go modules are unchanged."),
        ("Rust workspace, 388 crates", "No known vulnerability (`cargo audit`, on the 383 crates of the review). `chrono` 0.4.46 is flagged unmaintained."),
        ("Browser WASM core, 168 crates", "No known vulnerability, on the 163 crates of the review."),
        ("npm packages of the browser client", "21 advisories, one critical, all reached through `vite` 7.1.7. That is the build tool and dev server; none is in the code the primary serves."),
        ("Go reconciler", "No advisory in its modules. `go.mod` states Go 1.27.4, whose standard library has six advisories fixed in 1.27.5. The release workflow builds with the latest 1.27. The call-level scan did not run on this machine."),
        ("`unsafe` Rust", "Denied across the workspace, with one exception: an FFI call that registers a SQLite checksum extension in `rust/db/replay/src/sqlite.rs`."),
    ]:
        w(f'<tr><td class="nw">{t(a)}</td><td>{t(b)}</td></tr>')
    w("</tbody></table></div>")

    w('<h2 id="sound">Found sound</h2>')
    w(f'<p>{t("Attack ideas that the code stops. Several close findings of the earlier report.")}</p>')
    w('<div class="wrap"><table><thead><tr><th>Area</th><th>What holds</th></tr></thead><tbody>')
    for a, b in SOUND:
        w(f'<tr><td class="nw">{a}</td><td>{t(b)}</td></tr>')
    w("</tbody></table></div>")

    w('<h2 id="limits">Not reviewed</h2><ul>')
    for line in NOT_REVIEWED:
        w(f"<li>{t(line)}</li>")
    w("</ul>")
    w(f'<footer>{t("A fix removes its finding from this report in the same change. Ids are not reused, so a missing id is a finding that was fixed or that no longer exists.")}</footer>')
    w("</main>\n</div>\n</body>\n</html>")
    with open(out, "w") as fh:
        fh.write("\n".join(p) + "\n")
    print(len(critical), "critical,", len(high), "high,", len(medium), "medium,", len(low), "low,", len(INFO), "informational")


main(sys.argv[1])
