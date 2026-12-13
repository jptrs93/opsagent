# Authentication and access control

## Overview

A user signs in with a username and password, or with a passkey they registered for themselves; a cluster setting can require the passkey. A user comes into existence by following an **invite** and is locked until a cluster admin approves it. A user who is locked out follows a **recovery** link, which sets new credentials and locks the account until a cluster admin approves. The **root key** signs nobody in and opens no session: it creates a cluster admin, or sets the new credentials of one, when no cluster admin can sign in. Every sign-in produces an opaque bearer token backed by a session row, used for subsequent requests. What a token may *do* is decided in one place: per-user authz grants evaluated by `app/primary/domain/authz` inside the handlers. Scopes remain on each route in the protobuf API contract, but only to separate a locked user from an active one — they do not carve up what an active user can reach.

Key files:
- `backend/app/primary/webuihandler/auth.go` — `VerifyAuth` and the current-session read; `tokens.go` mints and splits bearer tokens; `user_sessions.go` holds the browser session flow.
- `backend/app/primary/webuihandler/enrol.go` — invites, recoveries, approve and reject, and the root key requests that create or recover a cluster admin.
- `backend/app/primary/domain/users/links.go` — the write operations behind them that are not writes of a group: create, accept, redeem.
- `backend/app/primary/domain/secrets/` — the root key (`VerifyRootKey`, `RotateRootKey`, `RootKeyRotationDue`), which opens the wrap of a `RootKey` entity; see [secrets.md](secrets.md#the-root-key).
- `backend/app/primary/webuihandler/account.go` — the signed-in user's own account: read, rename, password, passkey delete.
- `backend/app/primary/webuihandler/password.go` — per-user password login, the unauthenticated auth-methods endpoint, and the local CA download.
- `backend/app/primary/webuihandler/passkey.go` — passkey registration and login handlers, credential persistence, and WebAuthn user adapter.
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
| `ACTIVE` | The user acts under its grants. | An approval; a create or a recovery by the root key; the conversion from format 4 in the releases up to v0.0.641, which made every existing user active. | A redeemed recovery. |
| `UNAPPROVED_LOCKED` | The user followed an invite and no cluster admin has approved it. | `POST /v1/auth/invite/accept`. | An approval, or a rejection. |
| `RECOVERING_LOCKED` | A recovery set the credentials of the user and no cluster admin has approved it. | `POST /v1/auth/recovery/redeem`. | An approval. |
| `REJECTED` | A cluster admin rejected the user before it was approved. The user stays in the state and nothing deletes it. | A rejection of an `UNAPPROVED_LOCKED` user. | It does not. |

A locked user can sign in and holds an ordinary session. It reaches only the routes whose policy lists `locked` (see [Scope layer](#scope-layer)), receives no event stream, and is visible only to itself and to the cluster admins (`viewscope.Compute` excepts the locked users from the user list of every other viewer). An unapproved user stays until it is approved or rejected; nothing expires it. A recovering user keeps its grants, which apply again once it is approved.

A rejected user is not locked: it has no way in. The lookups of a user for a token, for a sign-in and for a recovery do not find it (`users.found`), so a session it held resolves to nobody (`401`), its password and its passkeys sign nobody in, and a recovery of it is `404`. No write touches its sessions. Its name is free: the law that keeps a name unique leaves a rejected user out (`laws.Keys`, and `users.NameTaken` for the accept of an invite), so another user takes the name, and several rejected users can hold one name. A rejected user is sent to the cluster admins alone, like a locked one, and the pages list none (`state/derive.js`). No prune rule removes a rejected user yet.

A **cluster admin** is a user who holds `create` on `access` in space 0 through an enabled grant, which is what the built-in `cluster_admin` template confers (`grants.Service.IsAdmin`). Cluster admins alone create and revoke invites and recoveries and approve and reject users (`requireAdmin` in `enrol.go`, `403 admin_only`), and an agent session never does (`requireHuman`). The `user` entity kind of a rule still decides who sees the user list; its `create` verb gates nothing today.

There is no endpoint that creates a user directly. A user is created by an invite (authored by the invite) or by the root key (authored by the root key).

## Invites

A `UserInvite` (`{id, label, link_key, max_uses?, uses, expires_at, revoked_at?, grants[]}`, core entity type 28, `cluster.user_invites` in the core tree) lets whoever holds its link create users. `POST /v1/user-invites/create` takes a label, `max_uses` (1 to 1000), `expires_in_days` (1 to 365, default 7) and the grants the invite offers. It makes the key of the link, stores it in the clear as `link_key`, and answers with the token `i_<invite id>.<link key>`. A cluster admin is sent the invite whole, so the Invites tab copies the link `/invite/<token>` again while the invite is open ([Link keys](#link-keys)). A cluster admin revokes an invite by a write of the group of viewed updates, which sets `revoked_at` ([api.md](api.md#entities-stated-as-a-viewer-holds-them)); the users the invite made stay.

`POST /v1/auth/link/info` (`NO_AUTH`) tells the landing page whether a link can still be followed, and for a recovery the name of its user. `POST /v1/auth/invite/accept` (`NO_AUTH`) takes the token, a name and a password, and in one write authored by the invite (`AUTHOR_KIND_USER_INVITE` with the invite id) checks that the invite is open (the key matches in constant time, not revoked, not expired, `uses` below `max_uses`), creates the user as `UNAPPROVED_LOCKED` with `invite` naming the invite, and counts the use (`users.AcceptInvite`). It then opens a session for the user and answers with a `LoginResponse`. Every refusal of a link is the same `401 link_invalid`; a name another user holds is `409 user_name_taken`. A password is required unless `require_passkey` is on, where the page registers a passkey in the session the request answered with.

Anyone who holds an open invite can take a name before the person it was meant for. This is accepted: the admin sees the name and the invite of every user awaiting approval and rejects what it does not recognise.

The grants of an invite are an offer and give nothing by themselves: the approval states the grants, and the page fills them in from the invite for the admin to change.

A **node invite** (`NodeInvite`, core entity type 30) is a separate entity for a machine that asks to join the cluster, and it makes no user. A user with `node:create` creates it (a write of the group of entity writes that states the key of its link, which the browser made) and revokes it (a write of the group of viewed updates), and accepts or rejects the nodes it made; a user with `node:view` and `node:create` is sent the invites, whole, and a user with `node:view` alone is sent none. Its token (`n_` tokens) authorises one thing: the create of a `Node` in the status `ENROLLMENT_REQUESTED`, on `POST /v1/nodes/enrollments/request` (`NO_AUTH`), which the invite authors. The certificate read of a machine (`POST /v1/nodes/enrollments/certificate`, `NO_AUTH`) takes no token. Both are in [api.md](api.md#node-enrolment).

An **agent session invite** (`AgentSessionInvite`, core entity type 36) is a link a user makes for an agent to ask for a session of that user. It grants nothing by itself: every request it makes waits for the approval of the user. It is in [Agent sessions](#agent-session-invites).

## Approval and rejection

A cluster admin approves a user by a write of the group of user approval (`POST /v1/write`, group 14, ([api.md](api.md#entities-stated-as-a-viewer-holds-them))). The write states the user as the tree holds it with the status `ACTIVE`, and the create of one grant per entry, each with `exact_users` naming that user alone. A user never becomes active without the grants its approver chose, and nothing is granted automatically. A recovering user is approved with no grants, and a write that gives it one is refused by rule 141. A user that is active is refused by rule 4 (`UNCHANGED`). An agent session of a cluster admin is refused.

A cluster admin rejects a user by a write of the same group: one update that states the user as the tree holds it with the status `REJECTED`, and no grant. The user must be `UNAPPROVED_LOCKED`. A rejection of any other user, a rejection that states a grant, and an approval of a rejected user are refused by rule 141, and a second rejection by rule 4. The write deletes nothing, and no user is deleted by any write. A grant that names the user does not stop a rejection: the grant gives nothing to a user who cannot sign in.

## Recovery

A `UserRecovery` (`{id, user_id, link_key, expires_at, revoked_at?, redeemed_at?}`, core entity type 29, `cluster.user_recoveries`) lets whoever holds its link set the new credentials of one user. `POST /v1/user-recoveries/create` takes a user id, refuses an unapproved user (`409 user_unapproved`), makes the key of the link, stores it in the clear as `link_key`, and answers with the token `r_<recovery id>.<link key>`, valid for 7 days. A cluster admin is sent the recovery whole, so the Invites tab copies the link `/recover/<token>` again until it is followed ([Link keys](#link-keys)). A cluster admin revokes a recovery that is not redeemed by a write of the group of viewed updates, which sets `revoked_at`.

`POST /v1/auth/recovery/redeem` (`NO_AUTH`) takes the token and a password. In one write authored by the recovery (`AUTHOR_KIND_USER_RECOVERY`) it checks that the recovery is open (the key, not revoked, not expired, not redeemed), stamps `redeemed_at`, replaces the password, drops every passkey, ends every session the user held, revokes every agent session invite of the user that is open, and makes the user `RECOVERING_LOCKED` (`users.RedeemRecovery`). It then opens a session and answers with a `LoginResponse`. The lock is what makes a stolen link visible: the thief cannot act until an admin approves, and the owner finds its session ended.

A cluster admin is recovered the same way, by another cluster admin. The last-admin guard on grants is unchanged.

## Root key

A root key is recorded as a `RootKey`, an entity of the core stream (type 35): the secrets master key wrapped under an Argon2id key derived from the root key, with an optional `revoked_at` ([secrets.md](secrets.md#the-root-key)). There is no master password and no hash of the root key in the config. `secrets.Manager.VerifyRootKey` accepts a key when it opens the wrap of a `RootKey` that is not revoked, and returns the id of that `RootKey`. It needs neither the machine key nor an unlocked store. The installer generates the root key with the primary database and prints it once (`Root key: <key>`); the key itself is never stored.

The root key opens no session. Each request below carries it in its body, is `NO_AUTH`, and is rate limited at 0.2/s burst 10 per IP (the `/v1/root/` prefix in `run.go`):

- `POST /v1/root/admins/list` answers with the cluster admins (`user_id`, `name`, `status`). It writes nothing.
- `POST /v1/root/admins/create` creates an `ACTIVE` user with a `cluster_admin` grant in one write authored by the root key (`AUTHOR_KIND_ROOT_KEY` with the id of the `RootKey` the key opened, `apigen.RootKeyAuthor(id)`, and no session), then opens a session for it.
- `POST /v1/root/admins/recover` replaces the credentials of a cluster admin, ends its sessions, revokes its open agent session invites and leaves it `ACTIVE`, in one write authored by the same `RootKey` (`users.RecoverWithRootKey`), then opens a session. A user who is not a cluster admin is `403 root_key_not_admin`.

A wrong key is `401 invalid_root_key`, and so is a key whose `RootKey` is revoked; a cluster with no `RootKey` that is not revoked is `503 no_root_key`. The page at `/root-key` holds the key in memory for the steps of one visit and is offered only to a visitor who is not signed in. The root key does nothing a signed-in cluster admin does: it creates no invite, approves nobody and recovers nobody but a cluster admin.

`POST /v1/root-key/rotate` (a human session with `update` on `cluster`) creates a `RootKey`, revokes the one before it in the same write, and answers once with the new key (`secrets.Manager.RotateRootKey`). The old key stops working with that write: its `RootKey` stays as a record with `revoked_at` set, and the primary refuses it in the root key requests, in the unlock and in a restore. `RootKeyRotationDue` is true while the `RootKey` that is not revoked was not created by a user, which is the case for the installer's key, for a key made by the host command, and for the key of a cluster from a release up to v0.0.643, whose `RootKey` v0.0.644 made as the primary's node. The secrets status sidecar carries it as `root_key_rotation_due`, and the dashboard asks a cluster admin to rotate until it is false. It also asks a cluster admin to make a root key while the cluster has no `RootKey` that is not revoked. The same key unlocks the secrets of a restored database (`POST /v1/secrets/unlock`, the installer's `--root-key`).

With the primary stopped, `opendeploy primary new-root-key` on the primary machine rotates the root key with the machine key, as the primary's node, and prints the new one (`primary.NewRootKey`). It is the way back when the root key is lost and no cluster admin can sign in.

## Self-service account

`GET /v1/account` returns the caller's `AccountView`: name, email, whether a password is set, `status`, `cluster_admin` (the page shows the invite, approve, reject and recover controls on it), and the passkeys with their labels and times; never a hash. `POST /v1/account/rename` sets the name (`409 user_name_taken` on a clash). The primary builds a write of the group of viewed updates from it and submits it as the user, so the rules are those of the group. `POST /v1/account/password` sets, changes or clears the password: the current password is required whenever one is set, the new one must be at least 8 characters, and clearing is refused with `409 last_way_in` while the user has no passkey. `POST /v1/account/passkeys/delete` removes a credential by id and is refused with the same error when it is the last passkey of a user without a password. A locked user reaches all of these, so it can add a passkey or correct its name while it waits.

## Bearer tokens

A token is `<kind><session id>.<secret>`: `u_` for a user session and `a_` for an agent session. The id is the row's `session_id`, a TEXT column beside its integer primary key, and the secret is 32 random bytes. Nothing in the token is trusted on its own: `VerifyAuth` splits it, loads the row by id, rejects a revoked or expired session, compares `sha256(token)` against the stored `token_hash` in constant time, and takes the user from the row. There is no signature, no signing key, and nothing to rotate; a replica needs only the session rows to verify every outstanding token. The tokens of an invite (`i_`), a recovery (`r_`), a node invite (`n_`) and an agent session invite (`ai_`) have the same form with the entity id in place of a session id; they are never bearers, and `VerifyAuth` refuses any other prefix.

Only the hash is stored, so a copy of `primary.db` carries no usable credential. The hash of a 256-bit random token cannot be reversed, so it needs no salt or key stretching, but it is still integrity-sensitive: whoever can write a row's hash can log in as that session, which is why session writes sit behind the same authorisation as user management.

Sessions:
- **User session**: `u_` token, 2-day expiry, held by a user. Opened by password login, passkey login, an accepted invite, a redeemed recovery, and the two root key requests. Each session is one row of the `user_sessions` table (`id`, `session_id`, `user_id`, `created_at`, `expires_at`, `token_hash`, `revoked_at`, `requesting_address`, `user_agent`, and the `metadata` of its last write, a `WriteMetadata`), materialised from the write log; the owner reads them on the state stream and revokes them under `/v1/user-sessions/`. Nothing is written per request: a create at login and one update at revocation. A session has no kind: what its user may reach follows from the status of the user, read on each request.
- **Agent session**: `a_` token, 6-hour expiry. Issued under `/v1/agent-sessions/` for command-line, script, and agent use.

There is no session without a user and no session that is a link. The conversion from format 4, which the releases up to v0.0.641 ran, left the root and link sessions of earlier releases out of the log ([api.md](api.md#a-log-that-a-conversion-wrote)).

The token is a first-party credential presented only to the primary that issued it, so it follows the pattern of opaque server-side sessions rather than signed assertions. Signed tokens earn their place when the verifier is not the issuer, which is the identity-provider hand-off; here the passkey ceremony is that hand-off, and the session that follows it is ours.

`GET /v1/auth/current/session` is an authenticated validation endpoint that echoes the caller's current bearer token, session id, expiry and the status of its user from the session row without minting a new one. The frontend uses it on app startup to confirm persisted auth state and to force re-login on `401`.

### Agent sessions

An agent session is a 6-hour bearer token for command-line, script, and agent use. The lifetime is deliberately shorter than the 2-day browser session because these tokens get pasted into shells and end up in history files and CI logs.

There are no scopes. Nothing is withheld at the token layer: the only thing that narrows an agent is the authz layer, which sees any `a_` token as **delegated** and matches only rules with `delegation_allowed`. Under the builtin templates that means an agent can see and create secrets but not reveal, change, or destroy one, and cannot view logs (which can echo secret values) — see [the authz layer](#authz-layer-backendappprimarydomainauthz) — and an operator writing custom rules is free to decide otherwise. There is no separate list of things agents may not do.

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

Rows are not garbage collected; finished sessions accumulate as a record of what was issued and from where. User sessions follow the same pattern: `user_sessions` rows are created on login and revoked once, each by a write operation, and published as `USER_SESSION` entities to their owner. No write deletes a session. The sessions of a rejected user stay as they were and resolve to nobody. The browser marks its own row by comparing the id with `LoginResponse.session_id`.

## WebAuthn passkeys

Passkeys use the FIDO2/WebAuthn standard via `github.com/go-webauthn/webauthn`. Discoverable resident keys and user verification are required.

### Relying party configuration

- When HTTPS Web UI is enabled, the RP ID is the first Web UI hostname (`https_web.acme_hosts`, `localhost` when the list is empty) that is a DNS name, or `localhost` when every hostname is an address. The origins are each hostname under each enabled scheme, with the listen port when it is not the scheme default. `OPENDEPLOY_PASSKEY_EXTRA_ORIGINS` can append comma-separated additional origins, such as test tunnels with explicit ports.
- When only HTTP Web UI is enabled, the RP ID is `localhost` whatever the hostnames, and the origins add `http://localhost` with the HTTP listen port and the Vite dev server `http://localhost:5173` to those of the hostnames.

### Registration flow

Requires a session, of an active or a locked user: a user registers passkeys for themselves from Users & access › You, on the invite, recovery and root key pages right after the request that set their password, or on the page a locked user waits on.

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

- **Login** (`POST /v1/auth/password/login`, `NO_AUTH`). Username plus the user's password → a session, identical to a passkey login, recorded in `user_sessions` and revocable from the Sessions page. A locked user signs in like any other and the response carries its `status`. A wrong password, an unknown name, or a user without a password all answer `401 invalid_password_login` ("Invalid username or password") after verifying against a decoy hash, so the response time does not reveal which. Rate limited at 0.2/s burst 10 per IP, the same as an invite accept, a recovery redeem and the root key requests. Usernames are matched trimmed on both sides.
- **Require passkey.** `ClusterSettings.auth.require_passkey` (installer `--require-passkey true`, restore override `REQUIRE_PASSKEY`, Settings → Authentication) turns password login off: the endpoint answers `403 passkey_required` and the login page shows the passkey button alone. The old `auth.password_login_enabled` field is kept in the proto for decoding older logs and is no longer read; `--password-login` is accepted and ignored.
- **Discovery.** `GET /v1/auth/methods` (`NO_AUTH`, exempt from the `/v1/auth` family rate limit because every auth page fetches it on mount; the frontend keeps the answer for a minute) reports `passkey_login_enabled` (false when the WebAuthn service could not be initialised, see below), `require_passkey`, and whether a local CA is available for download. The login, root key and landing pages read it, because none can see cluster settings before a session exists. The request is deferred to a microtask in `frontend/src/state/authMethods.js`: the API client reads the login state synchronously to build its auth header, and a page constructed inside the reactive route binding would otherwise capture a dependency on the login state and be rebuilt mid-flow when a token is stored.
- **Passkeys stay optional at startup.** `webuihandler.New` fails on a relying-party configuration the WebAuthn library rejects only when `require_passkey` is on; otherwise passkeys are logged as unavailable, the passkey routes answer `503 passkeys_unavailable`, and the login page says so. A password install can therefore never be locked out by its passkey configuration.

Over plain HTTP a password crosses the network in clear text. The installer prints a warning for `--http-only` on a non-loopback listen; the intended remedies are a loopback listen with an SSH tunnel, or HTTPS.

### Relying-party derivation

The Web UI hostnames setting (`https_web.acme_hosts`, installer `--web-hosts`) is the single source for both the certificate names and the WebAuthn relying party, in every mode. It defaults to `localhost` for HTTP-only and self-managed TLS installs. The RP ID is the first hostname that is a DNS name (WebAuthn forbids IP addresses; an address-only list falls back to `localhost`). Origins are every hostname under every enabled scheme, with the listen port appended when it is not the scheme default, plus the Vite dev server in HTTP-only mode and `OPENDEPLOY_PASSKEY_EXTRA_ORIGINS`. So `--http-only true --web-listen 127.0.0.1:9090` yields `http://localhost:9090`, and `--web-tls-self-signed true --web-listen :8443 --web-hosts mybox.local` yields `https://mybox.local:8443`.

### Local CA for self-managed TLS

Self-managed Web UI TLS without an operator-supplied bundle (installer `--web-tls-self-signed true`; a bundle is `--web-tls-cert-pem-file`, and the two are mutually exclusive) serves a leaf issued by a locally generated CA (`pki.EnsureWebUILocalTLS`), not a bare self-signed leaf, so the operator trusts one thing once and the leaf can be reissued freely. The CA and leaf live in the internal secrets store; the CA certificate is also written world-readable to `<data dir>/web-ca.crt` and served unauthenticated at `GET /v1/tls/ca.crt` while the UI is actually being served under it. The leaf covers the configured hostnames, the listen host, `localhost`, and the loopback addresses, and is reissued at startup or on a settings save whenever it no longer covers those names, was not signed by the current CA, or is within 30 days of expiry. The installer prints trust instructions for the OS and browser stores after such an install, and the login page carries the same instructions behind a **Trust the CA** button on its connection panel (a three-step overlay with the PEM inlined into each command and the CA fingerprint shown for checking) so an operator who continued through the warning can install the CA and reload.

## Access control

Two layers gate every request, but only one of them carries policy. The **status layer** is token-level and answers a single question — may a locked user use this route: each route in `api-contract/api_service.proto` declares an `AccessPolicy` checked by `VerifyAuth` before the handler runs. The policy option is cleanproto's generic `ANY_OF` list of labels; this project uses exactly two, `full` and `locked`, and a request satisfies a route when the label of its user is listed (`policyLabel` in `apigen/policy_ext.go`: `locked` for a user whose status is not `ACTIVE`, `full` otherwise). Ordinary routes declare `full`; the routes a locked user needs declare both. The **authz layer** is where access is actually decided, per user, entity, and space: handlers ask `app/primary/domain/authz` whether this user may perform this verb on this entity in this space. Both must pass.

There is deliberately no third layer. Route-level special cases for delegated tokens (an agent token used to have `secrets_access` stripped from it) have been removed: if agents should not do something, that belongs in a rule, where an admin can see it and change it.

### Scope layer

Route policies:
- `NO_AUTH`: no token required.
- `ANY_OF`: requires a live session whose user has one of the listed labels (`full`, `locked`).

Labels in use:
- `full` — an active user. Every authenticated route carries it, including the secrets routes; what the caller may do with any of them is the authz layer's decision.
- `locked` — a user awaiting approval. Listed beside `full` on `GET /v1/auth/current/session`, `GET /v1/account`, `POST /v1/account/rename`, `/password` and `/passkeys/delete`, the two passkey registration routes, and `POST /v1/user-sessions/revoke`. No route lists it alone. The event stream routes do not list it, so a locked user receives no state.

`VerifyAuth` reads the route's policy from the generated mux, skips validation for `NO_AUTH`, resolves the bearer token to its session row (hash match, not revoked, not expired), checks the status of the row's user against the policy, and populates the request context with the resolved user, session id, and expiry. `a_` tokens (agent sessions) additionally mark the request **delegated** (`Context.Delegated`, a request-context flag that is never persisted and reaches the authz layer as `RequestedAccess.Delegated`) — the authz layer uses this below.

### Authz layer (`backend/lib/authz`, `backend/app/primary/domain/grants`)

The rules of the access model are functions of the grants and templates they are given (`lib/authz`). Two holders evaluate them, over the grants of the state trees:

- `grants.Service` answers a handler: the check of a route, the scope of a viewer, and the checks of a write that is not an operation of `Engine.Submit`. It holds the rules as of the last write.
- The engine answers for an operation of `Engine.Submit`, which is every `POST /v1/write`. It reads the permissions from the author of the operation, inside the operation, so the check and the write read one state ([api.md](api.md#submit)). A handler does not check the permissions of such a write first. The one exception is the admission of an update of the cluster settings, which the handler makes only for a caller that may update the cluster ([api.md](api.md#admission)).

Access is decided by **grants** evaluated against a `RequestedAccess{verb, space, entity type, entity id, delegated}`; everything not granted is denied. A grant (`AuthzGrant`) is an entity of its own. It applies what it grants to the users its selector names: `users` is `exact_users` (the listed users, at least one) or `all_users_excluding` (every approved user but the listed ones, including users approved later; the empty list is every approved user). A grant applies to **approved** users alone: a user that is `ACTIVE` or `RECOVERING_LOCKED`. A user who followed an invite and was not approved, a rejected one among them, holds no grant. A write of a grant whose `exact_users` names such a user is refused (the law `AuthzGrant.AuthzUserSelector.exact_users_approved`, checked in the `Context` of the grant type against the users as the write leaves them, so the approval of a user states its grants in the same write). A grant for every user does not select such a user: `Rules.Selects` is the one answer to whether a grant applies to a user, read by the evaluation and by the scope of a viewer, which is sent the grants that apply to it. It reads `Trees.Approved`, the set of the approved users, and `Trees.AccessGen` moves when a user enters it. The list of `all_users_excluding` may name a user of any status. What it grants (`AuthzGrant.grant`) is either a direct `rule` or a `template{template_id, args}` reference to a **grant template** with bound arguments. A grant also has an optional `name` (unique among grants where present), a `disabled` flag (a disabled grant is stored and shown and never evaluated) and a `builtin` marker. A rule (`AuthzRule`) is an `effect` and a `selector` of four positions, `permissions`, `spaces`, `entity_types`, and `entity_refs`; each position is a record with exactly one of two lists set, `exact_…` (the values the rule covers) or `all_…_excluding` (everything but the listed values, the empty list being the plain wildcard). An entity reference names a deployment and no other entity (see [A rule names single deployments](#a-rule-names-single-deployments)). In a template rule (`AuthzTemplateRule`) each position is instead `argument{argument_id}` or `selector{…}`, and a grant binds every argument with values of the argument's kind. The effect is `allow{delegation_allowed}` or `deny{delegated_only}`: `delegation_allowed` controls whether an allow matches delegated (agent-token) requests and `delegated_only` narrows a deny to them. There are no global rules: a rule for everyone is a grant whose selector is `all_users_excluding` the empty list. `HasAccess` considers the enabled grants that select the user. It checks their denies first, then their allows, so a deny from any grant that selects the user beats every allow. Denies are skipped for the `access` entity type and the validator refuses a deny whose exact entity types name it (`400 access_invalid`, "rules cannot deny the access entity"), so an admin cannot deny themselves out of repairing a bad rule. An allow may target `access`: it only adds.

Two builtin templates are written in the genesis block of a cluster: `cluster_admin` (everything) and `space_admin(spaces)` (everything in the bound spaces except `use_host_mounts`, `use_host_network` and `use_privileged_ports`). Each then carries two delegable rules that together define what an agent session inherits:

- everything **except the `secret` entity type and the `view_logs`, `use_host_mounts`, `use_host_network`, and `use_privileged_ports` verbs**, in every space except 0 (or the bound spaces) — cluster-level entities stay human-only by default, host access requires an explicit grant, and logs stay off-limits because a deployment can echo secret values into them, which would sidestep the secret rule below;
- `view` and `create` on `secret` in the same spaces — an agent can see which secrets exist, mint a credential, and wire it into a deployment, but cannot reveal, edit, or delete one. Wiring a secret into a deployment the agent controls does place the value in that workload; see [accepted positions](#accepted-positions) for what the reveal verb does and does not bound.

`use_host_mounts`, `use_host_network` and `use_privileged_ports` are additional permissions on the `deployment` entity. A create requires the normal `create` permission plus the permissions implied by the proposed spec. Every update requires normal `view` and `update` access plus the host permissions implied by either the saved or proposed spec. This includes version changes, start/stop, full spec replacement, and removing host access. A move to another space is a clone and a delete (see [Space moves](api.md#space-moves)): it requires `delete` on the deployment, `create` in the destination with the host permissions the spec implies there, checked with no deployment id as a create checks them, and `update` on every deployment and network policy the move rewrites. A grant scoped to the old deployment id does not reach the clone. A move of a secret, a plain value or an asset to another space requires `delete` on the object, `create` of its kind in the destination, and `update` on every deployment whose pin is rewritten. Custom host mounts are `workload.container.runtime.mounts`; managed default volumes, cross-deployment volumes, and asset mounts do not require `use_host_mounts`. A proposed spec with `HOST` networking requires `use_host_network`; the schema rejects an unspecified mode (`NetworkingMode` is `VIRTUAL` or `HOST`), and the conversion of a v0.0.615 log turned every unspecified mode into `HOST`, which is what the runner did with it. A saved spec in any mode but `VIRTUAL` requires `use_host_network` on update. A virtual-mode spec requires `use_privileged_ports` when it claims a host port below 1024: any `portForwarding` entry with such a `hostPort`, TCP or UDP, or a `tlsPassthrough` route whose `hostPort` is set to a port below 1024 other than 443 (`claimsPrivilegedPort` in `webuihandler/deployments.go`). HTTPS routes and passthrough on 443 share the node's ingress ports and need no extra permission. The permission decides who may take a low port; whether the port is free is a separate write-time check (see [networking](networking.md)).

Human cluster admins receive all three host permissions across all spaces. Space admins and agents receive none of them from the builtins. Administrators may add scoped grants; an agent receives such a grant only when `delegation_allowed` is set. A deny from any grant that selects the caller still takes precedence. A scoped host permission limits where the caller may submit changes, but the exposed host resources can affect other spaces on that node. See [host access responsibilities](../product/deployments.md#host-access-permissions).

The built-in templates and the built-in grant are written once, in the genesis block of a cluster. A release that changes the definition of one brings a migration that writes the update under the existing ID. Grants refer to that ID, so existing users adopt the new policy without grant rewrites. Up to v0.0.643 every start of the primary compared the stored built-ins with the definitions of its release and wrote the difference; no release since v0.0.641 changed one. No custom-rule migration accompanies these permissions: a custom rule or template whose permissions are `all_verbs_excluding` a list written before a permission existed conveys the new permission from the first start on the release that adds it. `use_privileged_ports` was added in v0.0.619. The same holds for an entity kind: the `domain_policy` kind was added in v0.0.622, and a custom rule whose entity types are `all_entity_types_excluding` an older list conveys it from the first start on that release.

Two defaults replace what used to be a per-template "directory rule". First, **node visibility is derived**: a node is visible when an explicit `node:view` grant covers it *or* the [node access policies](../product/deployments.md#node-access-policies) let it run a space the caller can see (space 0 holds no deployment, so no node runs it). The default policy lets every node run every space, so a space-limited operator sees every node until an admin denies one their spaces. A node access policy write makes every open state stream compute its scope again, and a node the viewer no longer sees is removed in the frame of that block. Renaming or draining a node still requires `node:update`, and evicting one `node:delete`; a derived-visible node without the verb reads as 403, not 404. Second, a **built-in grant** `default_user_visibility` (`allow view on all users by user + agents`, for all users) makes the user roster visible to everyone so audit displays can resolve names. It is marked `builtin = USER_VISIBILITY`. `authz.Open` writes it when no grant carries the marker and resets it to the shipped definition when it differs (`ensureBuiltinGrants`). The shipped definition is enabled, so a built-in grant that an earlier release left disabled is enabled again at the first start. A built-in grant cannot be deleted, edited or disabled: every write to it is refused with `access_builtin_grant`. An admin who wants the roster closed to some users writes a deny grant for `view` on users that selects them; a deny beats every allow, and reverse lookups then degrade to "unknown" in the UI for those users. Note the grant touches space 0, so the `_system` space row is visible to every user via `SpaceVisible`.

These are defaults, not guarantees. An admin who writes a rule with `delegation_allowed` covering `secret : reveal` gets exactly that; nothing outside the rules second-guesses it. `PostV1SecretsGenerate` is what makes `secret : create` a safe verb to hand an agent: it takes a name and a specification, seals the value it produces, and returns only metadata — see [secrets.md](secrets.md#server-side-generation). `PostV1SecretsCreate`, where the caller supplies the value, additionally requires `secret : reveal` in the target space: a caller that chose the value knows it, so a value-supplying create is treated as a read.

The `access` entity kind also gates the node access policies, with the ordinary `view`, `create`, `update`, and `delete` verbs checked in space 0. Deciding where a space may run is part of deciding who may reach what, so it sits with grant templates and grants for now; a separate kind for node access can be split out later. A caller without `access:view` receives no policies on the state stream and reads a write to one as 404. What that caller needs, the spaces each visible node may run, arrives as the stream's `node_access` sidecar.

The `domain_policy` entity kind gates the [space domain policies](networking.md#domain-policies) with the ordinary `view`, `create`, `update`, and `delete` verbs, all checked in space 0. It is its own kind rather than part of `access` so that deciding which space owns which hostname can be granted without the right to rewrite grants. `cluster_admin` holds it because it holds everything. `space_admin` does not, since its spaces never include 0, and an agent session does not, since the delegable rules exclude space 0. A caller without `view` receives no policies on the state stream and reads a write to one as 404; the refusal a deployer meets on save names the hostname and the deny, which is all they need to act on it.

### Link keys

The four links (`UserInvite`, `UserRecovery`, `NodeInvite`, `AgentSessionInvite`) each hold the key of their link in the clear, as `link_key`. The token of a link is its kind (`i_`, `r_`, `n_`, `ai_`), the id of the entity, a dot and the key. Whoever is sent the entity forms the token and so the link, and each page that lists links copies the link of an open one again.

- A request that follows a link compares the key it states with `link_key` in constant time. An entity with no key matches no token.
- A user invite and a recovery get their key from the primary, in the request that creates them. A node invite and an agent session invite get it from the browser that creates them, as a field of the create.
- An invite states a `max_uses` of 1 to 1000 when it is created (`laws.LinkUsesForm`, `laws.MaxLinkUses`). A recovery is followed once.
- `link_key` is fixed after the create. A revoke sets `revoked_at`, and whoever made a link revokes it and makes another when they want the link to change.
- A link of a release up to v0.0.644 held the SHA-256 of the secret of its token and no key. v0.0.645 revoked every such link that was not revoked, at its first start (`users.RevokeLinksWithoutKey`, a write of the primary's node). The hash is field 3 of each entity in the log of that time and is read by nothing.

Stated by the user on 2026-12-07: a link is made to be shared, the write log is held by the primary alone and is not public, and the admins decide when to rotate a link and how strict to be. See AP-4.

### Accepted positions

These are deliberate properties of the access model, recorded so that reviews classify them as documented authority (Informational under [security-severity.md](security-severity.md)) rather than as findings. A review that disagrees with one should propose changing the position here, not file the behaviour at a higher severity.

**AP-1 — Two permissions grant access to a secret value.** `secret : reveal` is the direct path and is a confidentiality boundary for it: without reveal, no API call returns a plaintext. It is not the only permission that gives access to the value. `deployment : create` or `deployment : update` in a space from which a secret can be bound (the deployment's own space and the global space, per `validateRefSpaces`) gives indirect access: the caller binds the secret into a workload they control and the workload reads its own environment. A deployment write that adds a reference to a secret requires `view` on the secret and no other secret grant, so a principal has access to a secret's value if they hold reveal on it **or** view on it with deployment create or update in its space or, for a global-space secret, in any space. To keep a value from a principal, withhold reveal and also view on the secret or those deployment permissions; withholding reveal alone withholds only the direct path. This is intentional: requiring a secret grant on every deployment write would make deployment authorship depend on secret administration, and a space admin who can run arbitrary workloads in a space is trusted with what those workloads can bind. The asymmetry with a write that states the value of a new secret, which requires reveal, is deliberate too: choosing a value is knowing it, whereas obtaining a bound value requires building a workload that exposes it.

**AP-2 — The builtin agent defaults are a guard rail against accidental disclosure, not an isolation boundary.** Delegated sessions are denied reveal and `view_logs` so that no ordinary agent action, including a workload echoing its environment into logs, hands a plaintext back to the agent. An agent that holds deployment create in a space still has indirect access under AP-1 by deliberately building a workload that exports the value. Operators who need an agent kept from a secret's value must scope its deployment permissions away from the secret's space, or keep the secret out of the global space.

**AP-3 — The space domain policies decide which space may publish a hostname, and so which node holds its certificate.** A deployment may declare an ingress route for any hostname the policies allow its space. The built-in policy `default_ingress_domains` allows every space every hostname, so on a cluster with no other policy two spaces may publish one hostname on different nodes or under different path prefixes. Each node that publishes a route of a hostname is given the certificate and key of that hostname and serves it for the deployments it publishes. This is the only way to the key: the certificate is an internal secret of space 0 that no user reveals and no deployment binds. An administrator who wants a hostname kept to one space writes a policy that denies it to every other space, and a route for it from another space is then refused at write time. Sharing a hostname across spaces where no policy forbids it is the administrator's configuration, not a finding, and the default is a product decision (see [security-severity.md](security-severity.md#policies-an-administrator-configures)). A policy write that would leave a deployment holding a hostname its space is no longer allowed is refused, for the current version of a deployment and for a version an instance still runs, so the policies in force describe every route a node serves.

Entity-to-space mapping: deployments, secrets, plain values, assets, and folders live in their record's space (values normalize a requested space 0 to the global space (space 1) — `nodes.NormalizedUserSpaceID` — and checks gate on the effective space). Spaces are their own entity with the space's id. Nodes, users, cluster settings, the config export, enrollment, secrets-store recovery/unlock, access management itself, and space domain policies are cluster-level: checked in space 0 against the `node`, `user`, `cluster`, `access`, and `domain_policy` entity types. Space *creation* is also cluster-level (the new space has no id yet).

Space 0 is fenced before any grant is consulted (`authz.SystemSpaceAllows`, called from `HasAccess` and from the handler's `canAccess` so the nil-authz test path cannot skip it): a plain value or asset request in space 0 is refused for every verb and every caller, and so is deployment *creation* in space 0 (`deployments.SystemSpaceErr`, also enforced in the domain validator and for space reassignment). A secret request in space 0 is left to the grants: space 0 is the cluster admin's space, and a user holds a secret permission there through a grant at the cluster level. OpenDeploy's own key material is in space 0 under the name prefix `internal.`; a user with `secret:view` at the cluster level sees those secrets listed, and the secret handlers refuse every other verb on them by name (`webuihandler.userSecret`, see [secrets.md](secrets.md#space-0)). The self and netproxy deployments there stay viewable, updatable, and log-readable under the usual grants. The fence is entity-typed rather than a rule about the space because the cluster-level checks above also name space 0.

Handler enforcement lives in `webuihandler/access_enforce.go` (`requireAccess`, `requireEntityAccess`) and follows one convention: an entity the caller cannot `view` reads as **404** (its existence is not leaked); a viewable entity without the requested verb reads as **403** `access_denied`. Moving an entity between spaces needs `delete` on it in the source and `create` of its kind in the destination, and `update` on each referrer the move rewrites. List endpoints filter to viewable items instead of erroring. Enforcement is active whenever `Handler.Authz` is wired, which `webuihandler.New` always does; handler tests that construct a bare `Handler` without it run unenforced.

The state stream (`PostV1GlobalEventStream`) sends each connection the part of the state trees in its scope. `viewscope.Compute` derives the scope from the same rules the endpoints check, and [api.md](api.md#scope) lists what each path needs. In short:

- A list of a space (deployments, secrets, plain values, assets) is taken with `view` on its kind in the space. A list of deployments can leave out the deployments a deny names, or take only the deployments an allow names.
- The cluster-scoped entities (system config, space domain policies, node access policies, every grant, every user) are all or nothing on the space-0 check.
- Nodes and node statuses are taken for each node through the derived-visibility rule above.
- A space leaf is taken when any enabled allow grant that selects the user touches that space (`SpaceVisible`), not only explicit `space:view`.
- Every user receives the template catalogue, its own user and the grants that select it, disabled ones included, so the UI can describe what it holds. A viewer with `access:view` receives every grant.
- A cluster admin takes the invites and the recoveries. A viewer who takes the user list and is not a cluster admin does not take the locked users, except itself.

A write of a grant, a grant template, a space, a node, a node access policy, a network policy, a deployment or a user makes every connection compute its scope again (a user, because a locked user enters and leaves the user list of a viewer who is not a cluster admin). A connection whose scope changed receives the difference in the frame of that block: a removal for what it no longer takes and the leaves of what it gained. No snapshot is sent.

Lifecycle guarantees:
- A user becomes active with the grants its approver chose, in the same block; nothing is granted automatically. A cluster admin created by the root key receives its `cluster_admin` grant in the block that creates it.
- A write is refused (`409 access_last_admin`) when it would leave no enabled grant conferring `create` on the `access` entity: a delete, a disable, or an update that changes what the grant grants. Self-lockout needs the root key otherwise, and that is a recovery path, not a UX. The guard asks that an approved user holds such a grant, and not that the user can sign in: a user in recovery counts, and so does one who lost its credentials. A grant that names users names approved ones, by the law of a grant. A grant for every user counts while an approved user is not among the ones it leaves out (`Held.GivesAdmin`). A grant that selects service accounts does not count, since no user holds it. No write of a user takes a user out of the approved ones, so the guard runs on a write of a grant or a template alone.
- A grant write names only users that exist (`requireUsers`, inside the write operation). User ids are sequential, so a grant for an id not yet in use would hand access to whoever is created next.
- A grant and a grant template are written through the one write ([api.md](api.md#the-one-write)): a mutation states the version after the one the caller read, and a grant written since then is refused with `409 version_conflict`. A name another grant holds is refused with `409 access_grant_name_taken`.
- A user approved with grants (a write of the group of user approval) receives one grant per entry, each with `exact_users` naming that user alone, in the block that makes the user active.
- The Users page adds its own rails ahead of that error (`grantRevokeBlock` in `frontend/src/lib/authz.js`): a `cluster_admin` grant shows a padlock instead of a revoke × when it selects the signed-in user or is the last enabled `cluster_admin` grant in the cluster, and any other `cluster_admin` revoke asks for confirmation first. These are narrower than the backend guard — they watch the one grant template rather than every access-managing grant — so the 409 remains the real backstop.
- Anyone holding `access:create` can grant any access, including more than they hold themselves. There is no attenuation; access management is full trust.
- The Users page's rule explainer (`frontend/src/lib/authzExplain.js`) renders what a rule allows from three tables of the verb × entity pairs the handlers check: `APPLICABLE` (every pair), `SYSTEM_APPLICABLE` (the part checked in space 0: the cluster-level types, node `view_logs` among them, and space creation; no deployment is in space 0) and `SPACE_APPLICABLE` (the part checked in a real space). A handler that starts checking a new pair, or stops, must update them; `authzExplain.test.js` pins the partition. `view_logs` is a permission of a deployment and of a node. On a node it reads the logs of its agent and its proxy (`node_component` on `/v1/deployments/log-query`, `logQueryTargetNode`) and the metrics of its proxy (`node_component` on `/v1/metrics/query`, and the entries of the proxy in `/v1/metrics/latest`), checked in space 0 with the id of the node. An upgrade of the software of a node needs `node:update`, with no permission of its own ([api.md](api.md#the-software-of-a-node)).

Deliberately unenforced: `PostV1ReposValidate` (a stateless validation helper touching no entity), the secrets-status field of the stream and of `/v1/global/events` (two booleans every secret-capable page needs), and the personal auth/passkey/agent-session routes, which stay scoped to `ctx.User.ID` as before.

### A rule names single deployments

`AuthzEntityRefTarget` has two alternatives: `deployment`, and `service_account` for a rule on the kind `service_account` ([Service accounts](#service-accounts)). This section is about the first. The targets that named a space, a secret, a plain value, an asset, a node, the system config, a user, a grant template, a grant, a space domain policy and a node access policy are removed and their field numbers are reserved.

- An allow and a deny may both name deployments. A deny keeps the users of a space from one deployment. An allow shows one deployment to a user outside its space.
- A secret, a plain value or an asset that needs other readers belongs in another space.
- A user allowed one deployment of a space it does not otherwise see receives that deployment and the space leaf. It reads the ids of the secrets, plain values and assets the deployment names, and not their names.
- A deployment create or update that adds a reference to a secret, a plain value or an asset requires `view` on that kind in the space of the value. A reference the saved spec already holds stays. The check is `requireViewOfAddedRefs` in `webuihandler/deployments.go`.
- A reference with no target is refused on write (`authz` validation). A rule logged by an earlier release with a removed target decodes with no target, and the conversion from format 4, which the releases up to v0.0.641 ran, refused a database that held one in a grant or a template ([api.md](api.md#a-log-that-a-conversion-wrote)).
- Grant templates, grants and node access policies share the `access` kind and have ids of their own. With no target for them, a rule can no longer name grant 5 and match template 5 with it.

**AP-4 — The key of a link is held in the clear and sent to whoever may see the link.** A user invite, a recovery, a node invite and an agent session invite hold the key of their link as a plain field, so the primary's database, the write log and its backup hold every open link, and a viewer who is sent the entity can follow the link: a cluster admin for a user invite and a recovery, a viewer with `node:view` and `node:create` for a node invite, and a user and its own agent sessions for an agent session invite. What a link gives is bounded by what follows it: a user made by an invite is locked until a cluster admin approves it, a recovery locks its user until an approval and ends the sessions of the owner, a node waits for a user to accept it, and a request for an agent session waits for its user to approve it. An invite states a limit of at most 1000 uses. A node invite is sent to the viewers who may make one, so a viewer reads no link of a node invite that it could not have made itself. This is a product decision the user stated on 2026-12-07, and a report that an invite or a recovery is readable from the state or the log by one of these viewers is not a finding.

## Service accounts

A service account is an identity a deployment runs as. A container of such a deployment calls the API of the primary with the grants of the account. The decisions behind the design, with their standing, are in [service-accounts.md](../future-work/service-accounts.md).

| Part | What it is |
|---|---|
| `ServiceAccount` | An entity of the core stream (type 33) with an id and a name. The name is a label and is unique. It belongs to no space |
| `AuthorKind` `SERVICE_ACCOUNT` | The kind of the author of a write a workload makes. The event names the account and the session of the instance (`EventSession.instance_session`) |
| `DeploymentSpec.service_account` | The account a deployment runs as. A deployment names at most one |
| `InstanceSession` | An entity of the core stream (type 34): the session one instance holds of its account ([The session of an instance](#the-session-of-an-instance)) |

### Access of an account

Access is evaluated for an account as for a user (`authz.Principal`, made by `authz.User(id)` or `authz.ServiceAccount(id)`). An account holds what its grants give it.

- A grant selects accounts through `exact_service_accounts`, an arm of its own in the user selector. A grant for all users selects no account, so the built-in `default_user_visibility` does not reach one.
- An account holds `view` and `run_as` on itself with no grant (`ownAccount` in `lib/authz/rules.go`). A deny that selects the account still beats it.
- An account is never a cluster admin, whatever its grants. It takes no invite, no recovery and no count of the trees, and it approves no user (`viewscope.Viewer.Admin` for what a viewer takes, and `View.admin` in `state/write_viewed.go` for the writes of users, invites and recoveries: both ask for a user). An account with a grant of every rule still holds each permission of that grant, `access` included, so it can write grants.
- A grant of accounts does not count for the last-admin guard.
- A write of a grant names only accounts that exist, as it names only users that exist.

### The kind and the verb

The kind `service_account` is cluster-level. A request on it is checked in space 0, and a request that states another space is refused before any grant is read (`authz.SystemSpaceAllows`).

| Verb | Meaning on `service_account` |
|---|---|
| `view`, `create`, `update`, `delete` | As for any entity |
| `run_as` | The author may write a deployment that names the account. The verb applies to this kind alone |

- A rule names a single account through the target `service_account` of an entity reference. A rule may name an account that does not exist, as it may name a deployment that does not exist.
- `space_admin` gives nothing on an account, since its spaces never include 0. An agent session receives nothing on an account under the built-in templates, since the delegable rules leave out space 0.
- A viewer takes the leaf of each account it holds `view` on (`cluster / service_accounts / <id>`). The other cluster-level kinds are all or nothing; this one is taken by element, so a user who may run as one account sees that account and no other.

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

A route states the labels of the sessions it takes in its policy (`AccessPolicy.CanAccess(label)`, `apigen.Context.PolicyLabel()`): `full` for an active user, `locked` for a locked one, and `account` for the session of an instance.

- 21 routes take `account`: the state stream and `/v1/global/events`, the one write, the move preview, the reads of deployments (history, versions, deleted, log query, run report, prepare output), the metrics queries, the releases, the repository check, the certificate check, the node exposure, the config export, and the asset content upload and download.
- Every other route answers 403 to the session of an instance. That covers the account of a user, sessions, passkeys, agent sessions, invites, recoveries, enrolment, the root key requests, and the reveal and the generation of a secret. A workload reads a secret through its environment and not through the API.
- On a route it reaches, an account is checked against its grants as a user is, and its writes are recorded with the account as author.

