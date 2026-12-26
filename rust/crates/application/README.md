# Application services

Each application thread owns its connections and exchanges. The owners
share an `Arc<Services>` and one Tokio runtime with the network edge. The
engine checks access and commits mutations.

## Execution

| Work | Where it runs | Default admission per primary |
| --- | --- | --- |
| Public Git catalog, passkeys, certificates, transfer tickets | Inline on the application owner | One step at a time per owner |
| Remote GitHub and registry queries | Tokio async tasks | Opt in with a discovery limit |
| Archive metadata and custom synchronous Git providers | Tokio async tasks for archives, `spawn_blocking` for synchronous providers | 16 jobs combined via `Services::provider_limit` |
| Asset uploads and downloads | Async HTTP and Tokio file I/O | 32 active transfers via `Services::transfer_limit` |

The [executor](src/work.rs) acquires a permit before dispatch. At capacity
the exchange receives `Busy` immediately. An asset claim at capacity also
returns HTTP 503 before the body is read. Open a fresh exchange to retry.
These budgets are independent of Tokio's runtime-wide blocking thread
limit, which also covers file operations.

[`Services::limits`](src/limits.rs) holds the [admission limits](../../../docs/engineering/primary-networking.md#admission-limits)
of sockets, tunnels, queued openings and request rates.

Inline work returns the next exchange step directly. A dispatched call
receives a single-use `Completion<T>` and a fresh request number. Its
result arrives in the same application inbox as engine replies. The
[exchange owner](../runtime/src/application.rs) decides whether to call the
engine, wait for the client or reply. Logout and disconnect retire pending
results and challenges. Reusing an exchange number cannot revive an old
completion.

Shutdown abandons outstanding exchanges. Running blocking calls may outlive
the primary. The [write contract](../runtime/README.md#write-and-shutdown-contract)
covers the engine's independent sync path.

## Source discovery

The default Git catalog is empty and offline. A host can publish immutable
public snapshots. The mutex is held only while replacing or acquiring a
snapshot. A custom Git provider runs on a Tokio blocking thread unless
it opts into inline execution with `Provider::in_memory`. A private
provider must isolate information by credential.

```rust
use application::{Services, git};
use std::sync::Arc;

let catalog = Arc::new(git::PublicCatalog::default());
let services = Arc::new(Services { git: catalog.clone(), ..Default::default() });
let url = "https://github.com/team/project";
catalog.publish(url.into(), git::Snapshot {
    default_branch: "main".into(),
    branches: [("main".into(), vec![])].into(),
});
let check = git::Check {
    url: url.into(),
    list_branches: true,
    ..Default::default()
};
let result = services.validate_repository(&check, None);
assert_eq!(result.branches.unwrap(), ["main"]);
```

Pass the services to `Runtime::start_with_services`. To enable remote
discovery, install a [Network](src/discovery.rs) before sharing the services.

```rust,no_run
use application::{Services, discovery::Network};
let services = Services {
    network: Some(Network::new(32.try_into().unwrap()).unwrap()),
    ..Services::default()
};
```

The 32 in this example limits concurrent lookups across the process when
all applications share the manager. It uses the shared Tokio runtime,
a reusable HTTPS client and a 30-second overall deadline. Redirects are
disabled. Network calls consume no blocking worker slot.

- `ValidateRepository` checks deployment creation rights. The engine resolves
  a pinned secret and the host opens it. Only canonical GitHub repositories
  can receive that credential. Other Git providers use the snapshot path.
- `DeploymentVersions` takes a deployment ID and optional branch. The engine
  checks view permission and supplies the saved source. The [GitHub client](../sources/src/github.rs)
  resolves a branch tip, lists up to 25 commits, checks an older selection
  for ancestry and checks the requested file at that revision. A branch
  list spanning ten full pages is refused.
- The [registry client](../sources/src/registry.rs) looks up public Docker
  Hub and GHCR tags, up to 1,000 per response. It uses their own token
  endpoints. Private registries, digest references and pagination remain open.
- `Releases` uses the public OpenDeploy repository, up to 50 releases or one
  tag. Binary SHA-256 values come from release asset digests. A recognized
  binary missing its digest makes the result unavailable.

## Credentials and keys

The default [bearer resolver](../runtime/src/session.rs) handles user, agent
and instance sessions. A fresh sign-in returns a new bearer separately from
session metadata. Resumption returns only metadata. The engine rechecks
the account revision, active status and permanent key before issuing a
session. Binding follows publication. The owner checks the signature
on a login challenge inline. It keeps the [challenge](../../../spec/index.html#signing-inputs)
of a root signer, and the engine checks the answer against the root
signers of the control state.

The host builds `Services::passkeys` from the committed public origin
of each cluster. Its hostname is the WebAuthn relying party ID. The
application holds each login challenge for a single proof and checks
a five-minute expiry on use. The credential ID and ES256 public key
live in a [UserKey](../../../datamodel/entities/core/user_key.dm).
A [write assertion](../../../docs/engineering/signed-core.md#what-the-worker-checks)
uses a separate challenge bound to the proposal.

`Host::vault` can supply a [Vault](../auth/src/vault.rs) per tenant.
The vault holds the keys of the node: its seed and the local store with
the guard key versions and the custody material. The cluster holds no
private key of the root, so no request derives one. Persisting the node
seed and unattended startup remain host work. The admission of an administrator by the root
expects the built-in cluster admin grant template at ID 1.

## Assets and certificates

`UploadAsset` and pinned downloads negotiate an HTTP transfer on the
original tunnel. The [owner](../runtime/src/application/transfer.rs)
validates the ticket and requests current authority from the engine.
The HTTP task spools data to disk in bounded chunks. The async
[storage service](src/assets.rs) uses Tokio file operations and shares
an async HTTP client for S3 across the primary. The engine registers
unclaimed content only after storage completes. Downloads verify the pinned size and digest
before delivery.

The default test store is volatile and limited to 16 MiB per object.
Set `Services::assets` to an
`Arc<assets::Directory>` with a dedicated host-controlled root. Each local
file is created exclusively and synced along with its directory before
registration. See [storage and retention](../../../docs/engineering/primary-asset-content.md)
for S3 configuration, recovery and unclaimed objects.

Certificate inspection requires reveal permission. The owner checks the
PEM leaf, matching key, hostname and expiry. Only the result and expiry
reach the peer. This operation does not validate a trust chain.

## Archive targets

Configure a tenant's [Target](src/archive.rs) in `Services::archives`.
Use `assets::ArchiveBucket::new(bucket)` for S3 or `archive::Memory` for
tests. The target signs a direct, single-part PUT with the exact size,
SHA-256 and create-only condition. The member must send the returned
headers. The primary checks the object with an asynchronous HEAD before
confirming the upload. The bucket must support SHA-256 checksum retrieval.
Only a 404 indicates absence. Failed lookups and missing checksums leave
the chunk unconfirmed.

## Cluster certificates

The [cluster PKI](src/pki.rs) uses an Ed25519 CA with a 100-year lifetime
and 365-day leaves. Genesis also creates an independent workload CA. The primary serves the DNS name `primary`. A secondary
has a client certificate. The issuer chooses the extensions and uses only
the verified public key from the signed certificate request (CSR).
Certificates and requests use PEM. Private keys use PKCS#8 PEM.

`Secondary::generate` simulates a new machine with a fresh node seed.
`Secondary::of` derives the same TLS key, identifier and CSR from a
saved seed after restart. `Secondary::accepts` checks the CA against a
given fingerprint, then validity, client purpose and machine identity.
The [worker](../worker/README.md) takes that fingerprint from the
cluster identity of the control sequence it verified from its trust pin,
independently of the certificate response.
