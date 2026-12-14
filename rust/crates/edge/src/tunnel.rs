use futures_util::{SinkExt, StreamExt};
use protocol::framing::{CHUNK, Decoder, GUEST_LIMIT, chunks};
use runtime::wire::{Command, Connection};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::{self, Instant},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        protocol::{Role, WebSocketConfig},
    },
};

const PING: Duration = Duration::from_secs(25);
const IDLE: Duration = Duration::from_secs(90);
const ASSEMBLY: Duration = Duration::from_secs(30);

/// Run on the upgraded stream. The HTTP host has already resolved the
/// tenant and established any transport identity.
pub async fn drive<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    mut connection: Connection,
) -> io::Result<()> {
    let config = WebSocketConfig::default()
        .read_buffer_size(4096)
        .write_buffer_size(0)
        .max_frame_size(Some(CHUNK))
        .max_message_size(Some(CHUNK));
    let socket = WebSocketStream::from_raw_socket(stream, Role::Server, Some(config)).await;
    let (mut writer, mut reader) = socket.split();
    let mut limit = GUEST_LIMIT;
    let mut decoder = Decoder::default();
    let mut permit = None;
    let mut idle = Instant::now() + IDLE;
    let mut assembly = idle;
    let mut ping = time::interval_at(Instant::now() + PING, PING);
    ping.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
    let input = &connection.input;
    let output = &mut connection.output;

    // Termination and deadlines also interrupt a stalled write. A permit
    // belongs to the whole inner message, including all of its chunks.
    loop {
        let deadline = if decoder.started() {
            assembly.min(idle)
        } else {
            idle
        };
        let turn = async {
            tokio::select! {
                command = output.recv() => match command {
                    Some(Command::Send(body)) => {
                        let slices = chunks(body).map_err(|_| io::ErrorKind::InvalidData)?;
                        for bytes in slices {
                            writer.feed(Message::Binary(bytes)).await.map_err(io::Error::other)?;
                        }
                        writer.flush().await.map_err(io::Error::other)?;
                    }
                    Some(Command::SetLimit(size)) => limit = size,
                    Some(Command::Close) => {
                        writer.close().await.map_err(io::Error::other)?;
                        return Ok(false);
                    }
                    None => return Ok(false),
                },
                guard = input.reserve(), if permit.is_none() => permit = Some(guard),
                packet = reader.next(), if permit.is_some() => {
                    let Some(packet) = packet else { return Ok(false) };
                    idle = Instant::now() + IDLE;
                    match packet.map_err(io::Error::other)? {
                        Message::Binary(chunk) => {
                            if !decoder.started() { assembly = Instant::now() + ASSEMBLY; }
                            if let Some(body) = decoder.push(chunk, limit).map_err(|_| io::ErrorKind::InvalidData)? {
                                permit.take().unwrap().submit(body)?;
                            }
                        }
                        Message::Ping(_) => writer.flush().await.map_err(io::Error::other)?,
                        Message::Pong(_) => {}
                        Message::Close(_) => {
                            let _ = writer.flush().await;
                            return Ok(false);
                        }
                        _ => return Err(io::ErrorKind::InvalidData.into()),
                    }
                }
                _ = ping.tick() => writer.send(Message::Ping(Default::default())).await.map_err(io::Error::other)?,
            }
            Ok::<_, io::Error>(true)
        };
        tokio::select! {
            biased;
            _ = &mut connection.terminated => return Ok(()),
            _ = time::sleep_until(deadline) => return Err(io::ErrorKind::TimedOut.into()),
            result = turn => if !result? { return Ok(()) },
        }
    }
}
