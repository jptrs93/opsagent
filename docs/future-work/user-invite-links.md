# User keys, sessions, invites and recovery

See [signed core replay](../engineering/signed-core.md) for the Rust
implementation. User and agent read sessions are now reported. The
browser and asynchronous primary support signed administrator creation,
passkey login, deferred signing keys, explicit revocation, user invitations
and recovery. Root rotation and legacy migration
remain open. This note also describes options beyond the implementation.

## User keys

Each `UserKey` in core belongs to one user and has its own ID, label,
creation time and optional revocation time. A user can hold several keys.
Move local credentials out of [User](../../datamodel/entities/core/user.dm).
Each credential is a separate key with one proof type.

| `UserKey` variant | How the user proves control | Delivery |
| --- | --- | --- |
| `WebAuthn` | A passkey or compatible security key produces an assertion | First iteration |
| `PasswordProtected` | The client unlocks a private key locally and signs | Later |
| `External` | An external signer signs for a registered public key | Later |

The same keys support sign-in and enabling writes. Cluster policy can
allow different key types for each. A password protects a key. There
is no separate account password or password hash in the target model.

### What revoking a user key affects

Revoking a `UserKey` immediately disables only the owner's
`UserSigningKey` and `AgentSigningKey` records that name it as their
parent. Other permanent keys, delegations under other credentials and
read sessions keep their own lifetimes. Account recovery explicitly
revokes a wider set.

Admission is a one-time decision. If an administrator approves a new
user and later revokes the credential used for that approval, the new
user, their keys and their grants remain valid. The same applies to
another permanent key the owner registered with that credential.
An outstanding link copy still requires a live issuer on every use.
It fails that check if its signing key is disabled. The parent invite
or recovery record is unchanged.

## Proposed root authority and administrator recovery

### Genesis and rotation

Derive separate keys from one founding recovery code, using a distinct
derivation context for each purpose.

| Key | Purpose |
| --- | --- |
| Control signing key | Sign the founding control statement and authorise control policy changes |
| Administrative signing key (proposed) | Sign administrator creation and recovery |
| Recovery encryption key | Recover custodial private keys or shares |
| Two symmetric recovery keys | Open the recovery slots for `PrimaryMaster` and `Keeper`, one per purpose |

Add an immutable Ed25519 `signing_public_key` to [RootKey](../../datamodel/entities/core/root_key.dm)
alongside `recovery_public_key`. Include a commitment to the initial
`RootKey` in the signed [ControlGenesis](../../datamodel/entities/core/control_record.dm)
statement. A verifier starting from pinned genesis can then authenticate
the first administrative key before accepting any administrator creation.

Under the existing rotation law, a cluster administrator acting in person
can replace `RootKey`, including after loss of the code. This changes the
administrative and recovery keys. The control root remains in force.
Before retiring the founding code, preserve the control signing key or
transfer control under the existing policy. Losing the code without a
separate copy of that key can leave the control policy impossible to change.

### Root-signed operations

The browser registers a new passkey and derives the administrative signing
key locally. The root signs the complete operation, including the exact
new `UserKey`. The recovery code and private key stay on the customer's
device. Neither operation needs a root session.

- **`CreateRootAdmin`** creates an active user, their first `UserKey` and
  their `cluster_admin` grant atomically.
- **`RecoverRootAdmin`** requires an existing cluster administrator in
  `Active` or `RecoveringLocked`. In one operation, revoke previous user
  keys, temporary signing keys and sessions, register the replacement
  `UserKey` and restore `Active`. Preserve the user's ID and grants.
  The root signature supplies approval.

Both operations end with an ordinary passkey sign-in as a separate step.
The [current bootstrap protocol](../../datamodel/protocols/client/bootstrap.dm)
opens a session immediately.

## Sessions

Default **Enable writes when signing in** to on. With it enabled, one
passkey prompt covers sign-in and write access. With it disabled, prompt
again on the first write or when the user explicitly enables writes.
A read-only visit then creates no signing key.

| Request | Result |
| --- | --- |
| Sign in for reads | Create a `UserSession` in the reported stream |
| Sign in with writes | Also create a temporary `UserSigningKey` in core in the same block |
| Enable writes on an existing session | Create a `UserSigningKey` for that session |

Only active users can sign in. To enable writes, prove control of any
active key permitted for writes belonging to the same user. It can differ
from the key used at sign-in. The user's grants still govern each action.

The client generates the temporary pair. For WebAuthn, bind a fresh
challenge to the requested action, cluster and, when enabling writes,
the exact signing key create including its public key and expiry. One
assertion can authorise combined sign-in and write access. A read-only
proof cannot be reused to enable writes.

### Session association and verification

`UserSigningKey` records its ID, `user_id`, authorising `user_key_id`,
`session_id`, public key, creation time, expiry and optional revocation
time. Use the numeric session record ID as its public handle. For combined sign-in, allocate
it before the passkey challenge so the proof covers the association.

When registering a key or accepting a signed write, the primary checks
that the linked session is active and belongs to the same user. It uses
`session_id` to find the keys to revoke. There is no cross-stream
reference law.

Keep the authorising proof in core. An independent verifier checks the
`UserKey` authorisation, signing key validity, [write signature](signed-writes-and-verification.md),
user status and permissions from core alone. It never needs to resolve
`session_id` in the reported stream.

### Expiry and revocation

A signing key expires no later than its read session. For example, a
30-day session could have a 12-hour signing key. Once the key expires,
reads continue and the next write prompts for a fresh key.

### Browser logout

When the user clicks **Log out**, the browser requests revocation of
its own session before clearing local credentials. If it has a live
signing key, it uses that key to sign the revocation. A successful
commit ends the read session in reported and revokes its live signing
keys in core in the same block. A read-only session with no live
signing key needs only the reported update. Separately approved agent
delegations continue until their own expiry or revocation.

Closing a tab, losing the private key or dropping the tunnel sends no
signed revocation. The primary never infers logout. If a live key
exists but the browser has lost it, the bearer alone cannot revoke it.
If the request cannot be signed or its commit cannot be confirmed, tell
the user that server-side revocation is unconfirmed. The user can sign
in again, inspect their active sessions and permanent keys, and revoke
the affected session or credential from there.

The current [tunnel logout](../../datamodel/protocols/client/tunnel.dm)
only clears the connection binding and subscriptions. The browser
uses [explicit session revocation](entity-partitions-and-write-acceptance.md#session-revocation).

Defer cluster settings for maximum session and signing key lifetimes,
mandatory separate write activation and permitted key types for each
action. Cluster policy takes precedence over the user's preference.

## Session-bound invites and user recovery

Keep the parent record as the policy shared by all copies of a link.
Signed invitations and recoveries leave `link_key` empty. Each copy
has a separate public key. The [implemented flow](../engineering/signed-core.md#copies-approval-and-recovery)
records a copy when the holder registers its key. [Node enrolment](../engineering/signed-core.md#node-invitations)
uses the same pattern with `node.enrol` permission.

| Parent | Issuer signs at copy time | Holder signs at redemption |
| --- | --- | --- |
| [NodeInvite](../../datamodel/entities/core/node_invite.dm) | [NodeInviteKey](../../datamodel/entities/core/node_invite_key.dm) create with the CA pin | A pending node including its TLS identifier and signing public key |
| [UserInvite](../../datamodel/entities/core/user_invite.dm) | [UserInviteKey](../../datamodel/entities/core/user_invite_key.dm) create | Locked user creation and initial user key |
| [UserRecovery](../../datamodel/entities/core/user_recovery.dm) | [UserRecoveryKey](../../datamodel/entities/core/user_recovery_key.dm) create with the target user ID | Replacement and revocation of old credentials for the named user |

### Copy link

The issuer's browser generates the pair. Their current `UserSigningKey`
signs a deferred create binding the cluster, operation, parent ID and
public key. Use create ID zero and version one. Bind the parent by ID so
an increment to its use count leaves outstanding copies valid.

Put the signed create and link private key in the URL fragment. The
recipient’s browser or worker signs locally. The primary never
needs the private key. Copying or opening the link writes nothing.

#### Help text beside Copy link

> This copy stops working when your signing key expires or is revoked.
> If the invitation or recovery is still open, you can copy a new link.

### Redeem

The browser calls `CheckSignedLink` with the signed create and generates
the passkey locally. It then submits the issuer’s create with ID zero
through `RegisterLinkKey`. The primary returns the assigned ID once the
key is committed. Repeating this request for the same copy returns the
same ID. The holder signs a separate redemption with that ID and sends
it via `SubmitSignedLink`. An interruption can leave a key in core without
consuming a use. A key stays in core even after expiry or exhaustion.

On every use, check the issuer’s current permission and original signing
key, the holder’s signature, the nonce and the parent’s expiry, revocation
and remaining uses against staged state. A new session cannot extend an
old copy. Only the deferred create can exceed the usual freshness window.

- **User invites** share a use limit across copies. Approval and grants
  remain separate. Approval enables sign-in.
- **User recovery** is single-use across all copies. Before sign-in, the
  recipient creates replacement keys. The recovery key signs those exact
  keys. Record that evidence, mark the parent redeemed, revoke old keys
  and sessions, and set the user to `RecoveringLocked` in the same
  operation. Preserve grants. Administrator approval unlocks the account.

## Agent sessions

Use an agent-generated public key in the pending request. Bind it in one
owner-signed approval with the signing key create. Pickup proves possession
and can return the signed approval with the read bearer. See the
[exchange and revocation rules](../engineering/signed-core.md#agent-request-and-pickup).
Do not transmit an agent private key to the owner or primary.

Moving `AgentSession` to reported requires moving the evidence for write
access out of it first. The [current key](../../datamodel/entities/core/agent_signing_key.dm)
is immutable and refers to that session. The proposed core delegation
records the owner, parent credential, public session identifier, public
key, approval and pickup deadline, expiry, activation and revocation.
An approved key can sign only its own pickup until activated. Core
verifies the owner's endorsement of the exact key and proof of possession.
Checking that it matches the original reported request is the primary's
job unless the request evidence also travels in core. A read-only agent
needs no delegation. See the [operation rules](entity-partitions-and-write-acceptance.md#identity-and-delegation).

## Future work on single sign-on

The first iteration supports passkeys only. Later, the primary could
validate an OpenID Connect response and map the
[issuer and subject](https://openid.net/specs/openid-connect-core-1_0.html#ClaimStability)
to an active user. The engine could issue a read session even if the user
has no local keys. OpenDeploy would still control grants.

An SSO session alone cannot register a key or enable writes. A user with
a key can enable writes as usual. An invite can establish the initial
keys for a new user. For an existing user with no keys, recovery already
provides an administrator-authorised path, though it interrupts read
access until approval.

Where SSO is mandatory, the primary would require a valid SSO read session
before accepting a `UserSigningKey` create. A core verifier can check the
user's signature independently. It must trust the primary to enforce SSO.

Decide how disabling a provider account affects existing sessions and
signing keys.
