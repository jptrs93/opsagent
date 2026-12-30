//! A worker reaches the primary over one HTTP/2 connection. The tunnel is
//! a request with streaming bodies. A transfer is a further request on the
//! same connection.
use crate::{
    Driver, Frame,
    stream::{self, TransportError},
};
use bytes::Bytes;
use futures_channel::mpsc;
use futures_util::{SinkExt, StreamExt, TryStreamExt};
use http_body_util::{BodyExt, StreamBody, combinators::UnsyncBoxBody};
use hyper::{Method, Request, StatusCode, body::Frame as Data, client::conn::http2};
use hyper_util::rt::{TokioExecutor, TokioIo};
use std::io;
use tokio::io::{AsyncRead, AsyncWrite};

mod member;
pub use member::{Member, connect, participant_identity, pinned_identity};

pub type Body = UnsyncBoxBody<Bytes, io::Error>;
pub type Sender = http2::SendRequest<Body>;

const WRITES: usize = 8;

/// `io` is the stream after the TLS handshake. Clone the sender for
/// transfers.
pub async fn handshake<S>(io: S) -> hyper::Result<Sender>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let (sender, connection) = http2::handshake(TokioExecutor::new(), TokioIo::new(io)).await?;
    tokio::spawn(connection);
    Ok(sender)
}

/// Opens `path` as a tunnel. The returned future runs until the tunnel
/// ends. `reverse` receives each request the primary opens.
pub async fn tunnel<R: FnMut(Frame)>(
    sender: &mut Sender,
    path: &str,
    driver: Driver,
    mut reverse: R,
) -> io::Result<impl Future<Output = Result<(), TransportError<io::Error>>> + use<R>> {
    open(
        sender,
        format!("https://primary{path}"),
        driver,
        move |frame| {
            reverse(frame);
            Ok(())
        },
    )
    .await
}

async fn open<R: FnMut(Frame) -> Result<(), crate::Error>>(
    sender: &mut Sender,
    url: String,
    driver: Driver,
    reverse: R,
) -> io::Result<impl Future<Output = Result<(), TransportError<io::Error>>> + use<R>> {
    let (tx, rx) = mpsc::channel::<Bytes>(WRITES);
    let body = StreamBody::new(rx.map(|bytes| Ok(Data::data(bytes)))).boxed_unsync();
    let request = Request::builder()
        .method(Method::POST)
        .uri(url)
        .body(body)
        .map_err(io::Error::other)?;
    let response = sender
        .send_request(request)
        .await
        .map_err(io::Error::other)?;
    if response.status() != StatusCode::OK {
        return Err(status_error(response.status()));
    }
    let reader = response
        .into_body()
        .into_data_stream()
        .map_err(io::Error::other);
    let writer = tx.sink_map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe));
    Ok(stream::pump(driver, reader, writer, reverse))
}

#[derive(Debug)]
struct Evicted(Option<[u8; 32]>);

fn bind_eviction(error: io::Error, peer: [u8; 32]) -> io::Error {
    if is_evicted(&error) {
        io::Error::new(error.kind(), Evicted(Some(peer)))
    } else {
        error
    }
}

pub fn evicted_by(error: &io::Error) -> Option<[u8; 32]> {
    error.get_ref()?.downcast_ref::<Evicted>()?.0
}

impl std::fmt::Display for Evicted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the primary evicted this member")
    }
}

impl std::error::Error for Evicted {}

/// Only a positive eviction from the authenticated cluster endpoint permits
/// erasing the local identity. Generic access failures remain retryable.
pub fn is_evicted(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|e| e.is::<Evicted>())
}

fn status_error(status: StatusCode) -> io::Error {
    let kind = match status {
        StatusCode::GONE => return io::Error::new(io::ErrorKind::PermissionDenied, Evicted(None)),
        StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED => io::ErrorKind::PermissionDenied,
        StatusCode::SERVICE_UNAVAILABLE => io::ErrorKind::WouldBlock,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, status.to_string())
}

#[test]
fn denial_is_distinct_from_eviction() {
    assert!(is_evicted(&status_error(StatusCode::GONE)));
    assert!(!is_evicted(&status_error(StatusCode::FORBIDDEN)));
    assert!(!is_evicted(&status_error(StatusCode::UNAUTHORIZED)));
}
