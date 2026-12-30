# Rust client

Use `Client` for a web session and `ClusterClient` for a member. Clones
share a connection. The [generated operations](src/operations.rs) use the
shared [protocol](../protocol) and data model. Neither handle needs an
engine, a projection renderer or MatDB.

## Log queries

`Client::deployment_logs` returns `LogResults` for both reply formats.
Set `LogQuery.accept_compression` to `Some(Compression::Gzip)` to accept
compressed replies or `None` to request plain results. The browser opts
in from its Rust client. Run reports request ordinary results so the
primary can read the log lines.

The worker tries fast gzip for encoded results of at least 2 KiB and
sends `CompressedResult` only when it saves space including the wrapper.
The primary forwards the same gzip bytes from `QueryLogs` to
`DeploymentLogs`. The client checks the declared size against the 8 MiB
worker limit and verifies the single gzip stream before decoding the
result. WebSocket and HTTP/2 framing stay unchanged.

Upgrade workers and the primary before enabling compression in clients.
Older clients omit the new request field and still receive plain results.
Older decoders reject requests containing the new field.

## User profiles and credentials

For a self-rename, update the complete `UserProfile` from the caller's
projection with `Client::entity_writes`. Preserve the email. An administrator
approving a user sends the complete `User` to `Client::user_approval` with
the status change and any grants. The two records share an ID and have
independent versions.

Use `Client::passkey_login` for WebAuthn or `Client::key_login` for a
native key. In the latter exchange check the challenge's cluster ID,
then sign [the login digest](../../../spec/index.html#signing-inputs)
and send a `KeyAssertion`. The [signing phrase](../admin-key/src/phrase.rs)
derives a cluster-specific Ed25519 key locally. Send only the username,
public key and signature. Native keys work without a public origin.

A session permits reads. In both modes use a permanent key to sign
`EnableWrites`, then sign ordinary core proposals with the temporary
key. [Privileged operations](../../../spec/index.html#permanent-key-requirements)
require a permanent key directly. Register another permanent credential
before revoking the last one.

Create a fresh Ed25519 key pair for each copy of an invitation or recovery
link. From the issuer's user session, call `Client::register_link_key`
with the proposed create signed by the issuer's temporary key. Use the
returned key ID when building the URL. All copies share the limits of the
parent invitation.

Before `Client::check_signed_link`, sign
`SignedLinkCheck::digest(operation_id, key_id)` with the copy key from the
link. Check the returned cluster, operation, key ID and public key against
the link. For recovery, validate the plan against the registered copy
with `RecoveryPlan::validate` before enrolling the replacement
credential. Preserve the WebAuthn handle during recovery. An administrator
must approve the recovered account before the user signs in again.
For administrator recovery the root signs `RecoverRootAdmin` and no
separate approval is required.

## Agent sessions

Generate an Ed25519 key pair. Decode the invitation fragment
`#invite=ai_<base64url(cluster ID || invite ID || key ID || seed)>`.
The cluster ID and seed are each 32 bytes. Both IDs are unsigned 8-byte
big-endian integers. Omit base64 padding. Use the seed to sign the
agent's public key, both IDs, current time and nonce with
[`auth::authority::agent_request`](../auth/src/authority.rs). Pass the
result to `Client::request_agent_session`. Keep both returned
secrets private. Poll `Client::collect_agent_session` with the pickup
secret. Retain the `Approved` response and pass it to
[`auth::authority::activate_agent`](../auth/src/authority.rs) with the
pinned cluster ID, expected owner and original key pair. Poll again
with that key activation, signed in both modes. The bearer
credential from the original request becomes usable when the result
is `Active`. The key and bearer each have their own lifetime starting
at the acceptance of their active version.

Revoke the signing key and read session separately. While the read
session is live, pass its `SessionInfo` and the retained approval to
`auth::authority::revoke_agent_signing_key`, then submit the result with
`Client::revoke_agent_signing_key`. A successful key revocation can
return a block receipt without any visible changes.

To end read access, use `Viewer::session_revocation` with the current
`SessionInfo`, the target kind and ID, and the current time in milliseconds.
It builds a complete next-version update from the caller's projection.
Send it to `Client::revoke_agent_session` or `Client::revoke_session`
according to the target kind. Both use the authenticated caller and take
an unsigned proposal in either trust mode. If the viewer has no edit
base, fetch `Client::state_snapshot` and pass it to `Viewer::snapshot`.
Revoking the caller's own read session can return a metadata-only receipt.

## Service account writes

Enable the `workload` feature on Unix. Inside a container, request a session
on the socket supplied by the node. The client generates a new Ed25519 key
and a separate bearer secret. The node signs the session creation, including
the workload's public key, and returns the cluster ID and typed service
account. The client checks both account kind and ID against the resumed
session before signing. The private key stays in the client. Both trust modes require a
workload signature on every write. A bearer alone can resume a session.

With a connected client and its driver running, a workload using a cluster
service account granted `space.manage` can submit a signed create.

```rust
#[cfg(all(feature = "workload", unix))]
async fn create(client: &client::Client, now_ms: i64) -> Result<(), Box<dyn std::error::Error>> {
    use client::workload::Session;
    use datamodel::{entities::core::{Label, Space, SpaceNumber}, operation_id::client::ENTITY_WRITES, operations::Mutation};

    let socket = std::env::var("OPENDEPLOY_SESSION_SOCK_PATH")?;
    let session = Session::request(socket).await?;
    let info = client.resume_session(session.credential()).await?;
    let space = Space { id: SpaceNumber(0), name: Label("garden".into()) };
    let proposal = session.write(&info, ENTITY_WRITES, now_ms, [Mutation::Create(space.into())])?;
    client.entity_writes(proposal).await?;
    Ok(())
}
```

Pass the full operation ID of the receiving method to `SessionInfo::write`
or `Session::write`. The resulting `ProposedWrite` has a `ProposalHeader`,
ordered mutations and a signature field. The workload signature covers
the operation ID in the header. For prepared secret writes, call
`Session::sign` with the prepared write and its custody parts.

Each new proposal has a fresh 8-byte nonce. Preserve the proposal,
including time and nonce, when retrying a lost receipt. A second acceptance
is refused even if the proof changed. Check the outcome before creating
a fresh proposal. Renew by requesting a fresh session
after `session.grant().renew_after_seconds` and resuming with the new bearer.
Keep the session object for as long as the workload signs with that key.

## The root

Enable the `root` feature. A `root::Operator` holds a client, the cluster
ID, an optional `CheckpointPin` and the `RootKeys` of one phrase. Every
operation starts from `Operator::inventory`, which reads `RootRecovery`
and verifies the `ControlSequence` of the leader through
[control](../control): from the genesis that hashes to the cluster ID, or
from the checkpoint that matches the pin. The result is an `Inventory`
with the verified position, the head under the seal of the verified
leader, the keys and the recovery coverage. A leader that sends a forged
or shortened sequence, another checkpoint or coverage for other
recipients is refused. `root::verify` is the same check for a sequence
read from a file, for a signer of the incoming root or a grantee.
`root::check_status` compares a `ControlStatus` report with a verified
position.

A decision is built with `root::Proposal` on a verified position:
principals, grants, entitlements, standbys, distributors, the leader,
wrapping recipients and the three policies `root`, `recovery` and
`verification`. `finish` returns a `ControlSubmission` with no signature.
`root::decision_status` states the signatures it lacks by role,
`root::sign_decision` adds the ones of one key and `root::submit_decision`
relays it. A leader refuses a decision below the threshold.
`Operator::decide` does all of it in one call where the phrase reaches
the threshold alone. Its `incoming` keys sign for the resulting root when
the decision changes the signers. A running leader refuses a decision
that names another leader. Use the [handover procedure](../node/README.md#planned-handover)
to change leaders.

A write of the root (`AdmitAdmin`, `RecoverRootAdmin`, `RewrapRecovery`,
`RetireRecoveryCopies`) is a `ProposedWrite` from the inventory with the
control sequence number as its author. `root::write_status`,
`root::sign_write` and `root::submit_write` collect and send its
`RootWriteProof` in the same way. The proof binds the control head. When
the head moved the leader refuses the write as stale, `root::is_stale`
says so, and `Inventory::rebuilt` restates it on a new inventory for the
signers to sign again. `Operator::admit_admin` and
`Operator::recover_admin` are the one-call forms.

The signers pass a decision or a write of the root around as a file.
`root::decision_file` writes the line `decision <hex>` with the canonical
encoding of the `ControlSubmission`, `root::write_file` writes a line
`write <hex>` for each `ProposedWrite`, and `root::read_file` reads either
as a `SignerFile`. A rewrap or a retirement of many copies makes several
writes, each within the message that a tunnel with no session may send.
`root::writes_status`, `root::sign_writes` and `root::submit_writes` take
the writes of one file. A write that the leader already has counts as
repeated, so a submission that stopped halfway can be sent again.

[`root::report`](src/root/report.rs) states what a signature permits, for
the commands and the browser alike. `decision_changes` lists the control
facts that a decision ends and brings, with full public keys, the block
that a leader resumes from and the admitted nodes. `write_changes` lists
the admins, credentials and recovery copies of the writes, with the names
that `Operator::stated` reads from the leader. It prints a mutation that
it does not recognise as it is.

The leader verifies ten root signatures from one address at once and then
one a second, and answers `Busy` beyond that. The requests of an
`Operator`, `submit_decision` and `submit_writes` wait a second and ask
again. In a browser only `submit_writes` waits, with the pause that its
caller gives, and the other requests return the refusal.

`Operator::check_recovery` reads the stored copies of each recipient
reference with `RecoveryCopies` and reports the material that the keys of
the operator open. `root::unrecovered` lists the established material of
which no copy for the current recipient opened. `root::recovery_key` reads
a recovery key from the 32 bytes that a rotation saved or from a phrase,
and `root::stranded` names the current recipients whose key may leave the
root with the phrase of a signer. `Proposal::rotate_recipient` replaces the key of the
selected recipient and returns the private half, which the caller stores
before it submits the decision. `Operator::hold` takes such a key in
place of the one that the phrase derives. After a rotation
`Operator::rewrap` opens the copies of earlier references and seals them
to the current recipients in `RewrapRecovery` writes. `Operator::retire`
builds the `RetireRecoveryCopies` writes for one earlier reference. It
opens the current copy of each material first and refuses where one does
not open. It leaves the copies of the current reference and the last copy
of a material. `Operator::restore_custody` polls `RestoreCustody` for a
principal with an entitlement, opens the recovery copy of each key that
principal waits for and answers with a transfer sealed to its request.
It opens the copies with the custody key that the operator holds, which
after a rotation is the one given to `Operator::hold`, and stops at a
key of which that opens no copy. It returns the number of keys the
principal lacked, once the principal holds them all.

`root::bundle` is the signed installation bundle of one phrase.
`root::bundle_of` makes the bundle of several signers,
`root::sign_bundle` adds the signature of one of them, `root::verify_bundle`
checks a file and `root::bundle_digest` is the value the operators
compare.

### Participant transport

`Proposal::replace_transport_key` updates the principal's TLS fingerprint.
The current signing key may authorise this change alone. A root threshold
can also authorise the change. See the [rotation procedure](../../../docs/engineering/secrets.md#rotating-a-participant-transport-key).

## Custodial rotation

A workload with `custody.rotate` can request the next epoch for one
scope. The ingress scope and the leader scope require a cluster-wide
grant. With the workload session above, the request is an ordinary signed
write.

```rust
#[cfg(all(feature = "workload", unix))]
async fn rotate(
    client: &client::Client,
    session: &client::workload::Session,
    info: &datamodel::protocols::SessionInfo,
    scope: datamodel::custody::Scope,
    now_ms: i64,
) -> Result<(), Box<dyn std::error::Error>> {
    use datamodel::{operation_id::client::ROTATE_CUSTODIAL_KEYS, operations::Mutation};

    let current = client.custodial_key(scope).await?;
    let pending = current.next_epoch().ok_or("no successor epoch")?;
    let proposal = session.write(info, ROTATE_CUSTODIAL_KEYS, now_ms, [Mutation::Create(pending.into())])?;
    client.rotate_custodial_keys(proposal).await?;
    Ok(())
}
```

The receipt confirms reservation. `custodial_key` is unavailable until
the new public key is established. After a lost receipt, check the
epoch before requesting another rotation.

## Files and directories

The [file helpers](src/files.rs) return a pair of mutations in write order.
Create a file and its placement together. Both proposed IDs are zero and
the leader assigns them the same ID. Use `SecretValue` for a secret and
`EntityWrites` for a plain value or an asset.

To rename a file or change its directory within a space, submit an
`EntityWrites` update of its placement. The content version and existing
pins stay unchanged. Replacing the content advances its own version.
To delete a file, put the placement deletion immediately before the
content deletion, using the next version of each.

## Secret releases

In both trust modes, use `client.reveal(pin, &signer, signed)` with a
`ReleaseSigner` holding the active user or agent signing key, its ID and
the cluster ID. The value arrives encrypted to a key of that request
alone. Workloads obtain a signer from `session.release_signer()`.

Each contribution to a release names its author and carries a signature.
`signed` receives a contribution and its digest and says whether the
principal that its source and role call for signed it, in the control
state that the caller goes by.
[`auth::custodian::signed_contribution`](../auth/src/custodian.rs) is
that check. `ClusterClient::runtime_inputs` takes the same function.

The [client](src/secrets.rs) generates a fresh recipient key for every
request and signs the pinned version, recipient, requester, cluster,
purpose, latest observed block and 30-second expiry. The read session
identifies the caller. The signature proves control of the corresponding
signing key. Cross-space moves and space certificate checks require the
same signed release before the client can process the value locally.

## WebSocket

With the `websocket` feature, call `websocket::connect(url).await` with
the complete URL, such as `wss://example.org/tunnel`. The result is a
`(Client, driver)` pair. Run the driver concurrently with the requests
using Tokio on native platforms or a local executor in the browser.
The caller supplies the endpoint and handles browser interactions such
as WebAuthn. Use `websocket::attach(socket)` to bring a connected socket
with custom TLS settings.

The public tunnel starts as a guest. Each encoded message has a four-byte
big-endian length and travels in binary messages of up to 16 KiB. Only
the last chunk can be short. The client checks the guest limit of 64 KiB
before queueing a message. Successful authentication raises it to 8 MiB
and logout restores it. A reverse request on this tunnel is a protocol
error.

For the live workload overview, snapshot the targets with
`viewer.metric_targets()` and pass them to `client.overview_metrics(targets)`.
The client runs up to eight independently authorized requests at a time.
The result includes live samples, volumes and warnings for inaccessible
or unavailable targets. Range queries still use `client.metrics` directly.

`viewer.ingresses_for_deployment(id)` lists the visible ingress records
for a deployment. Each has its own ID and version. Use
`viewer.edit_base(EntityType::Ingress, ingress_id)` for an edit. A change
of target moves the record between the two deployments' indexes when the
subscription advances.

This example assumes a running driver. Supply a signing function for a
live temporary user key bound to the same account and cluster.

```rust
use client::{Client, Error, payload::{Credential, ProposedWrite}};
use datamodel::{entities::core::{Space, SpaceNumber, Label}, operation_id::client::ENTITY_WRITES, operations::Mutation};

async fn edit(client: &Client, bearer: Vec<u8>, now: i64,
    sign: impl FnOnce(&[u8; 32], &mut ProposedWrite) -> Result<(), Error>,
) -> Result<(), Error> {
    let session = client.resume_session(Credential { secret: bearer }).await?;
    let mut live = client.follow_state().await?;
    let space = Space { id: SpaceNumber(0), name: Label("garden".into()) };
    let mut write = session.write(ENTITY_WRITES, now, [Mutation::Create(space.into())]);
    sign(&session.cluster, &mut write)?;
    let receipt = client.entity_writes(write).await?;
    live.viewer.receipt(receipt)?;
    while live.advance().await? {
        // Read the updated view or inform the UI here.
    }
    Ok(())
}
```

The host can await `live.stop()` to drain in-flight updates and take the
viewer back. Dropping a subscription asks the peer to stop once it is
following. For manual handling, `subscribe_state()` returns a typed exchange
with `next()` and `send()`. Uploads, passkey ceremonies, node connections
and other multi-message operations use the same interface.

## Members over HTTP/2

On native hosts enable `http2`. Build the mutual TLS configuration with
`http2::participant_identity(pins, node_certificate_pem, node_key_pem)`.
Supply the verified leader and standby TLS pins. Call
`http2::connect(address, name, tls, on_request).await` and run the
returned driver alongside the `Member`. The server name selects the tenant.
Call `member.client.connect(hello).await` with the protocol version and
verified control position until all pages are verified. Check `member.peer`
against the resulting leader pin before answering reverse requests or
subscribing. For an offline eviction, check `http2::evicted_by(&error)`
against the last verified leader pin before acting on it.

The member tunnel uses both bodies of `POST /tunnel`. A byte count
precedes each message. HTTP/2 DATA boundaries can fall anywhere in that
stream. The host receives [typed reverse requests](src/cluster.rs) for
custody transfers, release contributions, recovery copies, logs, metrics
and preparation output. Move the responder into a task when the work
would delay the receive loop. `Rewrapped` has no responder: it states
what the leader did with the recovery copy of an earlier `Rewrap`.

- `member.client.subscribe(hello)?` opens one exchange. Supply the last
  durable cursor of each available history, or `None`. Set `hello.entities`
  to request scoped records as a worker and `hello.checkpoint` to a
  pinned control checkpoint. Read `Welcome` with `next().await` to learn
  the selected mode and initial published head. `Rebase` in its place
  carries the control sequence for a cursor the leader does not hold.
- For each `Replay(batch)`, call `batch.redacted_frames(cursor)` or
  `batch.full_blocks(cursor)` according to that mode. Both check that the
  range starts at the next block. Core and Entities may skip
  reported-only blocks during replay. Check the core hash chain across
  gaps. The final frame always names `batch.through`. Persist the verified
  records and that cursor together.
- Projection receives `Snapshot`. Apply it with
  `cluster::NodeProjection::apply(frame, true)`. Apply each live `Update`
  with `apply(frame, false)`.
- Core receives `CaughtUp(head)` at the replay cursor, then a `Core` frame
  for every block. No projection accompanies the history.
- Entities receives `EntitySnapshot` at the replay cursor. Replace the
  scoped set keyed by entity type, ID and version. Apply each live
  `EntityUpdate` as one unit with the next core block. A missing payload
  removes that version. A present payload supplies the full record.
- A Full replica receives `CaughtUp(head)` at its replay cursor, then a
  typed `Full(block)` for each subsequent publication.
- Send `member.client.network_status(progress).await` when the worker
  knows the persisted and applied sequences. Receiving a frame alone
  advances neither watermark.
- A delegated worker keeps its leader session and sets `delegated` on
  the subscription. It receives the snapshot and updates through
  [Distribute](../worker/src/distribution.rs) from an appointed supplier.
  A change of control ends the delegated session.

## Connection lifetime

The client admits up to 64 concurrent openings. `Error::Busy` means the
message was never queued. Dropping a waiter leaves its opening counted
until the server finishes it. If a consumer falls more than 32 messages
behind, it drains the buffered messages and receives `Error::Lagged`.
The driver requests a stop for subscriptions and keeps servicing other
exchanges. Resume a lagged view from a new snapshot.

Closing either kind of handle or dropping its driver ends the connection
for all clones. A missing reply leaves a write's outcome unknown. On
reconnect, create a fresh client, resume the session, open a new view and
check committed state before retrying.

For a custom transport, `Client::connect()` and `ClusterClient::pair()`
return a handle and a raw driver. Read encoded messages from
`driver.outgoing.next_bytes()` or iterate over frames. Pass decoded
frames to `driver.receive`. A returned frame opens a reverse request.
Use `ClusterClient::reverse` to dispatch it with a typed responder.
`http2::handshake` and `http2::tunnel` also support hosts that supply
their own TLS stream.

## Asset transfers

Start `client.upload_asset(size_bytes)` and await `Ready(ticket)`. Send
the file as a single PUT to `/transfer` with the exact length and
`Authorization: Bearer <ticket.token>`. Keep driving the tunnel. Only
`Stored` confirms committed content registration. Use its content ID in
a separate asset write. For a new asset use `files::create_asset`.
For `download_asset(pin)`, await
`Ready`, GET the same endpoint with its ticket, consume the body and
check the terminal tunnel message. The web host supplies the HTTP client.
The [TLS integration test](../runtime/tests/runtime/edge.rs)
demonstrates both paths.

On a member, `member.download(pin, &mut destination).await` streams the
asset on the existing HTTP/2 connection. Publish the destination only
after success. The helper checks the ticket length and the terminal
`Finished` message.

## Viewer

[Viewer](src/viewer.rs) holds the two scoped path maps in memory. A frame
can skip invisible blocks, remove a whole prefix or change the visibility
of an unchanged record. All changes are applied before the host sees the
result. The version index includes pinned versions. Deployment membership,
instances and vault names use the latest visible version. Node placement
comes from the access sidecar. `rebuild_indexes()` uses only current leaves.

`latest` and the query indexes describe the stream. `edit_base` also reads
receipts ahead of it. The viewer discards those receipts when the stream
catches up. A fresh subscription starts from an empty viewer. Discard the
old viewer when its session ends.

## Verification

From the Rust workspace run

```sh
cargo test -p protocol -p client -p runtime --all-features
cargo check -p client --all-features --target wasm32-unknown-unknown
```

The [runtime integration test](../runtime/tests/runtime/client.rs) drives
a real tenant through both codecs. The [WebSocket](tests/websocket.rs) and
[mutual TLS](tests/mtls.rs) tests use loopback listeners.
