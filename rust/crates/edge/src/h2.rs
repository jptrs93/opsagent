//! A tunnel on one HTTP/2 request. Each body carries counted messages.
use crate::{Body, Tenant, cluster::Connections, status};
use bytes::Bytes;
use futures_util::stream;
use http_body_util::{BodyExt, StreamBody};
use hyper::{
    Request, Response, StatusCode,
    body::{Frame, Incoming},
    rt::Executor,
};
use protocol::framing::{GUEST_LIMIT, StreamDecoder, prefix};
use runtime::{
    Peer,
    wire::{Command, Connection, Gateway},
};
use std::{future::pending, io, net::IpAddr, time::Duration};
use tokio::{
    sync::mpsc,
    time::{self, Instant},
};

const ASSEMBLY: Duration = Duration::from_secs(30);
const WRITES: usize = 8;

pub(crate) async fn open(
    req: Request<Incoming>,
    gateway: Gateway,
    tenant: Tenant,
    peer: Peer,
    source: IpAddr,
    tunnels: Connections,
) -> Response<Body> {
    let Ok(connection) = gateway.connect_from(tenant, peer, Some(source)).await else {
        return status(StatusCode::SERVICE_UNAVAILABLE);
    };
    let (tx, rx) = mpsc::channel(WRITES);
    tunnels.execute(drive(req.into_body(), tx, connection));
    let frames = stream::unfold(rx, |mut rx| async move {
        let bytes = rx.recv().await?;
        Some((Ok::<_, io::Error>(Frame::data(bytes)), rx))
    });
    Response::new(StreamBody::new(frames).boxed_unsync())
}

async fn drive(
    mut body: Incoming,
    tx: mpsc::Sender<Bytes>,
    mut connection: Connection,
) -> io::Result<()> {
    let mut limit = GUEST_LIMIT;
    let mut decoder = StreamDecoder::default();
    let mut pending_message = None;
    let mut permit = None;
    let mut assembly = None;
    let input = &connection.input;
    let output = &mut connection.output;

    // The connection keepalive detects a dead peer. Read credit pauses the
    // request body, and the assembly deadline runs only while reading.
    loop {
        if pending_message.is_none() {
            pending_message = decoder
                .next(limit)
                .map_err(|_| io::ErrorKind::InvalidData)?;
            if pending_message.is_some() {
                assembly = None;
            }
        }
        if pending_message.is_some() && permit.is_some() {
            let guard: runtime::wire::ReadPermit<'_> = permit.take().unwrap();
            guard.submit(pending_message.take().unwrap())?;
            continue;
        }
        let reading = permit.is_some();
        if reading && decoder.started() {
            assembly.get_or_insert(Instant::now() + ASSEMBLY);
        } else {
            assembly = None;
        }
        let deadline = assembly;
        let turn = async {
            tokio::select! {
                command = output.recv() => match command {
                    Some(Command::Send(message)) => {
                        let count = prefix(&message).map_err(|_| io::ErrorKind::InvalidData)?;
                        for bytes in [count, message] {
                            tx.send(bytes).await.map_err(|_| io::ErrorKind::BrokenPipe)?;
                        }
                    }
                    Some(Command::SetLimit(size)) => limit = size,
                    Some(Command::Close) | None => return Ok(false),
                },
                guard = input.reserve(), if permit.is_none() => permit = Some(guard),
                _ = tx.closed() => return Ok(false),
                frame = body.frame(), if reading => {
                    let Some(frame) = frame else { return Ok(false) };
                    if let Ok(data) = frame.map_err(io::Error::other)?.into_data() {
                        decoder.push(&data);
                    }
                }
            }
            Ok::<_, io::Error>(true)
        };
        tokio::select! {
            biased;
            _ = &mut connection.terminated => return Ok(()),
            _ = async {
                match deadline {
                    Some(at) => time::sleep_until(at).await,
                    None => pending().await,
                }
            } => return Err(io::ErrorKind::TimedOut.into()),
            result = turn => if !result? { return Ok(()) },
        }
    }
}
