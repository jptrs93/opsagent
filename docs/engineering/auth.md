# Authentication and access checks

[Access control](../../user-docs/src/routes/design/access-control/+page.svelte)
describes the design. Use the [user and rule reference](../../user-docs/src/routes/reference/user-and-access-rule/+page.svelte)
for grant configuration. This supplement records the target guarantees
outside the model and the implementation paths to check.

## Tunnel sessions

A successful passkey or password sign-in commits a user session, returns
its bearer and binds the current tunnel. A passkey is a
[UserKey](../../datamodel/entities/core/user_key.dm) record. The primary
finds it by the credential ID of the assertion and verifies the signature
against its public key, and the session names the key. The user record
holds the WebAuthn user handle and no passkey. Subsequent calls use that binding.
After a disconnect, [ResumeSession](../../rust/crates/runtime/src/dispatch.rs)
presents the bearer over TLS. The [runtime](../../rust/crates/runtime/src/session.rs)
checks its stored digest, then the engine checks the session and principal
before rebinding. Resume performs no challenge-response. Anyone holding
a valid bearer can resume. Tunnel logout clears the binding and subscriptions.
Explicit session revocation invalidates the bearer.

The [signed write path](signed-core.md) uses a passkey to enable a
temporary signing key. User and agent sessions are reported records.
The browser asks to revoke its session and live signing keys before
clearing local credentials. Resume still requires the bearer. For accounts
with admitted credentials that bearer alone cannot author core changes.

## What authentication guarantees to the access laws

The primary establishes the [author](../ubiquitous-language.md#identity-and-authority)
before applying the [access laws](../../datamodel/entities/core/authz.dm).
The following checks belong to authentication.

- **A user in a user session.** The request carries the bearer token of a session that is not revoked and has not expired. A session starts only after a proof of a passkey, or of a password while `auth.require_passkey` is off. The proof is checked against one version of the user, and the session starts only if the user is still at that version.
- **A user through an agent session.** The request carries the token of an agent session that is Approved, and the token has not expired.
- **A service account.** The request arrives on the session socket of an instance, which the node gives to that instance alone. The instance is on its node and is not Pending or Finalized, the pinned version of its deployment names the service account, and the session was accepted less than 12 hours ago.
- **A node.** The connection presents the current certificate of the node, issued by the cluster authority, whose key is the key of the node.
- **A root key.** Rust [checks the supplied code](../../rust/crates/runtime/src/root.rs) against the public root and rechecks revocation. For `AdmitAdmin`, the browser derives the signing key locally and proves the exact admission.
- **User invitation or recovery.** A [signed copy](signed-core.md#copies-approval-and-recovery)
  carries the administrator's signed key create. The holder signs the
  redemption locally using the ID returned by key registration. Only the
  redemption consumes a use. Legacy user and node links and
  agent-session invites still present a link credential.
- **Agent pickup.** Present the pickup secret. A pending signing key also requires a signed activation before collection.
- **Node enrolment.** A [signed node invitation](signed-core.md#node-invitations)
  authorises a pending request. The worker proves possession of its TLS
  and signing keys. A user separately approves membership. A replayed
  certificate request may disclose status and the public certificate.
  The worker still needs the TLS private key to connect.

The [access model](../../datamodel/entities/core/authz.dm) defines
author standing, permissions and delegation. For example, the
[built-in cluster administrator template](../../datamodel/entities/core/authz_grant_template.dm)
does not delegate `access.write`. An agent acting for that administrator
needs a separate delegated allow to exercise it. For the permissions
needed to read a snapshot or follow a subscription, see the
[viewer access laws](../../datamodel/protocols/client/state.dm).

For a write, the primary also checks that the header of the event states the author it established: the session and its principal. A write whose header names another author is refused.

A change of credentials (a new password, a new passkey) asks for a fresh proof of the current credentials, checked against the version of the user.

The [tunnel protocol](../../datamodel/protocols/client/tunnel.dm) covers
session binding and logout. [Sign-in](../../datamodel/protocols/client/authentication.dm)
also depends on the authentication settings. When `auth.require_passkey`
is on, a password proof starts no session. The resulting
[UserSession](../../datamodel/entities/reported/user_session.dm) has its own laws.

## Accepted positions

The [security report](../security-reviews/opendeploy-security-report.html#positions)
lists the accepted positions by identifier. Edit the positions in the
[report source](../security-reviews/evidence/findings.py). The
[assessment method](security-severity.md) explains when to cite them.

## Access control

Trace [session binding](../../rust/crates/runtime/src/session.rs) and the
[engine's permission checks](../../rust/crates/engine/src/permissions.rs)
separately. Check writes against pre-write access and subscriptions
against effective access after publication.

## Invites

[Link exchanges](../../datamodel/protocols/client/links.dm) and
[invitation writes](../../rust/crates/engine/src/submission/invites.rs)
cover enrolment and recovery. Check link visibility in viewer frames
as well as direct reads.

## Root key

Check the [root proof and recovery paths](secrets.md#the-root-key)
independently of an ordinary user session.

## Agent sessions

[Agent operations](../../datamodel/protocols/client/agents.dm) distinguish
request, approval, pickup and direct creation. Check the delegated caller
against the [effective rules](../../rust/crates/engine/src/permissions/rules.rs).

## Service accounts

### The session of an instance

The [session socket](engine.md#the-session-socket-of-an-instance) binds a
request to an assigned instance. Trace [worker messages](../../rust/crates/worker/src/pipe.rs)
and [instance session laws](../../datamodel/entities/core/instance_session.dm)
when changing lifetime or revocation. A service account's permissions
follow its own grants.

For signed writes, the [workload client](../../rust/crates/client/README.md#service-account-writes)
sends a new Ed25519 public key alongside the hash of its bearer secret.
The node signs the creation of the session with the account and instance
determined by the listener. The client receives the session ID and tenant
digest. The session ID identifies the signing key in each write proof.
In `VerifiedWrites` a bearer without a signing key cannot author core writes.
