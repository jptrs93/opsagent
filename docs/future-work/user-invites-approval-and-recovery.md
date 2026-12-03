# User invites, approval and recovery

A design from a discussion on 2026-12-03, built the same day without keys
and without signatures. It replaced the enrol and recovery links of
[user-enrolment-and-passwords.md](user-enrolment-and-passwords.md), which
shipped on 2026-10-23. [auth.md](../engineering/auth.md) states what the
code does. This note keeps the reasoning, and
[Implementation](#implementation) records where the code is, the choices
made while building that were not discussed, and what is not built.

The reason for the change, as the user stated it: the link flow was designed
before signatures, verifier nodes and keys that the primary does not hold.
A link that is a kind of session, and the sessions that name no user, are a
rough edge in the data model and in the state tree. With keys held by users,
a new user makes a key before anyone can wrap a space key to it, so one link
handed over in advance cannot finish an enrolment or a recovery.

The keys this design prepares for are in
[user-signed-mutations-and-two-key-secrets.md](user-signed-mutations-and-two-key-secrets.md).
They are not part of this work. Today the primary unlocks every secret. The
user's aim is that the entities and the steps are right now, so that the keys
fit later without a change of flow.

## Standing

| Point | Standing |
|---|---|
| The flow is the parallel of node enrolment: an invite, a user who follows it and makes an account, and an approval | Agreed by the user on 2026-12-03 |
| One invite may be followed by many people | Agreed |
| Following an invite creates a real user in core, who can sign in and sees nothing until approved | Agreed. The user's choice, over a join request held outside core |
| `User.status` with `UnapprovedLocked` and `RecoveringLocked`. Locked means the user has no approved key | Agreed. The names are the user's |
| A session is no longer a link | Agreed |
| Separate entities for a user invite, a node invite and a user recovery | Agreed |
| A locked user holds its name, so a name can be taken before approval | Agreed |
| A root key creates an admin user directly | Agreed |
| Node enrolment will require an invite | Stated by the user as the later direction |
| The create of a user is authored by the invite, and what a locked user may write | Agreed |
| The caps of an invite are rules of core | Agreed |
| A user who is not approved stays for as long as no admin rejects it | Decided by the user on 2026-12-03: "It can just be indefinate to start with" |
| At the rollout no user is pending, and the links that exist and their history are dropped | Stated by the user on 2026-12-03 |
| The steps of a recovery | Agreed |
| A root key acts for admin users alone, the split of the actions between a signed-in admin and the root key, and a root key held in the page with no session | Asked by the user on 2026-12-03 and agreed as answered in [The root key](#the-root-key) |
| The fields of each entity, the author kinds, approval as two acts, the fingerprint check | Proposed here |
| Everything in [Recommended for the open points](#recommended-for-the-open-points) | Recommended here on 2026-12-03 at the user's request, and agreed by the user the same day |
| A cluster admin alone approves or unlocks a user | Decided by the user on 2026-12-03, to keep the permission simple for now |
| The recovery code becomes the root secret and the master password is dropped | Asked by the user on 2026-12-03, recommended in [The recovery code as the root secret](#the-recovery-code-as-the-root-secret), and agreed by the user the same day: "Okay lets do that then" |
| For a new cluster the installer prints the root key, and the first cluster admin rotates it on first login | Stated by the user on 2026-12-03 |
| The changes since v0.0.638, which are not released, are reworked for this | Stated by the user on 2026-12-03 |

## The flow

1. An admin creates an invite. It gives a link.
2. A person follows the link, chooses a name, and sets a password or a
   passkey. With keys, the page makes the user key here. A user is created
   in core with the status `UnapprovedLocked`.
3. The user can sign in. The page says the account awaits approval.
4. An admin approves the user and gives it its grants. With keys, the
   approver's page wraps the space keys to the user's key here. The status
   becomes `Active`.

A link handed over in advance cannot do step 4, because the key of step 2
does not exist when the link is made. The one way round it is a link that
carries a key the space keys are wrapped to. It is set aside: the link would
be key material that rests in mail and chat, and it cannot serve a link that
many people follow.

## What signs what

- The create of the user is authored by the invite. The secret in the link
  derives a key, the invite holds its public half, and the create is signed
  with it. The create carries the public key of the user and a signature by
  that key, which shows the user holds it.
- Everything the user does after that is signed as any user's is. A sign-in
  gives a read session. The user key certifies a write session if the user
  writes (see
  [Read sessions and write sessions](user-signed-mutations-and-two-key-secrets.md#read-sessions-and-write-sessions)).
- Locked restricts what the key may do and not how it signs. For a locked
  user the grants do not apply. The writes allowed are to its own user
  record and its own credentials. No space key is wrapped to it.
- The chain a verifier follows: an admin signs the invite, the invite signs
  the create of the user, the user key signs the user's own limited writes,
  and the approval of an admin unlocks it.
- No link is a session, and no session names no user.

## Entities

Proposed here. The names and the fields are not confirmed.

```text
UserInvite {
    id
    public_key          // of the key the link's secret derives
    max_uses: ?
    expires_at
    revoked_at: ?
    grants: ?           // what the approver is offered for a user of this invite
}

UserRecovery {
    id
    user                // the user it recovers
    public_key
    expires_at
    revoked_at: ?
    redeemed_at: ?      // one use
}

NodeInvite {
    id
    public_key
    max_uses: ?
    expires_at
    revoked_at: ?
}

User {
    ...
    status: Active | UnapprovedLocked | RecoveringLocked
    invite: ?UserInvite    // the invite the user followed
}
```

- An invite is created by a user with the permission, as an ordinary write.
- `max_uses` and `expires_at` are checked by the rule that accepts a create,
  so every verifier enforces them. A rate limit of the primary is beside
  them and is not what bounds an invite.
- A user that is not approved stays. Decided by the user on 2026-12-03, to
  start with. An admin rejects one with a delete, which is an ordinary
  write. A rule that removes one from the state after a set time, with no
  write, was the form proposed first and can be added later.
- `User.activated_at`, which marks a user as pending until its first full
  session, is replaced by the status.
- `UserSession` loses the kind `Link` and the fields `redeemed_at`,
  `opened_by` and `issued_by`.
- The author of a write gains a kind for each of the three entities, or one
  kind that names which. Open.
- A node invite decides who may ask to join, and is easy to revoke and make
  again. The identifier of a node, the hash of its public key, stays: the
  approver compares it, which is what stops a primary that shows a key of
  its own. An invite does not replace it.

## Approval

Proposed here.

- Approval is two acts. One admits the user and gives it grants. The other
  wraps each space key to the user's key, and an approver can pass on only
  the keys it holds. The notes state the same for a node (see
  [Node enrolment and space eligibility](user-signed-mutations-and-two-key-secrets.md#node-enrolment-and-space-eligibility)).
- A user can then hold a grant in a space whose key is not wrapped to it
  yet. A member of that space completes it. A grant given to an existing
  user in a new space needs the same, so enrolment is the first use of one
  mechanism.
- The approver compares a fingerprint of the user's key with what the user
  reads out. Without it a primary can show the approver a key of its own
  and receive the wraps.
- Without keys, approval is the grants and the status alone.

## Recovery

Agreed by the user on 2026-12-03. It is for a user who has lost every
credential. A user who still holds one adds another without it.

1. An admin issues a recovery that names the user. It gives a link.
2. The user follows the link and sets a new password or passkey. With keys,
   the page makes a new user key. The write is authored by the recovery. The
   status becomes `RecoveringLocked`, and the old key is no longer accepted.
3. An admin approves. With keys, the space keys are wrapped to the new key.
   The status becomes `Active`. The grants stayed on the user throughout.

- Today a recovery link alone takes over an account. With the approval it
  does not.
- When the old credentials were stolen and not lost, the approval also moves
  the space keys the user held to a new epoch, as a removal does. It is a
  choice the approver makes at step 3.

## The root key

The root key is in
[Root key](user-signed-mutations-and-two-key-secrets.md#root-key). It
replaces the master password. Agreed by the user on 2026-12-03: a root key
creates an admin user directly. That is one step when the root key and the
new user's key are in one page, which is the first admin after an install.

The user asked three questions on 2026-12-03 and agreed with the answers.

| Question | Answer |
|---|---|
| Does a root key act for admin users alone? | Yes. It creates an admin user and recovers one. It does not create or recover any other user, and it does not approve a user of an invite. An admin does those |
| Are the root key actions needed while signed in, and the links while not? | No to both. A signed-in admin has invites, recovery links and approvals. The page of the root key has the two direct actions and no list of links |
| A short session, or the key held by the page? | The key held by the page for a short time, with no session. It signs each request, a read included. A read leaves no record. The write that creates or recovers the admin is the record, authored by the root key |

- With a root key that acts for admins alone, its writes are three kinds:
  create an admin, recover an admin, and add or revoke a root key. The grant
  of a user it creates is fixed, so its page has no choice of grants.
- The one read its page needs is the list of admin users, to choose one to
  recover.
- A signed read states its time and is accepted for a short window, so a
  copy of it cannot be sent again later.
- No session was stated by the user on 2026-12-01 and is recorded in the
  root key section. It removes the root session and with it the
  `unowned_sessions` branch of the core tree.
- `POST /v1/auth/open-session`, where a root session opens a session for a
  user, is not carried over.

The actions of the enrol and recover screen, as the user listed them:

| Who | Action |
|---|---|
| A signed-in admin | Create an invite link |
| A signed-in admin | Create a recovery link for a user |
| A signed-in admin | Approve a user who followed an invite or a recovery |
| The root key | Create an admin user directly |
| The root key | Unlock an admin user directly, with a new password or passkey set in the same page |

## Each step without keys and with them

Proposed here: the steps are built first without keys, and each gains its
key later with no change of flow.

| Step | Without keys | With keys |
|---|---|---|
| An invite or a recovery | Holds the hash of the token in the link | Holds the public key the link's secret derives |
| Following a link | The request presents the token. The user sets a password or a passkey | The create is signed by the link's key and carries the user's public key |
| A locked user's own writes | Checked by the primary | Signed by a write session the user key certified |
| Approval | Grants and the status | Also the wraps, after the fingerprint is compared |
| A root key action | The master password, checked by the primary | A signature by the root key |

For the root key there are two ways to build the step without keys. The
first was agreed on 2026-12-03 with the recommendations, and the secret the
page holds is the recovery code and not the master password (see
[The recovery code as the root secret](#the-recovery-code-as-the-root-secret)).
That is what is built.

| Way | What it means |
|---|---|
| The page holds the master password for a short time and sends it with each request. The primary checks it against the hash. There is no root session | The flow has its final shape, and only the proof changes later. The primary sees the password on each request, as it does once today |
| The root key becomes a real key now: an entity with a public key, derived in the page from a phrase the installer prints | The final form. It needs the installer, the browser and a conversion of the clusters that have a master password an admin chose |

## The recovery code as the root secret

Asked by the user on 2026-12-03: if every cluster is guaranteed a recovery
code, can the recovery code become the root key and the master password be
dropped, or is a root key equally an encrypted key that the master password
unlocks? The recommendation here was the first. The user agreed on
2026-12-03 and added that the installer prints the root key for a new
cluster and that the first cluster admin rotates it on first login. It is
built.

What existed before:

| | Master password | Recovery code |
|---|---|---|
| Made | By the installer. An admin may replace it with one of their choice | By a signed-in user, as a setup step. Always generated: 256 bits, in base32 |
| What the primary holds | An Argon2id hash in the cluster settings | A keyslot: the SMK sealed under a key derived from the code |
| What it does | Opens a root session | Unlocks the secrets store when the machine key is lost |

Why the recovery code:

- It is never chosen. A key derived from it can have its public half held
  by every node, which a password an admin chose cannot (see
  [Root key](user-signed-mutations-and-two-key-secrets.md#root-key)).
- It already holds the decrypting half of what the root key is to be. The
  target names one key for the authority and for recovery.
- The primary can check it with no hash: the code is right when it opens
  the keyslot.
- The step to a real key needs no new secret. The page derives the keys
  from the code the operator types, and the primary stores the public
  halves in place of the keyslot.

An encrypted key that the master password unlocks is the same thing when the
password is generated and never chosen. With a chosen password, the
encrypted key is held by every holder of core and can be guessed offline.
That form has one use of its own: the phrase can change while the key stays.
It would also leave the recovery code as a second secret, or need a keyslot
under the master password, which can be made only when the password is next
typed.

What it needs:

- The installer creates the recovery slot and prints the code, where it
  prints a master password today.
- A cluster that exists needs a recovery code before the master password
  goes. An admin generates one in the UI today. A command on the primary's
  host is the path when no admin can sign in. The copy of the
  flippingcopilot primary holds a recovery slot. The allevia cluster was not
  read.
- An admin who generates a new code replaces the root secret. With a root
  key that acts for admins alone this gives an admin nothing more. Who may
  replace a root key is open in the root key section.
- One name in the UI for the code and the key.

## Other systems

From memory, not researched. Bitwarden and 1Password use the same three
steps for an organisation: an invite, an acceptance in which the user makes
keys, and a confirmation by an admin that wraps the shared key.

## Recommended for the open points

Recommended here on 2026-12-03, when the user asked, and agreed by the user
the same day.

Decided by the user with it: a cluster admin alone approves a user who
followed an invite and unlocks one in recovery. The user noted the wider
rule, that anyone whose permissions are strictly greater than the locked
user's could unlock it, and set it aside as more complicated to build. The
row "Who sees a locked user" then reads: the cluster admins.

| Point | Recommendation |
|---|---|
| The author kind of a write that an invite or a recovery signs | One kind for each entity: `UserInvite`, `UserRecovery`, and `NodeInvite` when node invites are built. Each kind then names one entity type, as `User`, `Node` and `RootKey` do |
| Grants on a `UserInvite` | An optional list of the grants the approver is offered. The approval is the write that gives a grant, and the approver may change the list |
| The root key step without keys | The page holds the master password for a short time and sends it with each request. No root session exists. The real key comes with the key work |
| The recovery of an admin | Another admin recovers one with a recovery link, as for any user. The root key is the path for when no admin can sign in. The last-admin guard stays |
| Who sees a locked user | The users who may approve it. The built-in visibility of users to each other leaves a locked user out. A locked user sees its own record |
| The links, the root sessions and the pending users that exist | The conversion from v0.0.638, which is not released, leaves the link sessions and the root sessions out of the new log. Every user that exists becomes `Active`. A user that never set a credential is recovered with a recovery link |

## Implementation

Built on 2026-12-03 as part of the one change on top of v0.0.638, not
released. [auth.md](../engineering/auth.md) is the description of the
result.

Where the code is:

| Part | Place |
|---|---|
| The entities and the status | `api-contract/model/auth.proto` (`UserStatus`, `User.status`, `User.invite`, `UserInvite`, `UserRecovery`), entity types 28 and 29, author kinds `USER_INVITE` and `USER_RECOVERY` in `model/events.proto` |
| The write operations | `backend/app/primary/domain/users/links.go` |
| The handlers | `backend/app/primary/webuihandler/enrol.go` |
| The root key | `backend/app/primary/domain/secrets/secrets.go` (`VerifyRootKey`, `RotateRootKey`, `RootKeyRotationDue`), `primarybootstrap` (the installer's key), `backend/app/primary/rootkey.go` (`opendeploy primary new-root-key`) |
| What a locked user reaches | The `locked` label of a route policy in `api_service.proto`, `apigen/policy_ext.go`, `viewscope.Compute` |
| The conversion | `carryFormat4` in `pq/convert_format5.go` |
| The pages | `frontend/src/pages/{rootKey,linkLanding,locked}.js`, `components/{userLinks,rootKeyRotate,credentialSteps}.js`, the Invites tab of `pages/users.js` |
| The end-to-end cases | `testing-vms/e2e/cases/user-invites.js`, and the bootstrap in `helpers/ui.js` |

Choices made while building that were not discussed with the user:

| Choice | What was built |
|---|---|
| The fields of an invite | `label`, `token_hash`, `max_uses`, `uses`, `expires_at`, `revoked_at`, `grants`. The count of users made is a field of the invite, written with each user it makes |
| The life of an invite | 7 days when not stated, between 1 and 365 days. A recovery lasts 7 days |
| The tokens | `i_<invite id>.<secret>` and `r_<recovery id>.<secret>`, at `/invite/<token>` and `/recover/<token>`. The entity holds the SHA-256 of the token |
| A password is required | An invite, a recovery and a root key request set a password, unless the cluster requires a passkey. The page offers a passkey after it |
| Reject | `POST /v1/users/reject` deletes an unapproved user with its sessions. A recovering user cannot be rejected or deleted |
| A recovery for whom | Any user but an unapproved one, an admin included |
| A redeemed recovery | It ends every session and drops every passkey of the user, and the new password is the one credential |
| The recovery of an admin by the root key | It leaves the admin `ACTIVE`, with no approval |
| What a locked user reaches | Its session, its account (read, rename, password, passkeys) and the revoke of its sessions. It opens no event stream |
| How the page of a locked user learns of an approval | It reads its account every 4 seconds |
| How a page knows its user is a cluster admin | `AccountView.cluster_admin` |
| Who sees the Invites tab and the approve, reject and recover controls | Cluster admins. An agent session cannot make any of these requests |
| The root key page | `/root-key`, linked from the login page, with the key kept in the page for one visit |
| The check of a root key | A list of the cluster admins, which is also the one read the page needs. A wrong key and a right one take the same Argon2id work |
| The rate limit of the root key requests | 0.2 a second with a burst of 10 for each address, as for a password login |
| When a rotation is asked for | While the last write of the recovery keyslot was not authored by a user. The dashboard asks a cluster admin each time it loads, with Later |
| Who may rotate the root key | A user with `update` on `cluster`, as for the recovery code before |
| A lost root key | `opendeploy primary new-root-key` on the primary's host, with the primary stopped. It needs the machine key |
| The form of the root key | The recovery code as it was: 256 bits in base32, in groups joined by `-`. No phrase |
| The restore | The installer flag `--recovery-code` became `--root-key` |
| The `user:create` verb | It gates nothing. A cluster admin alone invites, approves and recovers |
| The fixture | `frontend/fixtures/user-enrol/` was removed with the widget it showed |

What is not built:

- Keys and signatures. An invite and a recovery hold the hash of a token.
  The root key is checked by the primary and signs nothing. A read with the
  root key carries the key itself and no time.
- `NodeInvite`. Node enrolment is unchanged.
- The wraps of space keys at an approval, the fingerprint check, and the
  move of space keys to a new epoch when credentials were stolen.
- More than one root key, and a root key as an entity.
- A rule that removes an unapproved user after a time.
- The wider rule for who may approve.

Limits found:

- A cluster of v0.0.638 whose admin never generated a recovery code has no
  root key after the upgrade. The settings say so, a cluster admin rotates
  to make one, and the host command makes one when nobody can sign in. The
  copy of the flippingcopilot primary holds a recovery slot. The allevia
  cluster was not read.
- An upgraded cluster keeps the root key its recovery code was. The
  rotation is asked for when the last write of the keyslot was not authored
  by a user. A keyslot made before the keyslots were in the write log was
  written into it by an upgrade, as the primary, so such a cluster is asked
  to rotate although a user generated its code. The copy of the
  flippingcopilot primary is one.
- The master password of an upgraded cluster stops working. Nothing tells
  the operator but the release notes.

## Open

- Whether a recovering user may be rejected, and whether a user may be
  deleted at all.
- Whether the root key recovery of an admin should lock it for an approval
  when another admin exists.
