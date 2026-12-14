//! Browser and native clients use one WebSocket per application connection.
use crate::{Client, Driver, Error, Frame, protocol::framing};
use futures_util::{FutureExt, Sink, SinkExt, Stream, StreamExt, select_biased};

#[cfg(target_arch = "wasm32")]
pub use gloo_net::websocket::{
    Message as Packet, WebSocketError as SocketError, futures::WebSocket,
};
#[cfg(not(target_arch = "wasm32"))]
pub use tokio_tungstenite::{
    connect_async,
    tungstenite::{Error as SocketError, Message as Packet},
};

#[derive(Debug)]
pub enum TransportError<E> {
    Socket(E),
    Text,
    Client(Error),
}

/// Pass a full ws:// or wss:// URL including /tunnel. The host drives the
/// returned future alongside its client operations.
pub async fn connect(
    url: &str,
) -> Result<
    (
        Client,
        impl Future<Output = Result<(), TransportError<SocketError>>> + use<>,
    ),
    SocketError,
> {
    #[cfg(not(target_arch = "wasm32"))]
    let socket = {
        let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(framing::CHUNK))
            .max_frame_size(Some(framing::CHUNK));
        tokio_tungstenite::connect_async_with_config(url, Some(config), true)
            .await?
            .0
    };
    #[cfg(target_arch = "wasm32")]
    let socket = {
        let mut socket = WebSocket::open(url).map_err(|_| SocketError::ConnectionError)?;
        std::future::poll_fn(|cx| socket.poll_ready_unpin(cx)).await?;
        if !matches!(socket.state(), gloo_net::websocket::State::Open) {
            return Err(SocketError::ConnectionError);
        }
        // The browser reports even a normal close as an error item.
        socket.take_while(|packet| {
            std::future::ready(
                !matches!(packet, Err(SocketError::ConnectionClose(e)) if e.was_clean),
            )
        })
    };
    Ok(attach(socket))
}

/// For a host that already owns a socket, for example with its own trust roots.
pub fn attach<S, E>(socket: S) -> (Client, impl Future<Output = Result<(), TransportError<E>>>)
where
    S: Stream<Item = Result<Packet, E>> + Sink<Packet, Error = E> + Unpin,
{
    let (client, driver) = Client::connect();
    (
        client,
        pump(driver, socket, |_| {
            Err(Error::Protocol(protocol::Error::WrongInitiator))
        }),
    )
}

/// Low-level adapter for a manually constructed driver.
pub async fn drive<S, E>(
    driver: Driver,
    socket: S,
    mut reverse: impl FnMut(Frame),
) -> Result<(), TransportError<E>>
where
    S: Stream<Item = Result<Packet, E>> + Sink<Packet, Error = E> + Unpin,
{
    pump(driver, socket, |request| {
        reverse(request);
        Ok(())
    })
    .await
}

async fn pump<S, E>(
    mut driver: Driver,
    socket: S,
    mut reverse: impl FnMut(Frame) -> Result<(), Error>,
) -> Result<(), TransportError<E>>
where
    S: Stream<Item = Result<Packet, E>> + Sink<Packet, Error = E> + Unpin,
{
    use TransportError::*;
    let (mut writer, mut reader) = socket.split();
    // Never hold up incoming replies behind a stalled write.
    let send = async {
        while let Some(bytes) = driver.outgoing.next_bytes().await {
            for chunk in framing::chunks(bytes.into()).map_err(|e| Client(e.into()))? {
                #[cfg(not(target_arch = "wasm32"))]
                let packet = Packet::Binary(chunk);
                #[cfg(target_arch = "wasm32")]
                let packet = Packet::Bytes(chunk.to_vec());
                writer.feed(packet).await.map_err(Socket)?;
            }
            writer.flush().await.map_err(Socket)?;
        }
        Ok(())
    };
    let read = async {
        let mut decoder = framing::Decoder::default();
        while let Some(packet) = reader.next().await {
            let bytes = match packet.map_err(Socket)? {
                #[cfg(target_arch = "wasm32")]
                Packet::Bytes(bytes) => bytes.into(),
                #[cfg(not(target_arch = "wasm32"))]
                Packet::Binary(bytes) => bytes,
                Packet::Text(_) => return Err(Text),
                #[cfg(not(target_arch = "wasm32"))]
                Packet::Close(_) => break,
                #[cfg(not(target_arch = "wasm32"))]
                _ => continue,
            };
            if let Some(bytes) = decoder
                .push(bytes, framing::SERVER_LIMIT)
                .map_err(|e| Client(e.into()))?
            {
                let frame = Frame::decode(&bytes).map_err(|e| Client(e.into()))?;
                if let Some(request) = driver.client.receive(frame).map_err(Client)? {
                    reverse(request).map_err(Client)?;
                }
            }
        }
        if decoder.started() {
            return Err(Client(protocol::Error::Malformed.into()));
        }
        Ok(())
    };
    select_biased! {
        _ = (&mut driver.closed).fuse() => Ok(()),
        result = read.fuse() => result,
        result = send.fuse() => result,
    }
}
