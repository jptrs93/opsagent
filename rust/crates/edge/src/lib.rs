#![doc = include_str!("../README.md")]

pub mod certificates;
pub mod cluster;
mod h2;
pub mod listeners;
pub mod names;
pub mod tunnel;
pub mod web;

use bytes::Bytes;
use futures_util::stream;
use http_body_util::{BodyExt, Empty, StreamBody, combinators::UnsyncBoxBody};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Frame, Incoming},
    ext::Protocol,
    header,
    server::conn::{http1, http2},
    service::service_fn,
};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use runtime::{Listener, Peer, wire::Gateway};
use std::{convert::Infallible, io, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
    sync::Semaphore,
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use tokio_tungstenite::tungstenite::handshake::server::create_response_with_body;

const HANDSHAKE: Duration = Duration::from_secs(10);
const BODY_IDLE: Duration = Duration::from_secs(90);
const PING: Duration = Duration::from_secs(25);
const PONG: Duration = Duration::from_secs(20);
const STREAMS: u32 = 64;
type Body = UnsyncBoxBody<Bytes, io::Error>;
type Tenant = [u8; 32];

fn empty() -> Body {
    Empty::<Bytes>::new()
        .map_err(|never| match never {})
        .boxed_unsync()
}
fn status(code: StatusCode) -> Response<Body> {
    Response::builder().status(code).body(empty()).unwrap()
}

/// The protocol the handshake of a connection chose.
#[derive(Clone, Copy)]
pub(crate) enum Version {
    Http1,
    Http2,
}

pub(crate) fn negotiated<S>(stream: &TlsStream<S>) -> Version {
    match stream.get_ref().1.alpn_protocol() {
        Some(b"h2") => Version::Http2,
        _ => Version::Http1,
    }
}

/// The route function resolves an accepted HTTP authority to a tenant.
/// Public browser tunnels start unauthenticated.
pub async fn serve(
    listener: TcpListener,
    tls: TlsAcceptor,
    gateway: Gateway,
    route: impl Fn(&str) -> Option<Tenant> + Send + Sync + 'static,
) -> io::Result<()> {
    let route = Arc::new(route);
    let permits = Arc::new(Semaphore::new(256));
    loop {
        let permit = permits.clone().acquire_owned().await.unwrap();
        let (socket, remote) = listener.accept().await?;
        let Some(accepted) = gateway.accept(Listener::Public, remote.ip()) else {
            continue;
        };
        let (tls, route, gateway) = (tls.clone(), route.clone(), gateway.clone());
        tokio::spawn(async move {
            let _accepted = accepted;
            let Ok(Ok(stream)) = timeout(HANDSHAKE, tls.accept(socket)).await else {
                return;
            };
            drop(permit);
            let version = negotiated(&stream);
            let route = move |host: &str| route(host).map(|tenant| (tenant, Peer::Client));
            let _ = connection(stream, gateway, remote.ip(), route, None, "https", version).await;
        });
    }
}

/// Serve an already accepted stream. A cluster host must derive the peer
/// from verified transport credentials, never from client-supplied headers.
pub async fn serve_http<S, F>(
    stream: S,
    gateway: Gateway,
    source: std::net::IpAddr,
    route: F,
) -> Result<(), hyper::Error>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    F: Fn(&str) -> Option<(Tenant, Peer)> + Send + Sync + 'static,
{
    connection(
        stream,
        gateway,
        source,
        route,
        None,
        "https",
        Version::Http1,
    )
    .await
}

fn matches_origin(public: Option<&str>, scheme: &str, host: &str, received: &[u8]) -> bool {
    match public {
        Some(origin) => received == origin.as_bytes(),
        None => received == format!("{scheme}://{host}").as_bytes(),
    }
}

#[test]
fn tls_termination_uses_the_configured_public_origin() {
    let public = Some("https://ui.example.org:8443");
    let internal = "10.1.0.1:8080";
    assert!(matches_origin(
        public,
        "http",
        internal,
        b"https://ui.example.org:8443"
    ));
    assert!(!matches_origin(
        public,
        "http",
        internal,
        b"http://10.1.0.1:8080"
    ));
    assert!(!matches_origin(
        public,
        "http",
        "other.example.org",
        b"https://other.example.org"
    ));
    assert!(matches_origin(
        None,
        "http",
        internal,
        b"http://10.1.0.1:8080"
    ));
}

async fn connection<S, F>(
    stream: S,
    gateway: Gateway,
    source: std::net::IpAddr,
    route: F,
    site: Option<Arc<web::Site>>,
    scheme: &'static str,
    version: Version,
) -> Result<(), hyper::Error>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    F: Fn(&str) -> Option<(Tenant, Peer)> + Send + Sync + 'static,
{
    let service = service_fn(move |req: Request<Incoming>| {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .or_else(|| req.uri().authority().map(|a| a.as_str()));
        let target = host.and_then(|h| {
            if let Some(origin) = req.headers().get(header::ORIGIN)
                && !matches_origin(
                    site.as_deref().and_then(|s| s.public_origin.as_deref()),
                    scheme,
                    h,
                    origin.as_bytes(),
                )
            {
                return None;
            }
            route(h)
        });
        let gateway = gateway.clone();
        let site = site.clone();
        async move {
            let response = match target {
                Some(_)
                    if site.is_some() && !matches!(req.uri().path(), "/tunnel" | "/transfer") =>
                {
                    site.unwrap().respond(&req).await
                }
                Some((tenant, peer)) => handle(req, gateway, tenant, peer, source).await,
                None => status(StatusCode::FORBIDDEN),
            };
            Ok::<_, Infallible>(response)
        }
    });
    let io = TokioIo::new(stream);
    match version {
        Version::Http1 => {
            http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HANDSHAKE)
                .serve_connection(io, service)
                .with_upgrades()
                .await
        }
        Version::Http2 => {
            http2::Builder::new(TokioExecutor::new())
                .timer(TokioTimer::new())
                .enable_connect_protocol()
                .keep_alive_interval(PING)
                .keep_alive_timeout(PONG)
                .max_concurrent_streams(STREAMS)
                .serve_connection(io, service)
                .await
        }
    }
}

async fn handle(
    mut req: Request<Incoming>,
    gateway: Gateway,
    tenant: Tenant,
    peer: Peer,
    source: std::net::IpAddr,
) -> Response<Body> {
    match (req.method(), req.uri().path()) {
        (&Method::GET | &Method::CONNECT, "/tunnel") => {
            // An HTTP/2 stream opened with the extended CONNECT method
            // carries the WebSocket once the answer is a success.
            let stream = req.method() == Method::CONNECT
                && req
                    .extensions()
                    .get::<Protocol>()
                    .is_some_and(|p| p.as_str() == "websocket");
            let response = if stream {
                Response::new(empty())
            } else if let Ok(response) = create_response_with_body(&req, empty) {
                response
            } else {
                return status(StatusCode::BAD_REQUEST);
            };
            let Ok(connection) = gateway.connect_from(tenant, peer, Some(source)).await else {
                return status(StatusCode::SERVICE_UNAVAILABLE);
            };
            let upgrade = hyper::upgrade::on(&mut req);
            tokio::spawn(async move {
                let Ok(Ok(stream)) = timeout(HANDSHAKE, upgrade).await else {
                    return;
                };
                let _ = tunnel::drive(TokioIo::new(stream), connection).await;
            });
            response
        }
        (&Method::PUT | &Method::GET, "/transfer") => transfer(req, gateway, tenant).await,
        _ => status(StatusCode::NOT_FOUND),
    }
}

/// One upload or download leg. The ticket selects the exchange.
pub(crate) async fn transfer(
    req: Request<Incoming>,
    gateway: Gateway,
    tenant: Tenant,
) -> Response<Body> {
    let Some(token) = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return status(StatusCode::UNAUTHORIZED);
    };
    let result = if req.method() == Method::PUT {
        let Some(size) = req
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
        else {
            return status(StatusCode::LENGTH_REQUIRED);
        };
        match gateway.upload(tenant, token, size).await {
            Ok(upload) => put(upload, req.into_body()).await,
            Err(e) => Err(e),
        }
    } else {
        match gateway.download(tenant, token).await {
            Ok(download) => get(download).await,
            Err(e) => Err(e),
        }
    };
    result.unwrap_or_else(|e| {
        status(match e.kind() {
            io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => StatusCode::BAD_REQUEST,
            io::ErrorKind::TimedOut => StatusCode::REQUEST_TIMEOUT,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        })
    })
}

async fn put(mut upload: runtime::Upload, mut body: Incoming) -> io::Result<Response<Body>> {
    loop {
        let frame = tokio::select! {
            _ = upload.cancelled() => return Err(io::ErrorKind::ConnectionAborted.into()),
            frame = timeout(BODY_IDLE, body.frame()) => frame?,
        };
        let Some(frame) = frame else { break };
        if let Ok(bytes) = frame.map_err(io::Error::other)?.into_data() {
            upload.write(&bytes).await?;
        }
    }
    upload.finish().await?;
    Ok(status(StatusCode::NO_CONTENT))
}
async fn get(mut download: runtime::Download) -> io::Result<Response<Body>> {
    let size = download.remaining();
    if size == 0 {
        download.next_chunk().await?;
    }
    let chunks = stream::try_unfold(download, |mut d| async move {
        Ok::<_, io::Error>(d.next_chunk().await?.map(|bytes| (Frame::data(bytes), d)))
    });
    Ok(Response::builder()
        .header(header::CONTENT_LENGTH, size)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CACHE_CONTROL, "no-store")
        .body(StreamBody::new(chunks).boxed_unsync())
        .unwrap())
}
