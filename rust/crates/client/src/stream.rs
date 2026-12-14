//! A tunnel over two byte streams, such as the bodies of one HTTP/2
//! request. Each message follows its count.
use crate::{Driver, Error, Frame, protocol::framing};
use bytes::Bytes;
use futures_util::{FutureExt, Sink, SinkExt, Stream, StreamExt, select_biased};

#[derive(Debug)]
pub enum TransportError<E> {
    Stream(E),
    Client(Error),
}

/// `reverse` receives each request the primary opens.
pub async fn drive<R, W, E>(
    driver: Driver,
    reader: R,
    writer: W,
    mut reverse: impl FnMut(Frame),
) -> Result<(), TransportError<E>>
where
    R: Stream<Item = Result<Bytes, E>> + Unpin,
    W: Sink<Bytes, Error = E> + Unpin,
{
    pump(driver, reader, writer, |request| {
        reverse(request);
        Ok(())
    })
    .await
}

pub(crate) async fn pump<R, W, E>(
    mut driver: Driver,
    mut reader: R,
    mut writer: W,
    mut reverse: impl FnMut(Frame) -> Result<(), Error>,
) -> Result<(), TransportError<E>>
where
    R: Stream<Item = Result<Bytes, E>> + Unpin,
    W: Sink<Bytes, Error = E> + Unpin,
{
    use TransportError::*;
    // Never hold up incoming replies behind a stalled write.
    let send = async {
        while let Some(bytes) = driver.outgoing.next_bytes().await {
            let count = framing::prefix(&bytes).map_err(|e| Client(e.into()))?;
            writer.feed(count).await.map_err(Stream)?;
            writer.feed(bytes.into()).await.map_err(Stream)?;
            writer.flush().await.map_err(Stream)?;
        }
        Ok(())
    };
    let read = async {
        let mut decoder = framing::StreamDecoder::default();
        while let Some(bytes) = reader.next().await {
            decoder.push(&bytes.map_err(Stream)?);
            while let Some(bytes) = decoder
                .next(framing::SERVER_LIMIT)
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
