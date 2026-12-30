# Authentication and access checks

[Access control](../../user-docs/src/routes/design/access-control/+page.svelte)
describes the design. Use the [user and rule reference](../../user-docs/src/routes/reference/user-and-access-rule/+page.svelte)
for grant configuration. This supplement records the target guarantees
outside the model and the implementation paths to check.

## Tunnel sessions

A successful [sign-in](../../datamodel/protocols/client/authentication.dm)
creates a reported [UserSession](../../datamodel/entities/reported/user_session.dm),
returns a bearer and binds the current tunnel. The session names the
permanent [UserKey](../../datamodel/entities/core/user_key.dm) used at
sign-in. The two login paths consume a fresh 32-byte challenge. The
challenge and proof stay out of history.

- `PasskeyLogin` looks up a WebAuthn credential by ID and verifies an
  ES256 assertion against its public key. The user record holds the
  WebAuthn handle. The [public origin](signed-core.md#credentials) in
  cluster settings determines the expected origin and relying party ID.
  Changing the origin revokes every live passkey.
- `KeyLogin` verifies a native Ed25519 or P-256 signature and looks up
  the live credential by username and public key. A WebAuthn credential
  cannot use this exchange.

After a disconnect, `ResumeSession` presents the bearer over TLS.
The [runtime](../../rust/crates/runtime/src/session.rs) checks its
stored digest. The engine checks session status, expiry and owner
before rebinding. Anyone holding a valid bearer can resume. Tunnel
logout clears the binding and subscriptions. Explicit session
revocation invalidates the bearer.

In both modes the leader requires signatures on core proposals from
users, agents, nodes and service accounts. Nodes also sign reports. The [signed write path](signed-core.md#authority-paths)
uses a permanent credential to enable a temporary Ed25519 key or sign
a privileged proposal directly. A passkey signs a separate 48-byte
challenge for each write it endorses. See the
[leader-constructed exceptions](write-paths.md#account-changes) in
`TrustedLeader`.

## What authentication guarantees to the access laws

The primary establishes the [author](../ubiquitous-language.md#identity-and-authority)
before applying the [access laws](../../datamodel/entities/core/authz.dm).
The following checks belong to authentication.

- **A user in a user session.** Sign-in requires proof of a live permanent key. The engine rechecks the account version, active status and key ownership and status when it issues the session. Later requests use the bound, unexpired session until logout or revocation.
- **A user through an agent session.** The connection uses a bearer of an active agent session, within its lifetime measured from activation. A core write requires the agent's signature and the delegated permissions.
- **A service account.** The session socket identifies the instance.
  Its pinned deployment names the account. The owning node signs
  session creation and binds the workload key. The session lasts up
  to twelve hours and ends if the instance reaches Finalized.
- **A node.** The connection proves possession of the TLS key pinned
  for the current member. The member signs node reports, instance statuses,
  ACME submissions and instance-session creation with its signing key.
- **The root.** `RootAdmins`, `RootRecovery` and `RecoveryCopies` verify the signature of one [root signer](secrets.md#the-root) over a fresh challenge bound to the cluster. At least the threshold of the root signers sign the exact `AdmitAdmin`, `RecoverRootAdmin`, `RewrapRecovery` or `RetireRecoveryCopies` proposal locally, in a [`RootWriteProof`](../../spec/index.html#root-write-proofs) over the current control head. A control decision carries its own signatures and reaches the leader through `SubmitControl` from any caller. No operation of the root opens a user session.
- **User invitation or recovery.** A [signed copy](signed-core.md#copies-approval-and-recovery)
  carries the administrator's signed key create. The holder signs the
  redemption locally using the ID returned by key registration. Only
  redemption consumes a use. Both modes require signed user links.
- **Agent pickup.** Keep the bearer prepared at request time. Present the
  separate pickup secret for collection. In both trust modes the agent
  signs activation with its own key. The leader then activates the
  read session in a separate write.
- **Node enrolment.** A [signed node invitation](signed-core.md#node-invitations)
  authorises a pending request. The worker proves possession of its TLS
  key by the certificate request and of its signing key by the enrolment
  signature on the node. A user separately approves membership. A replayed
  certificate request can disclose status and, after approval, the
  node identity, control history and connectivity information. The
  worker still needs the TLS private key to connect.

The [access model](../../datamodel/entities/core/authz.dm) defines
author standing, permissions and delegation. For example, the
[built-in cluster administrator template](../../datamodel/entities/core/authz_grant_template.dm)
does not delegate `cluster_access.manage`. An agent acting for that administrator
needs a separate delegated allow to exercise it. For the permissions
needed to read a snapshot or follow a subscription, see the
[viewer access laws](../../datamodel/protocols/client/state.dm).

For a write, the leader matches the user ID and author kind to the
authenticated connection. User and agent proposals omit the session ID. A mismatch is refused. The [replay rule](../../spec/index.html#replay-protection)
applies to signed and unsigned proposals.

The [account operations](../../spec/index.html#accounts-and-recovery)
let an owner rename their account through `EntityWrites`. The complete
next `UserProfile` preserves the email. A rename leaves `User` and
existing sessions unchanged. An active permanent key must endorse `RegisterUserKey` or
`RevokeUserKey`. Explicit revocation must leave the active user with a
permanent key. A signed recovery replaces the live credentials together.

[Session binding and logout](../../datamodel/protocols/client/tunnel.dm)
are separate from write delegation. Revoking a permanent key disables
delegations under that key. A read session has its own lifetime and
status. Recovery explicitly closes sessions.

## Revocation

The [revocation operations](../../spec/index.html#independent-revocation)
take a complete proposed update. The owner sees both session types,
including their token hashes. An agent sees only its own session.
The credential itself stays out of the log. Reject any change except
the permitted status transition. In either trust mode the authenticated
connection suffices to close a read session. Revoking a signing key or
link is a separate core write. See the [write-path inventory](write-paths.md)
for exceptions and leader-generated records.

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
[copy key checks](../../rust/crates/engine/src/permissions/links.rs)
cover registration and redemption. [Node and agent invitations](../../rust/crates/engine/src/submission/invites.rs)
have their own admission checks. Check link visibility in viewer frames
as well as direct reads.

## The root

Check the [proofs and recovery paths of the root](secrets.md#the-root)
independently of an ordinary user session.

## Agent sessions

Only an [agent invitation](../../datamodel/entities/core/agent_session_invite.dm)
can start a new agent session. Each new link registers a distinct
[copy key](../../datamodel/entities/core/agent_session_invite_key.dm).
The agent can save a link and sign further requests for fresh agent keys
while the invitation remains open. Each accepted request consumes a use. Activation
requires the user's approval. See [agent request and pickup](signed-core.md#agent-request-and-pickup)
for the distinct proofs at each step.

The [agent's signing key](../../datamodel/entities/core/agent_signing_key.dm)
and read session expire and can be revoked independently. Check the
delegated caller against the [effective rules](../../rust/crates/engine/src/permissions/rules.rs).
A migrated active session without a signing key can still read until
expiry or revocation. The agent needs a new signed invitation for write
access.

## Service accounts

A [space account](../../datamodel/entities/core/service_account.dm) belongs
to one space. A cluster account can receive separate grants in several
spaces. A deployment writer needs `cluster_service_account.run_as` for
the specific cluster account, even to detach it or delete the deployment.
Revoking this permission prevents future edits. To remove access from
an existing workload, revoke the grants held by its account.

### The session of an instance

The [session socket](engine.md#the-session-socket-of-an-instance) binds a
request to an assigned instance. Trace [worker messages](../../rust/crates/worker/src/pipe.rs)
and [instance session laws](../../datamodel/entities/core/instance_session.dm)
when changing lifetime or revocation. A service account's permissions
follow its own grants.

For each new session the [workload client](../../rust/crates/client/README.md#service-account-writes)
sends a new Ed25519 public key alongside the hash of its bearer secret.
The node signs the creation of the session with the account and instance
determined by the listener. The client receives the session ID, tenant
digest and typed account reference. The resumed session distinguishes
`Instance` (space) from `ClusterInstance`. Both must match the account
kind and ID returned by the listener. The session ID identifies the signing key in each write proof.
Both modes require a signature on each workload write.
