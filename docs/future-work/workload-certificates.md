# Workload certificates

## What exists today

New clusters have an independent workload certificate authority. The primary
stores its root certificate and matching private signing key as encrypted
internal secrets, `internal.workload.ca.cert` and `internal.workload.ca.key`.
[Rust genesis](../../rust/crates/runtime/src/enrollment.rs) seals both in the
bootstrap operation. [Go installation](../../backend/app/primary/domain/pki/material.go)
creates them alongside the primary's cluster credentials. Loading an existing
cluster leaves its keys alone.

Workload certificate issuance is deferred. We removed the deployment mount,
extra names, cluster operation and worker cache. The active clusters have no
deployments using them. Member mTLS, Web UI certificates and ingress ACME
remain independent.

Older Go installations created this CA on the first request. An installation
that never issued a certificate may have no workload CA. When introducing
issuance, provision a missing authority once and preserve existing trust
where the pair already exists.

## Agreed direction

An application should be able to use TLS with the same service or ordinal
name it already uses to connect over the virtual network. A developer should
also be able to deploy an existing server that only knows how to load a
certificate and key from files.

Use one signing operation for both runtime-managed and application-managed
certificates. NetProxy continues to serve [internal DNS](../engineering/networking.md).
The primary has the authoritative assignment and can determine the identities
an instance may use without asking it to prove control of DNS.

1. The consumer generates a key pair locally and signs a certificate signing
   request (CSR). The private key stays with the consumer.
2. The node identifies the instance through its runtime connection, following
   the [instance session pattern](../engineering/engine.md#the-session-socket-of-an-instance).
   The node forwards the CSR and instance identity over its authenticated
   cluster connection. Obtaining a workload certificate requires no service
   account and grants no access to cluster state.
3. The primary checks that the requesting node still hosts an eligible
   instance and verifies the CSR signature. It derives the certificate names
   from the assigned deployment version, space and ordinal. A caller cannot
   supply additional identities.
4. The primary returns the signed certificate and chain. Workloads that
   connect as clients can obtain the public trust bundle independently.

For example, ordinal 2 of `storage` in space 3 would receive
`storage.space-3.internal`, `2.storage.space-3.internal` and its own stable
virtual inbound address. Other ordinals share the service name. Each has
its own key and ordinal identity. A name in the same space alone says
nothing about which deployment owns it.

## How applications use it

| Consumer | Responsibility |
|---|---|
| TLS client | Load the public workload CA bundle and verify the service name. |
| Existing server | Opt into managed files in the deployment spec. The runtime obtains and renews the pair. The application can discover file paths through environment variables. |
| Application managing its own key | Use the same signing operation directly, potentially through a client library. The application controls key storage, renewal and reload. |

For containers, an instance-specific Unix socket fits the existing node
model. A microVM could use a guest agent over vsock to keep keys and managed
files inside the guest. The [runtime transport options](service-accounts.md)
remain open. Keep the request and authorization rules common across runtimes.

## Decisions to make before implementation

- **Protocol and delivery.** Start by evaluating a simple CSR request. Decide
  whether existing clients justify ACME or EST, how to expose the trust
  bundle and which paths and options belong in the deployment spec.
- **Rollout and identity.** Define when standby and draining instances may
  enroll or renew. Account for renames and reuse of a deleted service name.
  Stopping renewal leaves existing certificates valid until expiry.
- **Renewal and availability.** Choose lifetimes and a renewal window that
  allow a primary outage. Decide how long a restart can reuse a valid pair,
  how to replace files consistently and when a server must reload or restart.
- **Trust and scope.** Plan CA rotation and distribution of overlapping trust
  bundles. Begin with server authentication on virtual networks. Revisit
  host networking, managed aliases and client identities when a concrete
  workload needs them.
