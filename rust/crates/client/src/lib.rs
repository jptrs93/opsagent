#![doc = include_str!("../README.md")]
use futures_util::Stream;
pub use protocol::{self, ExchangeId, Frame, Message, msg, payload};
use protocol::{Exchanges, Peer, framing};
use std::{
    collections::HashMap,
    marker::PhantomData,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::sync::{mpsc, oneshot};

pub mod cluster;
pub mod files;
#[cfg(all(feature = "http2", not(target_arch = "wasm32")))]
pub mod http2;
pub mod logs;
mod operations;
#[cfg(feature = "root")]
pub mod root;
mod secrets;
mod sessions;
pub use secrets::ReleaseSigner;
pub mod stream;
pub mod viewer;
#[cfg(feature = "websocket")]
pub mod websocket;
#[cfg(all(feature = "workload", unix))]
pub mod workload;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Custody,
    Protocol(protocol::Error),
    Refused(payload::Failure),
    Rejected(datamodel::wire::OperationError),
    /// A submitted write may already be durable. Never retry it implicitly.
    Disconnected,
    /// Nothing has been queued. The caller may try again when capacity frees up.
    Busy,
    MessageTooLarge {
        size: usize,
        limit: usize,
    },
    /// This stream fell behind. Its consumer needs a fresh snapshot.
    Lagged,
    Ended,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Custody => f.write_str("invalid secret value or custody exchange"),
            Self::Disconnected => f.write_str("connection closed before a reply"),
            Self::Busy => f.write_str("client at capacity"),
            Self::MessageTooLarge { size, limit } => {
                write!(f, "message has {size} bytes, limit is {limit}")
            }
            Self::Lagged => f.write_str("exchange consumer fell behind"),
            Self::Ended => f.write_str("exchange already ended"),
            Self::Protocol(e) => write!(f, "invalid exchange ({e:?})"),
            Self::Refused(e) => write!(f, "operation refused ({:?}) {}", e.reason, e.detail),
            Self::Rejected(e) => write!(f, "write rejected ({:?})", e.rejection),
        }
    }
}
impl std::error::Error for Error {}

impl From<protocol::Error> for Error {
    fn from(e: protocol::Error) -> Self {
        Self::Protocol(e)
    }
}
impl From<payload::Failure> for Error {
    fn from(e: payload::Failure) -> Self {
        Self::Refused(e)
    }
}
impl From<datamodel::wire::OperationError> for Error {
    fn from(e: datamodel::wire::OperationError) -> Self {
        Self::Rejected(e)
    }
}

/// The primary closes the entire tunnel on the 65th live opening.
pub const MAX_EXCHANGES: usize = 64;
pub const MAX_BUFFERED_MESSAGES: usize = 32;
type Delivery = Result<(Message, bool), Error>;

#[derive(Debug)]
struct Connection {
    next: u64,
    session: Option<payload::SessionInfo>,
    control: Option<control::Verified>,
    limit: usize,
    exchanges: Exchanges,
    // Keep the slot until the peer sends a terminal message, even on cancellation.
    pending: HashMap<ExchangeId, Option<mpsc::Sender<Delivery>>>,
    outgoing: mpsc::Sender<Vec<u8>>,
    _alive: oneshot::Sender<()>,
}

impl Connection {
    fn stop_following(&mut self, id: ExchangeId) {
        if let Some(message) = self.exchanges.stop(id) {
            // Reserve space for one automatic Stop per live opening.
            self.enqueue(Frame { id, message })
                .expect("reserved subscription stop");
        }
    }

    fn send(&mut self, frame: Frame) -> Result<(), Error> {
        if self.outgoing.capacity() <= MAX_EXCHANGES {
            return Err(Error::Busy);
        }
        self.enqueue(frame)
    }

    fn enqueue(&mut self, frame: Frame) -> Result<(), Error> {
        // Check before advancing the graph. A rejected proof can be resubmitted.
        let bytes = frame.encode();
        if bytes.len() > self.limit {
            return Err(Error::MessageTooLarge {
                size: bytes.len(),
                limit: self.limit,
            });
        }
        let permit = self
            .outgoing
            .try_reserve()
            .map_err(|_| Error::Disconnected)?;
        self.exchanges.advance(Peer::Client, &frame)?;
        permit.send(bytes);
        Ok(())
    }

    fn receive(&mut self, frame: Frame) -> Result<Option<Frame>, Error> {
        self.exchanges.advance(Peer::Server, &frame)?;
        let id = frame.id;
        if id.0.is_multiple_of(2) {
            return Ok(Some(frame));
        }
        // The server changes its limit before emitting these replies, including
        // when the caller is no longer waiting for its login result.
        match &frame.message {
            Message::ResumeSession(msg::ResumeSession::Authenticated(session)) => {
                self.session = Some(session.clone());
                self.limit = framing::SESSION_LIMIT;
            }
            Message::PasskeyLogin(msg::PasskeyLogin::Authenticated(v))
            | Message::KeyLogin(msg::KeyLogin::Authenticated(v)) => {
                self.session = Some(v.session.clone());
                self.limit = framing::SESSION_LIMIT;
            }
            // An authenticated inventory precedes a potentially large
            // rotation. It grants no read session or ordinary permissions.
            Message::RootRecovery(msg::RootRecovery::Result(_)) => {
                self.limit = framing::SESSION_LIMIT;
            }
            Message::Logout(msg::Logout::LoggedOut(_)) => {
                self.session = None;
                self.limit = framing::GUEST_LIMIT;
            }
            message => {
                if let Some(session) = &mut self.session
                    && let Some(seq) = secrets::observed_block(message)
                {
                    session.observed_block = session.observed_block.max(seq);
                }
            }
        }
        let end = self.exchanges.operation(id).is_none();
        let slot = self.pending.get_mut(&id).unwrap();
        if let Some(tx) = slot {
            // The last space is reserved for reporting a gap. Never deliver
            // updates beyond that gap, even if the consumer catches up.
            let lagged = tx.capacity() == 1;
            let result = if lagged {
                Err(Error::Lagged)
            } else {
                Ok((frame.message, end))
            };
            if tx.try_send(result).is_err() || lagged {
                *slot = None;
            }
        }
        if end {
            self.pending.remove(&id);
        } else if slot.is_none() {
            // A sidecar can precede the snapshot that first permits Stop.
            self.stop_following(id);
        }
        Ok(None)
    }
}

#[derive(Debug, Clone)]
pub struct Client(Arc<Mutex<Option<Connection>>>);

/// A separate, authenticated member connection. Only cluster operations
/// are generated on this handle.
#[derive(Debug, Clone)]
pub struct ClusterClient(Client);

#[derive(Debug)]
pub struct Driver {
    client: Client,
    pub outgoing: Outgoing,
    /// Closing any clone wakes even a transport blocked on a socket write.
    pub closed: oneshot::Receiver<()>,
}

/// Socket drivers consume the bytes directly. In-memory transports can
/// read typed frames from the same queue.
#[derive(Debug)]
pub struct Outgoing(mpsc::Receiver<Vec<u8>>);

impl Outgoing {
    pub fn try_recv(&mut self) -> Result<Frame, mpsc::error::TryRecvError> {
        self.0
            .try_recv()
            .map(|bytes| Frame::decode(&bytes).expect("locally encoded frame"))
    }

    pub async fn next_bytes(&mut self) -> Option<Vec<u8>> {
        self.0.recv().await
    }
}

impl Stream for Outgoing {
    type Item = Frame;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Frame>> {
        self.0
            .poll_recv(cx)
            .map(|bytes| bytes.map(|b| Frame::decode(&b).expect("locally encoded frame")))
    }
}

/// One conversation, including all its continuations. Explicitly stopping a
/// subscription lets the caller drain all updates sent before the final reply.
#[derive(Debug)]
pub struct Exchange<M> {
    client: Client,
    id: ExchangeId,
    incoming: mpsc::Receiver<Delivery>,
    ended: bool,
    kind: PhantomData<M>,
}

impl Client {
    pub fn connect() -> (Self, Driver) {
        Self::pair(framing::GUEST_LIMIT)
    }

    fn pair(limit: usize) -> (Self, Driver) {
        let (sender, outgoing) = mpsc::channel(2 * MAX_EXCHANGES);
        let (alive, closed) = oneshot::channel();
        let client = Self(Arc::new(Mutex::new(Some(Connection {
            next: 1,
            session: None,
            control: None,
            limit,
            exchanges: Exchanges::default(),
            pending: HashMap::new(),
            outgoing: sender,
            _alive: alive,
        }))));
        let driver = Driver {
            client: client.clone(),
            outgoing: Outgoing(outgoing),
            closed,
        };
        (client, driver)
    }

    /// End this tunnel for all handles. Reconnection starts from a fresh client.
    pub fn close(&self) {
        *self.0.lock().unwrap() = None;
    }

    fn open<M: Into<Message>>(&self, opening: M) -> Result<Exchange<M>, Error> {
        let mut guard = self.0.lock().unwrap();
        let conn = guard.as_mut().ok_or(Error::Disconnected)?;
        if conn.pending.len() == MAX_EXCHANGES {
            return Err(Error::Busy);
        }
        let id = ExchangeId(conn.next);
        conn.send(Frame {
            id,
            message: opening.into(),
        })?;
        conn.next += 2;
        let (tx, incoming) = mpsc::channel(MAX_BUFFERED_MESSAGES + 1);
        conn.pending.insert(id, Some(tx));
        Ok(Exchange {
            client: self.clone(),
            id,
            incoming,
            ended: false,
            kind: PhantomData,
        })
    }

    /// Low-level response for a transport that dispatches raw reverse frames.
    pub fn respond(&self, id: ExchangeId, message: impl Into<Message>) -> Result<(), Error> {
        let mut guard = self.0.lock().unwrap();
        let conn = guard.as_mut().ok_or(Error::Disconnected)?;
        if !id.0.is_multiple_of(2) || conn.exchanges.operation(id).is_none() {
            return Err(Error::Ended);
        }
        conn.send(Frame {
            id,
            message: message.into(),
        })
    }

    fn receive(&self, frame: Frame) -> Result<Option<Frame>, Error> {
        let mut guard = self.0.lock().unwrap();
        let conn = guard.as_mut().ok_or(Error::Disconnected)?;
        let result = conn.receive(frame);
        if result.is_err() {
            *guard = None;
        }
        result
    }
}

impl ClusterClient {
    pub fn pair() -> (Self, Driver) {
        let (client, driver) = Client::pair(framing::SESSION_LIMIT);
        (Self(client), driver)
    }

    pub fn close(&self) {
        self.0.close()
    }

    fn open<M: Into<Message>>(&self, opening: M) -> Result<Exchange<M>, Error> {
        self.0.open(opening)
    }
}

impl<M: Into<Message> + TryFrom<Message, Error = protocol::Error>> Exchange<M> {
    pub fn send(&self, message: M) -> Result<(), Error> {
        let mut guard = self.client.0.lock().unwrap();
        let conn = guard.as_mut().ok_or(Error::Disconnected)?;
        if !matches!(conn.pending.get(&self.id), Some(Some(_))) {
            return Err(Error::Ended);
        }
        conn.send(Frame {
            id: self.id,
            message: message.into(),
        })
    }

    pub async fn next(&mut self) -> Result<M, Error> {
        if self.ended {
            return Err(Error::Ended);
        }
        match self.incoming.recv().await.ok_or(Error::Disconnected)? {
            Ok((message, end)) => {
                self.ended = end;
                Ok(message.try_into()?)
            }
            Err(e) => {
                self.ended = true;
                Err(e)
            }
        }
    }
}

impl<M> Drop for Exchange<M> {
    fn drop(&mut self) {
        if self.ended {
            return;
        }
        let mut guard = self.client.0.lock().unwrap();
        self.incoming.close();
        if let Some(conn) = guard.as_mut() {
            conn.stop_following(self.id);
        }
    }
}

impl Driver {
    /// Deliver one server frame. Reverse calls are returned for the host to handle.
    pub fn receive(&mut self, frame: Frame) -> Result<Option<Frame>, Error> {
        self.client.receive(frame)
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.client.close();
    }
}
