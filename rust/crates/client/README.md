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

## Service account writes

Enable the `workload` feature on Unix. Inside a container, request a session
on the socket supplied by the node. The client generates a new Ed25519 key
and a separate bearer secret. The node signs the session creation and returns
the tenant digest used in write proofs. The private key stays in the client.

With a connected client and its driver running, a workload with permission
to manage spaces can submit a signed create.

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

Use the operation ID of the method that will receive the write. For prepared
secret writes, call `Session::sign` with the prepared write and its custody
parts. Each proof uses a fresh nonce. Renew by requesting a fresh session
after `session.grant().renew_after_seconds` and resuming with the new bearer.
Keep the session object for as long as the workload signs with that key.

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

For a caller with a running driver, a typical session looks like this.

```rust
use client::{Client, Error, payload::Credential};
use datamodel::{entities::core::{Space, SpaceNumber, Label}, operations::Mutation};

async fn edit(client: &Client, bearer: Vec<u8>, now: i64) -> Result<(), Error> {
    let session = client.resume_session(Credential { secret: bearer }).await?;
    let mut live = client.follow_state().await?;
    let space = Space { id: SpaceNumber(0), name: Label("garden".into()) };
    let write = session.write(now, [Mutation::Create(space.into())]);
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
`http2::identity(ca_pem, node_certificate_pem, node_key_pem)`. Call
`http2::connect(address, name, tls, on_request).await` and run the
returned driver alongside the `Member`. The TCP address can differ from
the authenticated server name. The built-in primary certificate uses
`primary`. TLS must negotiate `h2`.

If opening the tunnel fails, `http2::is_evicted(&error)` distinguishes
an explicit eviction from a connection failure or an unknown identity.
This lets a worker evicted while offline perform the same cleanup as a
connected worker receiving `Connect.Evicted`.

The member tunnel uses both bodies of `POST /tunnel`. A byte count
precedes each message. HTTP/2 DATA boundaries can fall anywhere in that
stream. The host receives [typed reverse requests](src/cluster.rs) for
logs, metrics and preparation output. Move the responder into a task
when the work would delay the receive loop.

- `member.client.connect(hello)?` opens one exchange. Supply the last
  durable cursor of each available history, or `None`. Set `hello.entities`
  to request scoped records as a worker. Read `Welcome` with
  `next().await` to learn the selected mode and initial published head.
- For each `Replay(batch)`, call `batch.redacted_frames(cursor)` or
  `batch.full_blocks(cursor)` according to that mode. Both check that the
  range starts at the next block. Persist the records and `batch.through`
  together. Redacted and Entities receive one core frame per block,
  including an empty event list for reported-only blocks.
- Projection and Redacted receive `Snapshot`. Apply it with
  `cluster::NodeProjection::apply(frame, true)`. In Redacted mode its
  sequence must equal the durable replay cursor. Each live `Update`
  includes the projection for the next block. Redacted also gets the
  same block's core. Apply the projection with `apply(frame, false)`.
- Entities receives `EntitySnapshot` at the replay cursor. Replace the
  scoped set keyed by entity type, ID and version. Apply each live
  `EntityUpdate` as one unit with the next core block. A missing payload
  removes that version. A present payload supplies the full record.
- A Full replica receives `CaughtUp(head)` at its replay cursor, then a
  typed `Full(block)` for each subsequent publication.
- Send `member.client.network_status(progress).await` when the worker
  knows the persisted and applied sequences. Receiving a frame alone
  advances neither watermark.
- `member.renew_certificate().await` uses a separate `POST /renewal`
  stream on the same connection. For a node without an open member
  connection, use `http2::renew_certificate(address, name, tls).await`.
- A worker can connect independently to a primary and a distributor.
  Opening a transport does not send the modeled `Connect.Hello` exchange.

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
a separate asset write. For `download_asset(pin)`, await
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
