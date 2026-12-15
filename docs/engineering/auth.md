# Authentication and access control

## Overview

Only active users can sign in. An invite creates an account with credentials, and a recovery replaces the credentials of an existing account. In both cases a cluster admin must approve the account before sign-in. Root key creation and recovery of a cluster admin leave the account active. Password or passkey login issues an opaque bearer token backed by a session row. The cluster can require passkeys.

Key files:
- `backend/app/primary/webuihandler/auth.go` — `VerifyAuth` and the current-session read; `tokens.go` mints and splits bearer tokens; `user_sessions.go` holds the browser session flow.
- `backend/app/primary/webuihandler/enrol.go` — invites, recoveries, approve and reject, and the root key requests that create or recover a cluster admin.
- `backend/app/primary/domain/users/links.go` — the write operations behind them that are not writes of a group: create, accept, redeem.
- `backend/app/primary/domain/secrets/` — the root key (`VerifyRootKey`, `RotateRootKey`, `RootKeyRotationDue`), which opens the wrap of a `RootKey` entity; see [secrets.md](secrets.md#the-root-key).
- `backend/app/primary/webuihandler/account.go` — the signed-in user's own account: read, rename, password, passkey delete.
- `backend/app/primary/webuihandler/password.go` — per-user password login, the unauthenticated auth-methods endpoint, and the local CA download.
- `backend/app/primary/webuihandler/passkey.go` — passkey registration and login handlers, credential persistence, and WebAuthn user adapter.
- `backend/app/primary/webuihandler/link_passkey.go` — passkey registration during enrolment and recovery.
- `backend/app/primary/domain/users/` — user rows, credentials, and the session rows (`user_sessions.go`: insert, revoke).
- `backend/lib/authz/` — the rules of the access model as functions of the grants and templates they are given: the evaluation of a request (`Rules`), the validation of a grant and of a grant template, the built-in definitions.
- `backend/app/primary/domain/grants/` — the access service of a handler (`grants.Service`): the rules as of the last write, and the grants a user create writes. The built-in grant templates and the built-in grant are in the genesis block of a cluster (`pq.CreateCluster`), and no start writes them.
- `backend/app/primary/webuihandler/access_enforce.go` — handler-side authz checks.
- `backend/app/primary/domain/viewscope/` — the scope of a viewer on the state stream.
- `backend/storage/primarydb/state/write_access.go` — the permissions of a write, which the engine reads from the author of the write, and the rules of a grant and of a grant template in the one write ([api.md](api.md#submit)). `backend/app/primary/webuihandler/access.go` holds the wire errors of the access model.
- `backend/app/primary/webuihandler/agent_sessions.go` — agent session request with the token of an agent session invite, pickup, create, and revoke.
- `backend/app/primary/webuihandler/agent_instructions.go` / `.md` — the unauthenticated instructions page an operator hands to an agent.
- `backend/apigen/policy_ext.go` — access control policy enforcement.

## User model

The `User` payload is `{id, name?, authentication, email?, password_hash?, status, invite?}` (`datamodel/entities/core/user.dm`). `authentication` (`UserAuthentication`: the WebAuthn id and the credential list, each credential carrying a `label`, `created_at` and `last_used_at`) and `password_hash` reach the replica class only; `statetree.PublicLeaf` clears both from every leaf a viewer receives, so the UI sees `{id, name, status, invite}`. The `users` table holds `authentication` as `data_blob` with `name`, `email`, `password_hash`, `status` and `invite` as columns, one row per live account keyed by integer id and maintained from the write log by the reducer. `name` is unique among the users that have one and are not rejected, and every user created since this model has one; `email` is unused and reserved for SSO.

`status` is a `UserStatus`:

| Status | Meaning | How a user enters it | How it leaves |
|---|---|---|---|
| `ACTIVE` | The user acts under its grants. | An approval; a create or a recovery by the root key. | A redeemed recovery. |
| `UNAPPROVED_LOCKED` | The user followed an invite and no cluster admin has approved it. | `POST /v1/auth/invite/accept`. | An approval, or a rejection. |
| `RECOVERING_LOCKED` | A recovery set the credentials of the user and no cluster admin has approved it. | `POST /v1/auth/recovery/redeem`. | An approval. |
| `REJECTED` | A cluster admin rejected the user before it was approved. The user stays in the state and nothing deletes it. | A rejection of an `UNAPPROVED_LOCKED` user. | It does not. |

Locked users cannot sign in, use an existing session or manage their account. Recovery closes any open state stream when the lock takes effect. Cluster admins can see pending accounts and approve them. An unapproved account remains until approval or rejection. A recovering user retains its grants and can use them after approval and a fresh sign-in.

A rejected user is not locked: it has no way in. The lookups of a user for a token, for a sign-in and for a recovery do not find it (`users.found`), so a session it held resolves to nobody (`401`), its password and its passkeys sign nobody in, and a recovery of it is `404`. No write touches its sessions. Its name is free: the law that keeps a name unique leaves a rejected user out (`laws.Keys`, and `users.NameTaken` for the accept of an invite), so another user takes the name, and several rejected users can hold one name. A rejected user is sent to the cluster admins alone, like a locked one, and the pages list none (`state/derive.js`). No prune rule removes a rejected user yet.

A **cluster admin** is a user with `access.write`. An agent acts as an admin only through an explicit delegation of that permission. A service account cannot be a cluster admin. `user.view` governs visibility of the roster.

There is no endpoint that creates a user directly. A user is created by an invite (authored by the invite) or by the root key (authored by the root key).

## Invites

A `UserInvite` (`{id, label, link_key, max_uses?, uses, expires_at, revoked_at?, grants[]}`, core entity type 28, `cluster.user_invites` in the core tree) lets whoever holds its link create users. `POST /v1/user-invites/create` takes a label, `max_uses` (1 to 1000), `expires_in_days` (1 to 365, default 7) and the grants the invite offers. It makes the key of the link, stores it in the clear as `link_key`, and answers with the token `i_<invite id>.<link key>`. A cluster admin is sent the invite whole, so the Invites tab copies the link `/invite/<token>` again while the invite is open ([Link keys](#link-keys)). A cluster admin revokes an invite by a write of the group of viewed updates, which sets `revoked_at` ([api.md](api.md#entities-stated-as-a-viewer-holds-them)); the users the invite made stay.

The landing page calls `POST /v1/auth/link/info` to check the link and display the account name for recovery. With password login enabled, the user sets a password and may also register a passkey. A cluster requiring passkeys requires registration before the link can be consumed.

`POST /v1/auth/invite/accept` takes the token, name and credentials. In one invite-authored write, `users.AcceptInvite` checks the key, revocation, expiry and remaining uses, creates the `UNAPPROVED_LOCKED` user and counts the use. The response is `PendingApproval` with the user ID. The browser remains signed out. Invalid links return `401 link_invalid` and taken names return `409 user_name_taken`.

Anyone who holds an open invite can take a name before the person it was meant for. This is accepted: the admin sees the name and the invite of every user awaiting approval and rejects what it does not recognise.

The grants of an invite are an offer and give nothing by themselves: the approval states the grants, and the page fills them in from the invite for the admin to change.

A **node invite** (`NodeInvite`, core entity type 30) is a separate entity for a machine that asks to join the cluster, and it makes no user. A user with `node:create` creates it (a write of the group of entity writes that states the key of its link, which the browser made) and revokes it (a write of the group of viewed updates), and accepts or rejects the nodes it made; a user with `node:view` and `node:create` is sent the invites, whole, and a user with `node:view` alone is sent none. Its token (`n_` tokens) authorises one thing: the create of a `Node` in the status `ENROLLMENT_REQUESTED`, on `POST /v1/nodes/enrollments/request` (`NO_AUTH`), which the invite authors. The certificate read of a machine (`POST /v1/nodes/enrollments/certificate`, `NO_AUTH`) takes no token. Both are in [api.md](api.md#node-enrolment).

An **agent session invite** (`AgentSessionInvite`, core entity type 36) is a link a user makes for an agent to ask for a session of that user. It grants nothing by itself: every request it makes waits for the approval of the user. It is in [Agent sessions](#agent-session-invites).

## Approval and rejection

A cluster admin approves a user by a write of the group of user approval (`POST /v1/write`, group 14, ([api.md](api.md#entities-stated-as-a-viewer-holds-them))). The write states the user as the tree holds it with the status `ACTIVE`, and the create of one grant per entry, each with `exact_users` naming that user alone. A user never becomes active without the grants its approver chose, and nothing is granted automatically. A recovering user is approved with no grants, and a write that gives it one is refused by rule 141. A user that is active is refused by rule 4 (`UNCHANGED`). An agent session of a cluster admin is refused.

A cluster admin rejects a user by a write of the same group: one update that states the user as the tree holds it with the status `REJECTED`, and no grant. The user must be `UNAPPROVED_LOCKED`. A rejection of any other user, a rejection that states a grant, and an approval of a rejected user are refused by rule 141, and a second rejection by rule 4. The write deletes nothing, and no user is deleted by any write. A grant that names the user does not stop a rejection: the grant gives nothing to a user who cannot sign in.

## Recovery

A `UserRecovery` (`{id, user_id, link_key, expires_at, revoked_at?, redeemed_at?}`, core entity type 29, `cluster.user_recoveries`) lets whoever holds its link set the new credentials of one user. `POST /v1/user-recoveries/create` takes a user id, refuses an unapproved user (`409 user_unapproved`), makes the key of the link, stores it in the clear as `link_key`, and answers with the token `r_<recovery id>.<link key>`, valid for 7 days. A cluster admin is sent the recovery whole, so the Invites tab copies the link `/recover/<token>` again until it is followed ([Link keys](#link-keys)). A cluster admin revokes a recovery that is not redeemed by a write of the group of viewed updates, which sets `revoked_at`.

The holder submits the token and new credentials to `POST /v1/auth/recovery/redeem`. In one recovery-authored write, `users.RedeemRecovery` checks that the link is open, marks it redeemed, replaces the password and passkeys, ends existing sessions, revokes outstanding agent invites and sets `RECOVERING_LOCKED`. The response is `PendingApproval` with the user ID. The user must sign in after approval.

A cluster admin is recovered the same way, by another cluster admin. The last-admin guard on grants is unchanged.

## Root key

A root key is recorded as a `RootKey`, an entity of the core stream (type 35): the secrets master key wrapped under an Argon2id key derived from the root key, with an optional `revoked_at` ([secrets.md](secrets.md#the-root-key)). There is no master password and no hash of the root key in the config. `secrets.Manager.VerifyRootKey` accepts a key when it opens the wrap of a `RootKey` that is not revoked, and returns the id of that `RootKey`. It needs neither the machine key nor an unlocked store. The installer generates the root key with the primary database and prints it once (`Root key: <key>`); the key itself is never stored.

The root key opens no session. Each request below carries it in its body, is `NO_AUTH`, and is rate limited at 0.2/s burst 10 per IP (the `/v1/root/` prefix in `run.go`):

- `POST /v1/root/admins/list` answers with the cluster admins (`user_id`, `name`, `status`). It writes nothing.
- `POST /v1/root/admins/create` creates an `ACTIVE` user with a `cluster_admin` grant in one write authored by the root key (`AUTHOR_KIND_ROOT_KEY` with the id of the `RootKey` the key opened, `apigen.RootKeyAuthor(id)`, and no session), then opens a session for it.
- `POST /v1/root/admins/recover` replaces the credentials of a cluster admin, ends its sessions, revokes its open agent session invites and leaves it `ACTIVE`, in one write authored by the same `RootKey` (`users.RecoverWithRootKey`), then opens a session. A user who is not a cluster admin is `403 root_key_not_admin`.

A wrong key is `401 invalid_root_key`, and so is a key whose `RootKey` is revoked; a cluster with no `RootKey` that is not revoked is `503 no_root_key`. The page at `/root-key` holds the key in memory for the steps of one visit and is offered only to a visitor who is not signed in. The root key does nothing a signed-in cluster admin does: it creates no invite, approves nobody and recovers nobody but a cluster admin.

`POST /v1/root-key/rotate` (a human session with `access.write`) creates a `RootKey`, revokes the one before it in the same write, and answers once with the new key (`secrets.Manager.RotateRootKey`). The old key stops working with that write: its `RootKey` stays as a record with `revoked_at` set, and the primary refuses it in the root key requests, in the unlock and in a restore. `RootKeyRotationDue` is true while the `RootKey` that is not revoked was not created by a user, which is the case for the installer's key, for a key made by the host command, and for a `RootKey` that the primary's node made. The secrets status sidecar carries it as `root_key_rotation_due`, and the dashboard asks a cluster admin to rotate until it is false. It also asks a cluster admin to make a root key while the cluster has no `RootKey` that is not revoked. The same key unlocks the secrets of a restored database (`POST /v1/secrets/unlock`, the installer's `--root-key`).

With the primary stopped, `opendeploy primary new-root-key` on the primary machine rotates the root key with the machine key, as the primary's node, and prints the new one (`primary.NewRootKey`). It is the way back when the root key is lost and no cluster admin can sign in.

## Self-service account

`GET /v1/account` returns the caller's `AccountView`: name, email, whether a password is set, `status`, `cluster_admin` (the page shows the invite, approve, reject and recover controls on it), and the passkeys with their labels and times; never a hash. `POST /v1/account/rename` sets the name (`409 user_name_taken` on a clash). The primary builds a write of the group of viewed updates from it and submits it as the user, so the rules are those of the group. `POST /v1/account/password` sets, changes or clears the password: the current password is required whenever one is set, the new one must be at least 8 characters, and clearing is refused with `409 last_way_in` while the user has no passkey. `POST /v1/account/passkeys/delete` removes a credential by id and is refused with the same error when it is the last passkey of a user without a password.

## Bearer tokens

A token is `<kind><session id>.<secret>`: `u_` for a user session and `a_` for an agent session. The id is the row's `session_id`, a TEXT column beside its integer primary key, and the secret is 32 random bytes. Nothing in the token is trusted on its own: `VerifyAuth` splits it, loads the row by id, rejects a revoked or expired session, compares `sha256(token)` against the stored `token_hash` in constant time, and takes the user from the row. There is no signature, no signing key, and nothing to rotate; a replica needs only the session rows to verify every outstanding token. The tokens of an invite (`i_`), a recovery (`r_`), a node invite (`n_`) and an agent session invite (`ai_`) have the same form with the entity id in place of a session id; they are never bearers, and `VerifyAuth` refuses any other prefix.

Only the hash is stored, so a copy of `primary.db` carries no usable credential. The hash of a 256-bit random token cannot be reversed, so it needs no salt or key stretching, but it is still integrity-sensitive: whoever can write a row's hash can log in as that session, which is why session writes sit behind the same authorisation as user management.

Sessions:
- **User session**: `u_` token, 2-day expiry, held by a user. Opened by password login, passkey login, and the two root key requests. Each session is one row of the `user_sessions` table (`id`, `session_id`, `user_id`, `created_at`, `expires_at`, `token_hash`, `revoked_at`, `requesting_address`, `user_agent`, and the `metadata` of its last write, a `WriteMetadata`), materialised from the write log; the owner reads them on the state stream and revokes them under `/v1/user-sessions/`. Nothing is written per request: a create at login and one update at revocation. A session has no kind: what its user may reach follows from the status of the user, read on each request.
- **Agent session**: `a_` token, 6-hour expiry. Issued under `/v1/agent-sessions/` for command-line, script, and agent use.

There is no session without a user and no session that is a link.

The token is a first-party credential presented only to the primary that issued it, so it follows the pattern of opaque server-side sessions rather than signed assertions. Signed tokens earn their place when the verifier is not the issuer, which is the identity-provider hand-off; here the passkey ceremony is that hand-off, and the session that follows it is ours.

`GET /v1/auth/current/session` is an authenticated validation endpoint that echoes the caller's current bearer token, session id, expiry and the status of its user from the session row without minting a new one. The frontend uses it on app startup to confirm persisted auth state and to force re-login on `401`.

### Agent sessions

An agent session is a 6-hour bearer token for command-line, script, and agent use. The lifetime is deliberately shorter than the 2-day browser session because these tokens get pasted into shells and end up in history files and CI logs.

An agent token marks the request as delegated. Only allows with `delegation_allowed` apply. A deny applies in both sessions unless it specifies `delegated_only`. The built-in templates let agents add secrets and add new versions but withhold reveal, delete, host permissions and logs.

All routes live under `/v1/agent-sessions/`, which is also the rate-limit prefix.

#### Agent session invites

An agent asks for a session with the token of an **agent session invite** (`AgentSessionInvite`, core entity type 36, shown as an *agent link*). Without one no request is taken: a request that names a bare user id is refused.

An invite holds a `label`, the `user_id` whose sessions it is for, the key of its link in the clear (`link_key`), `max_uses`, the count of `uses`, a required `expires_at` and `revoked_at`. `user_id`, `link_key`, `max_uses` and `expires_at` are fixed, `uses` never decreases, and `revoked_at` is set once. It is open while it is not revoked, the time is before `expires_at`, and `uses` is below `max_uses`. `uses` counts the requests made with the invite, whatever became of them.

- **Create.** A user creates an invite for itself by a write of the group of entity writes (`POST /v1/write`). The browser makes the key of the link (32 random bytes in URL-safe base64) and states it as `link_key`. The token is `ai_<invite id>.<link key>`. The create states a key of 32 to 128 characters of the URL-safe base64 alphabet, a `max_uses` of 1 to 1000, no use and no revocation, and an expiry at most 366 days after the time of its block (rule 12): the dialog offers 1 to 365 days, and the day beyond is for the clock of the browser.
- **Revoke.** A write of the group of viewed updates that sets `revoked_at` and changes nothing else. A recovery of the user revokes every invite of the user that is open, in the write that replaces its credentials and ends its sessions, whether the recovery is a link or the root key (`users.replaceCredentials`). Whoever held the account before the recovery keeps no way to ask for a session.
- **Who.** The author is the user the invite names, signed in as itself. An agent session and a service account create and revoke none, and a cluster admin has no more power over the invites of another user than over its agent sessions: it does not see them and cannot write them. A locked user does not reach `/v1/write`. No grant is involved.
- **Who sees it.** The invites of a user are in its branch of sessions in the core tree (`core / sessions / <user> / agent_session_invites`), which the user and its own agent sessions are sent whole, with the key. The Sessions page copies the link of an open invite again from its row ([Link keys](#link-keys)). An agent session of the user therefore reads the links of its user. A request made with one still waits for the user's approval.
- **Delete.** Nothing deletes one, and nothing deletes its user.

The token is never a bearer. It is taken by `request-start` and by `instructions` alone, and compared in constant time with the hash the invite holds.

#### Request and approve (the normal path)

The operator creates an agent link on the Sessions page and pastes the one line it shows, `<origin>/v1/agent-sessions/instructions?invite=<token>`, into their agent, and the agent does the rest. No credential of the operator passes through the agent, and the operator approves every request.

1. `GET /v1/agent-sessions/instructions?invite=` (`NO_AUTH`) renders the API instructions the agent needs, as markdown, or as an HTML wrapper when the `Accept` header prefers it. The source is `agent_instructions.md`, embedded and rendered through `text/template` with the base URL taken from the request and the token of the invite in the `request-start` call. The token is checked here, so a mistyped, revoked or expired link fails at once: `400 agent_instructions_invite_required` with no token, `401 agent_session_invite_invalid` for a token the server does not know, `410 agent_session_invite_closed` for an invite that is no longer open. It grants nothing.
2. `POST /v1/agent-sessions/request-start` (`NO_AUTH`) takes `{"invite": "<token>"}`. The handler checks the token, makes the pickup secret and the approval code, and submits one create of a `PENDING` `AgentSession` as a write of the group of the request for an agent session (group 18, [api.md](api.md#the-request-of-an-agent-for-a-session)) with the invite as its author. The agent signs and builds nothing. The session carries `requesting_address`, the `approval_code` and `invite`, the id of the invite. The answer is the `session_id` and the code. The two pull in opposite directions: **`session_id` is the pickup secret** — 32 random bytes, never displayed in full — while **`approval_code` exists to be read out**, so the operator can tell their own agent's request from another made with the same link. A token the server does not know is `401 agent_session_invite_invalid`; an invite that is revoked, expired or used up is `410 agent_session_invite_closed`; only one request may be open per user, and a second returns `409 agent_session_request_pending`. The primary counts the request against the invite in its own event of the same block.
3. The operator's browser approves the request by a write of the group of viewed updates: the session as the tree holds it with the status `APPROVED` and `approved_at`. The engine takes it from the user of the session alone, outside an agent session, for a `PENDING` session whose request is less than 10 minutes old (rule 133), so a second approval is refused.
4. `POST /v1/agent-sessions/get-session` (`NO_AUTH`) polls by `session_id`. On the first call after approval it mints the token, stores its hash, and returns the plaintext. Every later call returns status alone.

**The token is minted at pickup, not at approval.** Minting at approval would mean the plaintext had to sit in the database waiting to be collected, which is exactly what the hash-only rule below exists to prevent. It also means the 6-hour clock starts when the agent actually collects.

A request expires unapproved after `state.AgentSessionPendingTTL` (10 minutes) and an approved one expires uncollected after `agentSessionPickupTTL` (15 minutes). These TTLs are what keep the one-open-request-per-user rule from becoming a denial of service — without them a single request would occupy an operator's only slot indefinitely. Nothing writes an expiry: the session stays as it was written, and the time of its create or of its approval says that it is closed. A request that has expired does not count against the next `request-start` (rule 183) and cannot be approved (rule 133), `get-session` answers `REJECTED` for an expired request or an uncollected approval, and the Sessions page shows both as expired.

Rate limits in `run.go` back this up: the family gets 2/s burst 30 per IP to accommodate a 5s poll, `instructions` 0.2/s burst 5, and `request-start` 0.05/s burst 3. Nested prefixes stack.

#### Direct creation

`POST /v1/agent-sessions/create` (full session) mints a token immediately and returns it once, for non-interactive callers with no agent waiting on an approval. An agent session is refused with `403 delegation_not_permitted`, so an agent token cannot mint another. Rows land already `APPROVED` and collected.

#### Storage and revocation

Each session is one row of the `agent_sessions` table (`id`, `session_id`, `user_id`, `created_at`, `expires_at`, `token_hash`, `token_prefix`, `status`, `requesting_address`, `approval_code`, `approved_at`, `invite`, and the `metadata` of its last write, a `WriteMetadata`), materialised from the write log, which holds one create and one update per transition, each with the whole document. `session_id` is the id inside the `a_` token, and verification reads the row for it. The request is authored by the agent session invite it followed. The agent's own pickup and the close of a stale or uncollected request are authored by the primary's node. A direct creation, an approve and a revoke are authored by the operator. `status` is the `AgentSessionStatus` enum — `PENDING`, `APPROVED`, `REJECTED`, `REVOKED` — and is authoritative; the time of a revocation is the time of the row's last write (`metadata.acceptance.time`). Expiry is *not* a status: it is derived from `expires_at` on read, so nothing has to sweep the table to keep the list honest. A pending row has no `token_hash`, `token_prefix`, or `expires_at` at all.

**Only the SHA-256 of the token is stored.** The plaintext is returned once and never again, so a copy of `primary.db` — including the off-box backup of the write log — carries no token of a session at any point in the lifecycle. It does hold the keys of the links that are open, which open a request and no session ([Link keys](#link-keys)). `token_prefix` holds the leading 12 characters so an operator can tell two sessions apart; it is short enough to be useless on its own. `ClaimAgentSessionToken` reads the row inside its write operation and only writes when the status is `APPROVED` and `token_hash` is empty, so two concurrent pickups can never both walk away with a working token.

`POST /v1/agent-sessions/revoke` (`full`) stops a session: a pending row becomes `REJECTED`, an approved one `REVOKED`, and a session already closed is left as it is. The primary builds a write of the group of viewed updates from it. This is real revocation, not a display change: `VerifyAuth` loads the row for every `a_` token and rejects the request unless the status is `APPROVED`, the token has been collected, it has not expired, and the token's hash matches the stored one.

A user's sessions reach the browser and an agent through the state stream, as the leaves of the user's branch of sessions in the core tree, and no token is in them. `/v1/agent-sessions/list` and `/v1/user-sessions/list` are removed. Every session write is a write operation of the engine (`state.Write`), so each row carries the block and the author of its last write in its metadata. Approve and revoke are scoped by `ctx.User.ID`, so one operator cannot act on another's session by guessing its id. What the resulting token can *do* is decided by the authz layer, which sees any `a_` token as delegated and only matches rules with `delegation_allowed`.

Rows are not garbage collected; finished sessions accumulate as a record of what was issued and from where. User sessions follow the same pattern: `user_sessions` rows are created on login and revoked once, each by a write operation, and published as `USER_SESSION` entities to their owner in a direct user session. Delegated sessions cannot read the owner’s session list or agent invite keys. No write deletes a session. The sessions of a rejected user stay as they were and resolve to nobody. The browser marks its own row by comparing the id with `LoginResponse.session_id`.

## WebAuthn passkeys

Passkeys use the FIDO2/WebAuthn standard via `github.com/go-webauthn/webauthn`. Discoverable resident keys and user verification are required.

### Relying party configuration

- When HTTPS Web UI is enabled, the RP ID is the first Web UI hostname (`https_web.acme_hosts`, `localhost` when the list is empty) that is a DNS name, or `localhost` when every hostname is an address. The origins are each hostname under each enabled scheme, with the listen port when it is not the scheme default. `OPENDEPLOY_PASSKEY_EXTRA_ORIGINS` can append comma-separated additional origins, such as test tunnels with explicit ports.
- When only HTTP Web UI is enabled, the RP ID is `localhost` whatever the hostnames, and the origins add `http://localhost` with the HTTP listen port and the Vite dev server `http://localhost:5173` to those of the hostnames.

### Registration flow

For a link, `POST /v1/auth/link/passkey/start` validates the token and returns registration options. The challenge is single-use, expires after five minutes and is bound to that link and the chosen invite name. The browser sends the WebAuthn response in the final acceptance or redemption request. The primary verifies it before consuming the link. Cancelling registration leaves the link open.

An active user with a human session can register additional passkeys from Users & access › You or during root key setup.

1. **Start** (`POST /v1/auth/passkey/register/start`): generates a session ID and WebAuthn creation options JSON.
2. The client performs the WebAuthn ceremony with the authenticator.
3. **Finish** (`POST /v1/auth/passkey/register/finish`): validates the credential, saves it to the credential store with a default label (`Passkey`, `Passkey 2`, …) and `created_at`, and returns the caller's current session unchanged.

### Login flow

No authentication required (discoverable login).

1. **Start** (`POST /v1/auth/passkey/login/start`): generates a session ID and assertion options.
2. The client completes the WebAuthn assertion.
3. **Finish** (`POST /v1/auth/passkey/login/finish`): verifies the assertion, resolves the user from the credential, and opens a user session.

### Credential storage

Credentials are `User.authentication.credentials` (`WebAuthnCredential{id, data, label, created_at, last_used_at}`), persisted as the `data_blob` of the `users` table. Lookup on login fetches all users and resolves the credential by its raw id. The library returns the credential after every successful login with its updated sign counter, clone warning, and backup flags, and the handler stores it by credential id, replacing the existing entry and stamping `last_used_at` (`users.SetCredential`).

The `User` proto carries no last-login time. The newest `user_sessions.created_at` for the user is that fact, so it is read from sessions when a surface needs it. Every passkey registration or login that changes the credential list is a `USER` update mutation carrying the whole blob; the write log keeps that history and the `users` row is its newest state.

## Password login

Password login is the default sign-in. Browsers only expose WebAuthn in a secure context, which means HTTPS with a certificate the browser trusts or plain HTTP on `localhost`; a single-node install reached over plain HTTP at a VM or LAN address cannot use passkeys, and one reached over HTTPS behind a certificate the operator clicked past is not a reliably supported passkey configuration. A password works everywhere, so the install story has no sign-in dimension, and passkeys are an add-on a user registers for themselves.

Each user has their own password: `password_hash` on the user row, written with `authu.HashPassword` (Argon2id, 64 MiB, 3 iterations, 16-byte salt) by an accepted invite, a redeemed recovery, a root key request, or the account endpoint, and never sent to the browser. There is no shared password and the root key opens no account.

- **Login** (`POST /v1/auth/password/login`, `NO_AUTH`). Username plus the user's password → a session, identical to a passkey login, recorded in `user_sessions` and revocable from the Sessions page. A wrong password, a locked user, an unknown name, or a user without a password all answer `401 invalid_password_login` ("Invalid username or password") after verifying against a decoy hash, so the response time does not reveal which. Rate limited at 0.2/s burst 10 per IP, the same as an invite accept, a recovery redeem and the root key requests. Usernames are matched trimmed on both sides.
- **Require passkey.** `ClusterSettings.auth.require_passkey` (installer `--require-passkey true`, restore override `REQUIRE_PASSKEY`, Settings → Authentication) turns password login off: the endpoint answers `403 passkey_required` and the login page shows the passkey button alone. The `auth.password_login_enabled` field of the settings is read by nothing.
- **Discovery.** `GET /v1/auth/methods` (`NO_AUTH`, exempt from the `/v1/auth` family rate limit because every auth page fetches it on mount; the frontend keeps the answer for a minute) reports `passkey_login_enabled` (false when the WebAuthn service could not be initialised, see below), `require_passkey`, and whether a local CA is available for download. The login, root key and landing pages read it, because none can see cluster settings before a session exists. The request is deferred to a microtask in `frontend/src/state/authMethods.js`: the API client reads the login state synchronously to build its auth header, and a page constructed inside the reactive route binding would otherwise capture a dependency on the login state and be rebuilt mid-flow when a token is stored.
- **Passkeys stay optional at startup.** `webuihandler.New` fails on a relying-party configuration the WebAuthn library rejects only when `require_passkey` is on; otherwise passkeys are logged as unavailable, the passkey routes answer `503 passkeys_unavailable`, and the login page says so. A password install can therefore never be locked out by its passkey configuration.

Over plain HTTP a password crosses the network in clear text. The installer prints a warning for `--http-only` on a non-loopback listen; the intended remedies are a loopback listen with an SSH tunnel, or HTTPS.

### Relying-party derivation

The Web UI hostnames setting (`https_web.acme_hosts`, installer `--web-hosts`) is the single source for both the certificate names and the WebAuthn relying party, in every mode. It defaults to `localhost` for HTTP-only and self-managed TLS installs. The RP ID is the first hostname that is a DNS name (WebAuthn forbids IP addresses; an address-only list falls back to `localhost`). Origins are every hostname under every enabled scheme, with the listen port appended when it is not the scheme default, plus the Vite dev server in HTTP-only mode and `OPENDEPLOY_PASSKEY_EXTRA_ORIGINS`. So `--http-only true --web-listen 127.0.0.1:9090` yields `http://localhost:9090`, and `--web-tls-self-signed true --web-listen :8443 --web-hosts mybox.local` yields `https://mybox.local:8443`.

### Local CA for self-managed TLS

Self-managed Web UI TLS without an operator-supplied bundle (installer `--web-tls-self-signed true`; a bundle is `--web-tls-cert-pem-file`, and the two are mutually exclusive) serves a leaf issued by a locally generated CA (`pki.EnsureWebUILocalTLS`), not a bare self-signed leaf, so the operator trusts one thing once and the leaf can be reissued freely. The CA and leaf live in the internal secrets store; the CA certificate is also written world-readable to `<data dir>/web-ca.crt` and served unauthenticated at `GET /v1/tls/ca.crt` while the UI is actually being served under it. The leaf covers the configured hostnames, the listen host, `localhost`, and the loopback addresses, and is reissued at startup or on a settings save whenever it no longer covers those names, was not signed by the current CA, or is within 30 days of expiry. The installer prints trust instructions for the OS and browser stores after such an install, and the login page carries the same instructions behind a **Trust the CA** button on its connection panel (a three-step overlay with the PEM inlined into each command and the CA fingerprint shown for checking) so an operator who continued through the warning can install the CA and reload.

## What authentication guarantees to the access laws

The access laws of the data model (`datamodel/`, `laws access`) start from the author of a request. They do not say how the author is known. This section states what the primary establishes before it names an author. Each guarantee is checked by the primary and is not a law.

- **A user in a user session.** The request carries the bearer token of a session that is not revoked and has not expired. A session starts only after a proof of a passkey, or of a password while `auth.require_passkey` is off. The proof is checked against one version of the user, and the session starts only if the user is still at that version.
- **A user through an agent session.** The request carries the token of an agent session that is Approved, and the token has not expired.
- **A service account.** The request arrives on the session socket of an instance, which the node gives to that instance alone. The instance is on its node and is not Pending or Finalized, the pinned version of its deployment names the service account, and the session was accepted less than 12 hours ago.
- **A node.** The connection presents the current certificate of the node, issued by the cluster authority, whose key is the key of the node.
- **A root key.** The request carries a proof of the root key. The proof opens the wrap of a `RootKey` entity.
- **A user invite, a user recovery, a node invite, an agent session invite.** The request carries the link key of the link.
- **The requester of an agent session.** The request carries the pickup secret that the request was made with.
- **The machine of a node request.** The request carries a certificate request for the key that the node request states, signed with that key. The primary verifies the signature. A copy of the certificate request can be presented again by another party, which then learns the status and receives the certificate; the certificate is of no use without the private key.

No access law names a session. Whether a session is valid is part of how the author is known. What the laws keep is the standing of the author: a user is an author only while Active, in person and through an agent session alike.

An operation of the client protocol is for a user or a service account unless its access law names another kind of author. An operation with no access law asks no permission, so every user and every service account may use it. The commit stream (`Subscribe`), the head and the state snapshot are such operations.

A cluster admin is a user who holds `access.write`. An agent session is one too when the allow of `access.write` has `delegation_allowed`. The built-in `cluster_admin` template does not delegate it, so the agent of a cluster admin is no cluster admin until a grant says so. A move between spaces, the approval of a user, user invites and recoveries, and the rotation of the root key ask for a cluster admin.

For a write, the primary also checks that the header of the event states the author it established: the session and its principal. A write whose header names another author is refused.

A change of credentials (a new password, a new passkey) asks for a fresh proof of the current credentials, checked against the version of the user.

What a connection may send in which state is the protocol: a connection with a session does not sign in again, and `ResumeSession` binds a session to a connection that has none. Sign-in, resume and logout have no access law, since they establish or drop the author and ask nothing of one. The state they write has laws of its own: a `UserSession` is created for an Active user only.

`auth.require_passkey` is a setting in the state, and what it governs is authentication: with it on, a password proof starts no session.

## Access control

Authentication checks the session and requires an active owner for both user and agent tokens. The route policy identifies which principals may use the route. Authorization evaluates the grants for the requested verb, entity and space.

There is deliberately no third layer. Route-level special cases for delegated tokens (an agent token used to have `secrets_access` stripped from it) have been removed: if agents should not do something, that belongs in a rule, where an admin can see it and change it.

### Scope layer

Route policies:
- `NO_AUTH`: no token required.
- `ANY_OF` requires a live session with a listed label.

Labels in use:
- `full` — an active user. Every authenticated route carries it, including the secrets routes; what the caller may do with any of them is the authz layer's decision.
- `account` — a service account acting through an instance session.

`VerifyAuth` reads the route's policy from the generated mux, skips validation for `NO_AUTH`, resolves the bearer token to its session row (hash match, not revoked, not expired), checks the owner's status and the route's principal labels, and populates the request context with the resolved user, session id, and expiry. `a_` tokens (agent sessions) additionally mark the request **delegated** (`Context.Delegated`, a request-context flag that is never persisted and reaches the authz layer as `RequestedAccess.Delegated`) — the authz layer uses this below.

### Authz layer (`backend/lib/authz`, `backend/app/primary/domain/grants`)

The [access model](../../datamodel/entities/core/authz.dm) defines permissions
for each resource. Go evaluates grants from the state before the operation.
Handlers use `grants.Service`. The engine checks writes under the writer lock.
The state stream recomputes visibility from the grants at each block.

A grant selects approved users, all approved users with optional exclusions,
or named service accounts. A disabled grant contributes nothing. A direct
grant supplies one or more rules. A template grant binds every argument to
a nonempty list of spaces, deployments or service accounts of the declared
kind. All sessions see the templates. `access.view` shows all grants and each
principal can also see grants that select it.

Each rule states an effect and permissions of one resource. A matching deny
overrides every allow. Access management cannot be denied. Creating a grant
requires `access.write`. Changing or deleting one also requires `access.view`.
The write must preserve an approved user with `access.write` if one existed.
The [built-in templates](../../datamodel/entities/core/authz_grant_template.dm)
list their permissions explicitly. The fixed `default_user_visibility` grant
allows users and agents to see the roster.

- Deployments take either a scope of spaces or specific deployment IDs.
  Creation needs `deployment.write` in the destination space. An exact
  grant only covers the deployments it names. Host mounts, host networking
  and privileged ports have separate permissions. The saved and proposed
  specs both count on update. Moves between spaces require a cluster admin.
- Secrets, plain values and assets take selected spaces or all spaces.
  Pinning a secret requires `secret.view`. Reading the value requires
  `secret.reveal`. Go stores system secrets in space zero and checks
  `cluster.view` and `cluster.configure` for them.
- The other resources have cluster-wide permissions. A service account rule
  can narrow its scope to selected accounts. Network policies, node access
  policies and space domain policies each have their own view and manage
  permissions. Node software changes also require `node.upgrade`.
- A space is visible with `space.manage` or any remaining permission there
  after denies. A node is visible with `node.view` or when placement policy
  allows it to run a visible space. Log reads use the resource's `view_logs`
  permission. Counts and log size use `cluster.view`.

See the [format-8 upgrade](../future-work/go-access-upgrade.md) for existing
Go clusters.

### Link keys

The four links (`UserInvite`, `UserRecovery`, `NodeInvite`, `AgentSessionInvite`) each hold the key of their link in the clear, as `link_key`. The token of a link is its kind (`i_`, `r_`, `n_`, `ai_`), the id of the entity, a dot and the key. Whoever is sent the entity forms the token and so the link, and each page that lists links copies the link of an open one again.

- A request that follows a link compares the key it states with `link_key` in constant time. An entity with no key matches no token.
- A user invite and a recovery get their key from the primary, in the request that creates them. A node invite and an agent session invite get it from the browser that creates them, as a field of the create.
- An invite states a `max_uses` of 1 to 1000 when it is created (`laws.LinkUsesForm`, `laws.MaxLinkUses`). A recovery is followed once.
- `link_key` is fixed after the create. A revoke sets `revoked_at`, and whoever made a link revokes it and makes another when they want the link to change.
- A cluster may hold a link with no `link_key`. Each is revoked, and it matches no token.

Stated by the user on 2026-12-07: a link is made to be shared, the write log is held by the primary alone and is not public, and the admins decide when to rotate a link and how strict to be. See AP-4.

The [Users & access page](frontend.md#users--access-pagesusersjs) uses the
same permission names for the editor and the breakdown of a grant.

## Service accounts

A service account is an identity a deployment runs as. A container of such a deployment calls the API of the primary with the grants of the account. The decisions behind the design, with their standing, are in [service-accounts.md](../future-work/service-accounts.md).

| Part | What it is |
|---|---|
| `ServiceAccount` | An entity of the core stream (type 33) with an id and a name. The name is a label and is unique. It belongs to no space |
| `AuthorKind` `SERVICE_ACCOUNT` | The kind of the author of a write a workload makes. The event names the account and the session of the instance (`EventSession.instance_session`) |
| `DeploymentSpec.service_account` | The account a deployment runs as. A deployment names at most one |
| `InstanceSession` | An entity of the core stream (type 34): the session one instance holds of its account ([The session of an instance](#the-session-of-an-instance)) |

### Access of an account

A grant selects service accounts by ID. A grant for all users never selects
an account. An account has `service_account.view` and `service_account.run_as`
on itself unless denied. Each account is visible individually.

`service_account.manage` across all accounts allows creation. A rule naming
specific IDs only covers existing accounts. A deployment that names an
account requires `service_account.run_as` on it.

### The check on a deployment

A write of a deployment needs `run_as` on account X when the saved spec or the proposed spec names X (`state.SpecAccess`, the check that also holds the host permissions).

- Every write is covered: a rename, a version change, a start, a stop, a delete, and a write that removes the account.
- `run_as` is the whole of what naming an account needs: no `view` is asked for beside it. A spec that names an account that does not exist is refused in the access class, as a missing reference is everywhere, so the refusal does not say whether the account exists.
- A move to another space needs `run_as` as any other write of the deployment.
- The authority of the workload is the grants of its account. The space of the deployment does not bound it.
- An account that a deployment runs as, or that a grant selects, cannot be deleted. The delete breaks the reference law of the deployment spec or of the selector.

### The session of an instance

A container holds no credential of its account. The node that runs the instance vouches for it:

1. The container asks the core of its node for a session, over a Unix socket that is mounted into it ([engine.md](engine.md#the-session-socket-of-an-instance)). The request states the SHA-256 of a secret the container made.
2. The core states a write of the operation group of the session of an instance (17) over its cluster session, with the node as author: one create of an `InstanceSession` that names the node, the instance and the account ([api.md](api.md#the-session-of-an-instance)).
3. The engine takes the write when the state says so: the node holds the instance, the instance is not final, and the version of the deployment it runs names the account (`state.InstanceAccount`).
4. The core answers the container with the id of the session and the origin of the API. The container forms its token: `s_<session id>.<secret>`.
5. The container calls the Web UI listener with `Authorization: Bearer <token>`.

A session is valid when both hold (`serviceaccounts.Session`):

| Condition | Read from |
|---|---|
| It was created less than 12 hours ago | `WriteMetadata.created_time` of the session, on the clock of the primary (`instancesession.Lifetime`) |
| The state still gives the session its account | `state.InstanceAccount` for the instance and the node of the session, on every request |

- A session is never updated and never deleted. It ends by its age, or when its instance is final, leaves its node, or runs a version that names another account or none.
- The session holds the hash of the secret alone, and the core never sees the token. A copy of the database holds no credential.
- A compromised node can obtain a session for every account of the instances it runs. This is an accepted risk of the design.
- A request with the token of a session that is not valid is answered 401, as any invalid token is.

### What the session of an instance reaches

A route states the labels of the sessions it takes in its policy (`AccessPolicy.CanAccess(label)`, `apigen.Context.PolicyLabel()`): `full` for an active user and `account` for the session of an instance.

- 21 routes take `account`: the state stream and `/v1/global/events`, the one write, the move preview, the reads of deployments (history, versions, deleted, log query, run report, prepare output), the metrics queries, the releases, the repository check, the certificate check, the node exposure, the config export, and the asset content upload and download.
- Every other route answers 403 to the session of an instance. That covers the account of a user, sessions, passkeys, agent sessions, invites, recoveries, enrolment, the root key requests, and the reveal and the generation of a secret. A workload reads a secret through its environment and not through the API.
- On a route it reaches, an account is checked against its grants as a user is, and its writes are recorded with the account as author.

