# Primary network edge

The [self-hosted node](../node) uses [web::serve](src/web.rs) to
serve the browser, WASM, health check, release files and node executable beside
the public tunnel and transfer endpoints. It accepts plain HTTP for local
testing or TLS from supplied PEM files. Its separate cluster listener
requires mutual TLS, including for a local worker.

A file of the browser build is answered in the compressed form the
request takes. The [browser build](../../../frontend-rust/README.md)
writes a `.br` and a `.gz` file beside each file, and a release holds all
three. The build names a file under `assets/` by its content, so a
browser keeps it for a year without asking again. The page and the other
files are fetched at every visit.

The [agent pages](../agent-pages/README.md) are answered first, at
`/agent-instructions.txt` and under `/agent/`. They are part of the
binary, whatever directory the browser build is served from.

A TLS connection speaks the protocol its handshake chose: HTTP/2 when the
host offers it and the client takes it, HTTP/1.1 otherwise. On HTTP/2 the
page, its files, the transfers and the tunnel share one connection, which
saves a browser a connection for each. The
[primary](../primary/src/lib.rs) offers both. Its key exchange groups are
X25519 and P-256, without P-384: rustls takes P-384 whenever a client
lists it, a browser lists it and sends a key share for X25519 alone, and
the handshake then takes a second round trip.

Run the [listener](src/lib.rs) on the same multithreaded Tokio runtime
as source discovery. The host provisions TLS, configures the
allowed HTTP authorities and starts the [primary runtime](../runtime).
The public listener starts each tunnel as an unauthenticated client.
Hosts with an existing TLS listener pass the accepted stream and the
socket peer IP to `serve_http`. The application uses this address for
enrollment and member observations. Behind a proxy the recorded address
is the proxy's socket address. A cluster adapter must authenticate
membership separately before passing a member identity.

Each listener calls `Gateway::accept` when a socket arrives and keeps the
result until the socket closes. A host with its own listener does the
same before `serve_http`. A request for `/tunnel` gets 503 while the
tenant or the address block of the client has its full count of tunnels
without a session. The runtime closes such a tunnel after a minute
without a message. See the [admission limits](../../../docs/engineering/primary-networking.md#admission-limits).

```rust,no_run
use std::sync::Arc;
use edge::names::Names;
use runtime::wire::Gateway;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

async fn listen(gateway: Gateway, tls: TlsAcceptor, names: Arc<Names>) -> std::io::Result<()> {
    let listener = TcpListener::bind("0.0.0.0:8443").await?;
    edge::serve(listener, tls, gateway, move |authority| names.route(authority)).await
}
```

[`Names`](src/names.rs) maps a configured hostname to its tenant.
A tenant has one name. A primary with several tenants gives each tenant a
subdomain and serves them under one wildcard certificate. A self-hosted
primary sets its tenant as the default, which answers any name and a
client that connects by address. `Names::route` ignores the port of the
HTTP Host header. If the client supplies an Origin it must match the HTTPS
authority. A request for a name without a tenant gets 403 on every path.
`Names::relying_parties` builds the WebAuthn relying party of each tenant
from its name. Pass the result as `Services::passkeys`.
Stop accepting connections when shutting down the host. Dropping the
worker's transport state interrupts even a stalled tunnel write.

| Path | Request | Result |
| --- | --- | --- |
| `/tunnel` | GET with WebSocket upgrade on HTTP/1.1, or CONNECT with the `websocket` protocol on HTTP/2 | One bidirectional [protocol](../protocol) tunnel |
| `/transfer` | PUT with a transfer bearer and the negotiated Content-Length | 204 after the object is stored. Wait for the tunnel receipt before claiming content. |
| `/transfer` | GET with a transfer bearer | Verified pinned file with its Content-Length |

Use `Authorization: Bearer <token>` for the HTTP leg. A ticket is
single-use and expires after five minutes if unclaimed. Wrong tenant,
direction, size and replay return 403. Keep the tunnel open. File data
passes through a temporary file, so provision temporary disk space for
concurrent transfers. See [asset storage](../../../docs/engineering/primary-asset-content.md).

## Member listener

The [member listener](src/cluster.rs) uses HTTP/2 over mutual TLS.
The [worker client](../client/src/http2/member.rs) sends a server name
derived from its cluster ID. The server uses that ID or a configured
tenant name to select the tenant before accepting the handshake. The
client pins the known leader and standbys, then verifies the current
leader through the member greeting. The server identifies the connecting
worker or standalone participant by its authenticated public key.

```rust,no_run
use std::sync::Arc;
use edge::{cluster::Directory, names::Names};
use runtime::wire::Gateway;
use tokio::net::TcpListener;

async fn listen(
    gateway: Gateway,
    names: Arc<Names>,
    directory: Arc<Directory>,
) -> std::io::Result<()> {
    let listener = TcpListener::bind("0.0.0.0:9443").await?;
    edge::cluster::serve(listener, names, directory, gateway).await
}
```

Call `Directory::refresh` without changes before starting the runtime,
and with the changes of each block from `Host::published`. It reloads
the member list and leader fingerprint on node and control changes.
Retiring a key ends existing connections that used it. Only the public
listener offers `ReadControl`. A member without a reachable known key
can also [import a signed export](../../../docs/engineering/primary-networking.md#participant-routes).

| Path | Request | Result |
| --- | --- | --- |
| `/tunnel` | POST by a member | One tunnel with streaming bodies. 410 for an evicted key, 403 for other nonmembers. |
| `/transfer` | PUT or GET with a transfer bearer | As on the public listener |

Each body carries messages as a 32-bit big-endian count and the inner
message. The [client](../client/src/http2.rs) drives the same framing.

A self-hosted host builds a [`Watch`](src/listeners.rs) from its tenant
before it binds, calls `Watch::published` from `Host::published` and
exits when `changed` fires. Its supervisor starts it again on the new
addresses. The [certificate table](src/certificates.rs) of the public
listener is read at each handshake.

The [cluster tests](../runtime/tests/runtime/cluster.rs) cover the
handshake, both tunnels, eviction and the settings rules.

The [edge tests](../runtime/tests/runtime/edge.rs) cover the TLS listener,
WebSocket client, engine, appender and HTTP transfers. The networking
[design](../../../docs/engineering/primary-networking.md) lists the
remaining integration and capacity work.

Run the full transfer test from the Rust workspace with
`OPS_TEST_LARGE_TRANSFER=1 cargo test -p runtime --test runtime tls_websocket`.
It streams just over 3 GiB in each direction and needs space for two copies.
The default test uses just over 17 MiB.
