# Key divergences of the Rust primary from Go

15 December 2026.

This note lists where the Rust implementation differs from the Go
implementation by intent. A difference listed here is not a gap to close.
What Rust lacks is in
[rust-primary-remaining-work.md](rust-primary-remaining-work.md). Work that
is planned is in [areas-of-work.md](areas-of-work.md).

The list is drawn from
[primary-go-divergences.md](primary-go-divergences.md), which holds the
detail for each endpoint, the cutover checklist and the write ID crosswalk.
It was not checked against the code again for this note. "User" marks a
difference the user decided. The others were chosen while building and are
not confirmed one by one.

## Protocol

- **One tunnel with numbered operations.** A browser opens a WebSocket at
  `/tunnel` and sends operations by number. Go serves one HTTP route per
  call. Rust has no JSON routes.
- **File transfers are separate.** A transfer is a single-use HTTP request
  at `/transfer` with a ticket negotiated on the tunnel.
- **A session is resumed on the tunnel.** `ResumeSession` replaces the login
  check and the current-session call of Go.
- **Passkey steps run inside their exchange.** Go starts the passkey proof
  on a separate route.
- **One state exchange.** A snapshot and a subscription come from the same
  scoped opening.
- **Dropped calls.** Config export, the move preview, node exposure and
  current session have no Rust operation. Their tags are reserved.
- **Workers use separate exchanges.** The worker connects over HTTP/2 with
  cluster mTLS (user). Go sends one `Connect` envelope.

## Storage

- **The block log and the materialised state.** Rust keeps the write log as
  blocks and builds its state from them. Go keeps entity tables in SQLite
  beside the write log.
- **Write identities.** A Rust write names an operation of a partition. Go
  names a group. The crosswalk is in the detail note.
- **Nothing is pruned** (user). Go prunes versions and keeps logs and
  metrics for a fixed time. Pruning and retention are one
  [area of work](areas-of-work.md#pruning-and-retention).
- **Asset content is logged.** Every upload gets a fresh object and an
  `AssetContent` record, which the uploading session claims once. Go shares
  objects by storage key.
- **The archive.** An archived chunk is keyed by tenant, node and digest.
  The worker keeps logs and metrics in SQLite with compressed chunks. The
  format differs from the Go store.

## Model

- **No space 0** (user). A system secret is a secret with no space, under
  the permissions of the cluster.
- **Entity shapes** (user). Selectors are unions, an effect is an enum, the
  version of a deployment is in its source, and the readiness signal is part
  of the Rollover strategy. The list is under
  [Entity shapes](primary-go-divergences.md#entity-shapes).
- **Moves between spaces are for a cluster administrator** (user). Go checks
  separate permissions on the source, the destination and the referrers.
- **Link keys are left out of the viewer state.** A link is shown once, at
  creation. Go shows it again from a list. Not confirmed by the user.

## Nodes

- **One executable and one service.** `opendeploy-node` runs a primary, a
  worker or both. Go installs two services.
- **The Go reconciler is a child of the Rust worker.** Containers,
  networking, node profiles and ACME on a node stay in Go. The worker
  writes the input of the reconciler in the Go form.
- **One release for the worker and the reconciler.** `NodeSoftware.reconciler`
  names it. Go selects the proxy release on its own with `NodeSoftware.net`.
- **Connection observations have their own operation.** Go records them
  under group zero.
- **A drain waits for the sessions that took the withdrawn target.** Go
  compares sequence numbers across every reporting node.
- **Workload certificates are deferred.** Both implementations store the
  workload CA.

## History and queries

- **History is ordered by block, then by write.** Go orders by timestamp.
- **One metrics operation.** It replaces the four metrics calls of Go.

## Stated in the specification, built in neither

- **The settings.** `datamodel/entities/core/system_config.dm` states the
  host of a cluster as a union (a managed host, or a self-hosted cluster
  with its listeners, certificate and backup) and the store of assets and of
  the archive as the store of the host or a bucket of the cluster's own.
  Rust and Go keep the earlier sections. See
  [areas-of-work.md](areas-of-work.md#settings-the-host-and-the-stores).
