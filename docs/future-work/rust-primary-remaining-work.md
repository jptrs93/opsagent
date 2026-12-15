# What is left for the Rust primary to be as complete as Go

15 December 2026 · working tree of that day, uncommitted work included.

This note lists what the Go implementation does and the Rust implementation
does not do yet. It is a survey for planning. It is not a design.

## Scope and basis

- **Compared.** The Go primary (`backend/app/primary`, `backend/lib`) and the
  part of the Go node process outside the machine reconciler, against the
  Rust crates under `rust/crates`. The two browser builds (`frontend`,
  `frontend-rust`) and the two test suites (`testing-vms`,
  `testing-vms-rust`).
- **Left out: agreed differences.** These are listed in
  [key-divergences-from-go.md](key-divergences-from-go.md), with the detail
  in [primary-go-divergences.md](primary-go-divergences.md): the tunnel with
  numbered operations, the block log and materialised state, no space 0, the
  dropped endpoints (config export, move preview, node exposure, current
  session), moves for a cluster admin, the deferred workload certificates,
  one release for the worker and the reconciler.
- **Left out: the machine reconciler.** Containers, networking, node
  profiles and ACME on a node stay in the Go binary, which the Rust worker
  runs as a child. That is by design
  ([node-core-and-reconciler-split.md](node-core-and-reconciler-split.md)).
- **How it was read.** From code, READMEs and notes. Nothing was run. Three
  read-only comparisons were delegated to sub-agents. Three of their larger
  claims were checked again by hand: the routes the Rust primary serves, the
  Web UI TLS modes, and the ingress plan.
- **Not read closely.** ACME on the primary, restore, and the approval and
  recovery flows were compared by function and README, not line by line.

## What matches

The scheduler, ACME on the primary, sealing and unlock of secrets with root
key rotation, backup and restore of the log, the chunk archive, queries of
logs and metrics, node invites, enrolment, eviction, node profiles, node
software with self-upgrade of workers, Nix store resets, cluster settings
with their validation, users with passwords, passkeys, invites, approval and
recovery, agent sessions, service accounts and instance sessions.

All 57 client operations have a handler, and 20 cluster operations are
served. Every client call of the Go browser build maps to an operation in
the Rust browser build.

## What blocks the replacement of Go on a live cluster

### Migration of a Go cluster

No tool exists. A migration covers the log (with the write ID crosswalk in
the divergences note), the wraps of the secrets, passkey records, asset
versions and their objects, archive keys, and the conversion of a host from
the two Go services to the one Rust service.

### Access for agents and service-account workloads

The Rust primary serves the tunnel, transfers, a health check and the
downloads (`rust/crates/edge/src`). It has no JSON routes, no agent
instructions (Go: `backend/app/primary/webuihandler/agent_instructions.md`)
and no command-line client. The Rust client (`rust/crates/client`) is a
library. An agent or a workload with an instance session has no way in
without that library.

### Web UI TLS

Only a certificate supplied as files works. Missing:

- the local CA and its download (`/v1/tls/ca.crt`), and the "trust the CA"
  help on the login page;
- a bundle taken from a secret (`tls_cert_pem`);
- ACME for the Web UI.

The settings are stored and unused. Go: `backend/app/primary/webui/server.go`.

### End-to-end verification

`testing-vms-rust` has the same 27 case files and 209 scenarios as
`testing-vms`. Its README states that the complete VM matrix has not been
verified against Rust, and that several cases depend on Go validation
messages, upgrade flows or infrastructure assumptions. Which scenarios pass
is not known.

Covered by the Go suite alone:

- upgrade of the primary through the UI;
- agent-only and proxy-only rollouts;
- pacing against the auth rate limiter;
- installer checks: a second install refused, a dry run, a downgrade that
  the agent reconciles back, real GitHub releases.

## Feature gaps

### Pruning

Pruning and retention are one
[area of work](areas-of-work.md#pruning-and-retention). Until its sprint
nothing is pruned.

The engine keeps every version it has written. A block commits additions
alone (`rust/crates/engine/src/store.rs`), and nothing is removed when an
entity is deleted. The index and the series hash already handle pruned
records.

### Asset content

- No sweep of interrupted uploads or of content that nothing refers to. A
  move of content to `Deleting` is refused.
- No migration of existing content between local storage and S3.
- The asset fields of the backup status are always zero.

Go: `backend/app/primary/domain/assets/reconcile.go`.

### Retention on the worker

Go keeps logs for 30 days and metrics for 90 days. The Rust worker keeps
every chunk (`rust/crates/worker-logs`). Cancelling a running query on the
worker is also open. Whether the logs of the agent's own components reach
the Rust store was not determined.

### Ingress plan

- A listen-address selector is validated and not projected
  (`rust/crates/projection/src/node/topology.rs`, `address: None`).
- Ingress diagnostics never reach the viewer
  (`rust/crates/runtime/src/subscriptions.rs`).

### Sources

Only `https://github.com/` remotes are accepted
(`rust/crates/sources/src/github.rs`). Go uses the git command and accepts
other hosts. Private registries and paging of image tags are missing.

### Releases and installer

- Releases reach the primary by a manual copy into its release directory.
  The release workflow has no Rust build.
- The primary is not upgraded from the Nodes page. The web distribution is
  not upgraded with the binary.
- The installer lacks `uninstall --purge`, `--dry-run`, a `--version`
  download for a primary, `--require-passkey`, `--web-tls-self-signed`,
  `--web-tls-cert-pem-file`, `--passkey-extra-origins` and `--web-hosts`.
- The offline command that makes a new root key
  (`backend/app/primary/rootkey.go`) is missing.

### Refusal detail

A refused write returns no law identity and no field path. The browser
build shows a generic message for those refusals. Detail in a refusal was
deferred by the user, so this is listed and not planned.

### Browser build

Beyond the items above:

- upload progress reports 0 and 100 per cent only;
- the "Received" bytes of the stream status always show 0;
- the restore instructions in Settings are manual steps with placeholders.

A link (user invite, recovery, node invite, agent link) is shown once at
creation and cannot be copied again from a list, because the Rust viewer
redacts link keys. Go shows them again. This follows a Rust choice that the
user has not confirmed.

## Hardening

- **Rate limits.** No limit per address on sign-in, root key or enrolment
  operations. Rust has one global budget of two password-hash jobs.
- **Sessions.** The requesting address and the user agent of a user session
  are left empty. Extra passkey origins are not supported.
- **Process logging.** The Rust primary and worker print a few lines and
  have no structured logging ([logging.md](../engineering/logging.md)).

## Laws

The audit of 14 December
([rust-primary-law-audit.md](rust-primary-law-audit.md)) listed 63 laws as
unenforced or partly enforced. Read again on 15 December: 58 are enforced.

- **Missing.** `ContainerRuntime.command_args_normal`: nothing reads
  `override_command` in the engine.
- **Partial.**
  - `PositiveU32.positive`: not checked for the key version of a `RootKey`
    and of a `SecretKeyslot`.
  - `NonEmptyString.not_empty`: not checked for the email and the password
    hash of a user that an invite creates, nor for strings the host passes
    (password hashes, session handles).
  - `NonEmptyBytes.not_empty`: not checked for the fields of a `RootKey` on
    rotation and of a `SecretKeyslot`.
  - `AssetContent.lifecycle`: the claim is enforced, the deletion is not
    built.
- **Open with the user.** The confirmed findings of the Codex review of
  `datamodel/review/`.

## Not compared

Operation signatures, authenticated block signatures, the final state hash,
shared unlock and checkpointing are stated as outside the Rust build
(`rust/crates/primary/README.md`). They were not compared with Go.

## A possible order

This order is a proposal of the author of this note, not a decision.

1. Run the VM matrix against Rust. It shows which of the 209 scenarios
   fail, and that orders the smaller gaps.
2. Access for agents and workloads.
3. Web UI TLS.
4. Pruning, the sweep of asset content and retention on the worker.
5. Migration of a Go cluster. It is the largest piece and can proceed in
   parallel.
