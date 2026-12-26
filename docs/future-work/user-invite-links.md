# User keys, sessions, invites and recovery

See [signed core replay](../engineering/signed-core.md) for the Rust
implementation. User and agent read sessions are reported. Signed
administrator creation, deferred signing keys, explicit revocation,
user invitations and recovery are available in both trust modes.
A [change of the root signers](../../spec/index.html#control-authorisation)
is a control decision in both modes. The history rewrite of the existing
clusters is **planned**.

## User keys

Each [UserKey](../../datamodel/entities/core/user_key.dm) in core belongs
to one [User](../../datamodel/entities/core/user.dm) and has its own ID,
label and status. The log records when the key was created and when it
was revoked. A user can hold several keys. All three variants support
sign-in and write signing.

| `UserKey` variant | How the user proves control | Login operation |
| --- | --- | --- |
| `WebAuthnKey` | A passkey produces an ES256 assertion | `PasskeyLogin` |
| `P256SigningKey` | A native signing API signs with P-256 | `KeyLogin` |
| `ExternalSigningKey` | An Ed25519 signer signs the digest | `KeyLogin` |

A future client could unlock a local private key with a password.
The password would stay on the device. The cluster would see only the
existing public key and its signatures.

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
A registered copy still requires the original permanent credential,
an active user and the user's current permission. Closing the session
or revoking the temporary signing key leaves copies usable.

## Root authority and administrator recovery

The [root signers](../../spec/index.html#control-authorisation) and their
threshold are part of the control state. The cluster ID fixes the
founding signers, so a verifier with a trust pin can authenticate a
write of the root. See [root bundle and phrase](../../spec/index.html#root-bundle-and-phrase)
for the founding and the [key design](key-design.md) for the reasons.

### Root-signed operations

The browser registers a new passkey and derives the signing key of a
root signer from its phrase locally. At least the threshold of the root
signers sign the complete operation, including the exact new `UserKey`,
in a [root write proof](../../spec/index.html#root-write-proofs). A root
of several signers passes the write between them as a file. The phrase
and the private key stay on the signer's device. Neither operation needs
a root session.

- [`AdmitAdmin`](../../datamodel/protocols/client/authentication.dm)
  creates an active user, their first `UserKey` and their `cluster_admin`
  grant atomically.
- [`RecoverRootAdmin`](../../datamodel/protocols/client/bootstrap.dm)
  requires an existing cluster administrator in `Active` or
  `RecoveringLocked`. Revoke their existing keys, register the replacement
  `UserKey` and restore `Active`. The root write proof supplies approval.
  The leader records any session cleanup separately in the same block.

Both preserve a separate sign-in step. `RootAdmins` uses a fresh challenge
signed by one root signer to list recovery targets.

## Sessions

Signing in creates a reported `UserSession`. The browser requests a
separate signature on the first ordinary write to enable an Ed25519
`UserSigningKey`. A read-only visit creates no signing key. Privileged
proposals use a permanent credential directly.

Only active users can sign in. A key used to enable writes may differ
from the key used to sign in. The user's grants still govern each action.
The login challenge and assertion remain transient. A separate
[write assertion](../../spec/index.html#passkey-writes) binds a fresh
16-byte leader prefix to the proposal digest, covering the exact key
create, public key, owner and lifetime.

### Session association and verification

`UserSigningKey` binds an owner, parent credential, public key and
lifetime. The leader checks that the authenticated user and caller
kind match the author. An independent verifier checks the chain of
signatures, permissions and expiry from core alone.

### Expiry and revocation

The user session lasts up to 48 hours from login. A signing key lasts
up to 12 hours from creation. Each expires independently. A new login
can reuse a live key for the same identity.

### Browser logout

Sign-out attempts to revoke the local signing key, then closes the read
session and clears local state. If the first step fails, the user can
revoke the key from another login. Closing a tab or losing a private key
does not produce a revocation.

The current [tunnel logout](../../datamodel/protocols/client/tunnel.dm)
only clears the connection binding and subscriptions. The browser
uses [explicit session revocation](entity-partitions-and-write-acceptance.md#session-revocation).

Defer cluster settings for maximum session and signing key lifetimes,
mandatory separate write activation and permitted key types for each
action. Cluster policy takes precedence over the user's preference.

## Signed invites and user recovery

The parent record holds the policy shared by all copies of a link.
User, agent and node invitations and user recoveries each use
[registered copy keys](../engineering/signed-core.md#copies-approval-and-recovery).
Only the parent holds the lifetime and shared use count.

| Parent | Issuer signs at copy time | Holder signs at redemption |
| --- | --- | --- |
| [AgentSessionInvite](../../datamodel/entities/core/agent_session_invite.dm) | [AgentSessionInviteKey](../../datamodel/entities/core/agent_session_invite_key.dm) create | A request naming a fresh agent public key |
| [NodeInvite](../../datamodel/entities/core/node_invite.dm) | [NodeInviteKey](../../datamodel/entities/core/node_invite_key.dm) create for the registered copy public key | A pending node including its TLS identifier and signing public key |
| [UserInvite](../../datamodel/entities/core/user_invite.dm) | [UserInviteKey](../../datamodel/entities/core/user_invite_key.dm) create | Locked user creation and initial user key |
| [UserRecovery](../../datamodel/entities/core/user_recovery.dm) | [UserRecoveryKey](../../datamodel/entities/core/user_recovery_key.dm) create with the target user ID | Replacement and revocation of old credentials for the named user |

### Copy link

The browser generates a fresh Ed25519 pair. The issuer's current
`UserSigningKey` signs a `RegisterLinkKey` create with ID zero, binding
the parent by ID. The leader records the key under the ordinary time
and nonce rules and returns its assigned ID. No use is consumed.
Share the assigned copy ID and private seed in the URL fragment. An
unused registration remains in core. If the ID is lost, make a new copy.

### Redeem

For a user invitation or recovery the browser signs the redemption
operation ID and copy ID for `CheckSignedLink`. Verify the returned
cluster, registered key and target before preparing the redemption.
On recovery the account includes the WebAuthn handle, which the browser
reuses for a replacement passkey. Sign the fresh redemption proposal with
the copy key and submit it via `SubmitSignedLink`. Recheck authority and
the parent's expiry, revocation and remaining uses against staged state.

- **User invites** share a use limit across copies. Approval and grants
  remain separate. Approval enables sign-in.
- **User recovery** is single-use across all copies. Before sign-in, the
  recipient creates replacement keys. The recovery key signs those exact
  keys. Record that evidence, mark the parent redeemed, revoke old keys
  and set the user to `RecoveringLocked`. The leader records any session
  cleanup as `System.EndSessions` in the same block. Preserve grants.
  Administrator approval unlocks the account.

## Agent sessions

[Agent invitations](../../datamodel/entities/core/agent_session_invite.dm)
can produce fresh URLs and prompts from **Sessions**. A saved link
can request further sessions within the shared expiry and use limit.
Revoking the invitation disables all copies for future requests.

The link key signs a request naming a fresh agent public key. The owner
approves that key with their `UserSigningKey` and the agent signs its
activation. In both trust modes the agent signs subsequent writes and
key revocation. The authenticated connection alone can close the read
session. See [agent request and pickup](../engineering/signed-core.md#agent-request-and-pickup).

## Future work on single sign-on

A future primary could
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
