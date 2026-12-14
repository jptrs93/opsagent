//! Transport-facing handles. Socket tasks never inspect the protocol.
use super::*;
use crate::tunnel::{Action, Tunnel};
use ::protocol::{Frame, framing};
use bytes::Bytes;
use std::sync::atomic::AtomicUsize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc as queue, oneshot};

pub const READ_PERMITS: usize = 4;
pub const RETURN_CAPACITY: usize = 32;
pub const MAX_EXCHANGES: usize = 64;

#[derive(Debug, Clone)]
pub struct Gateway {
    pub(super) owners: Arc<[Sender<Event>]>,
    routes: Arc<HashMap<TenantId, usize>>,
    next: Arc<AtomicUsize>,
}

impl Runtime {
    /// Clone this handle across listeners and HTTP handlers.
    pub fn gateway(&self) -> Gateway {
        Gateway {
            owners: self
                .applications
                .iter()
                .map(|app| app.inbox.clone())
                .collect(),
            routes: self.applications[0].routes.clone(),
            next: self.next_owner.clone(),
        }
    }
}

impl Gateway {
    /// Peer identity is supplied by the trusted transport adapter.
    pub async fn connect(&self, tenant: TenantId, peer: Peer) -> io::Result<Connection> {
        self.connect_from(tenant, peer, None).await
    }

    pub async fn connect_from(
        &self,
        tenant: TenantId,
        peer: Peer,
        source: Option<IpAddr>,
    ) -> io::Result<Connection> {
        let &engine = self.routes.get(&tenant).ok_or(io::ErrorKind::NotFound)?;
        let owner = self.next.fetch_add(1, Ordering::Relaxed) % self.owners.len();
        let (tx, rx) = oneshot::channel();
        self.owners[owner]
            .send(Event::Attach(tenant, engine, peer, source, tx))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        rx.await.map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

pub enum Command {
    Send(Bytes),
    SetLimit(usize),
    Close,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Send(bytes) => write!(f, "Send({} bytes)", bytes.len()),
            Self::SetLimit(limit) => write!(f, "SetLimit({limit})"),
            Self::Close => f.write_str("Close"),
        }
    }
}

#[derive(Debug)]
pub struct Connection {
    pub id: ConnectionId,
    pub input: InputHandle,
    pub output: queue::Receiver<Command>,
    /// Sender drop interrupts even a stalled flush.
    pub terminated: oneshot::Receiver<()>,
}

#[derive(Debug)]
pub struct InputHandle {
    id: ConnectionId,
    inbox: Sender<Event>,
    credit: Arc<Semaphore>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.input.inbox.send(Event::Disconnect(self.id));
    }
}

/// Taken before reading the first chunk and held through the owner's dispatch.
#[derive(Debug)]
pub struct ReadPermit<'a> {
    input: &'a InputHandle,
    permit: OwnedSemaphorePermit,
}

impl InputHandle {
    pub async fn reserve(&self) -> ReadPermit<'_> {
        ReadPermit {
            input: self,
            permit: self.credit.clone().acquire_owned().await.unwrap(),
        }
    }

    pub fn close(&self) -> io::Result<()> {
        self.inbox
            .send(Event::Graceful(self.id))
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

impl ReadPermit<'_> {
    pub fn submit(self, bytes: Bytes) -> io::Result<()> {
        self.input
            .inbox
            .send(Event::Bytes(self.input.id, bytes, self.permit))
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

pub(super) struct Wire {
    tunnel: Tunnel,
    tx: queue::Sender<Command>,
    _terminate: oneshot::Sender<()>,
    limit: usize,
    pub(super) closing: bool,
}

impl Wire {
    fn send(&self, command: Command) -> io::Result<()> {
        self.tx
            .try_send(command)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    fn encode(&self, frame: Frame) -> io::Result<()> {
        let body = frame.encode();
        if body.len() > framing::SERVER_LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.send(Command::Send(body.into()))
    }

    pub(super) fn output(&mut self, message: Message<ExchangeId>) -> io::Result<()> {
        if self.closing {
            return Ok(());
        }
        if let Message::Reply {
            result: Ok(reply), ..
        } = &message
        {
            let limit = match reply {
                Reply::Authenticated(_) | Reply::SignedIn { .. } => framing::SESSION_LIMIT,
                Reply::LoggedOut => framing::GUEST_LIMIT,
                _ => self.limit,
            };
            if limit != self.limit {
                self.limit = limit;
                self.send(Command::SetLimit(limit))?;
            }
        }
        let evicted = matches!(
            &message,
            Message::Reply {
                result: Ok(Reply::Evicted),
                ..
            }
        );
        let frame = self.tunnel.output(message)?;
        self.encode(frame)?;
        if evicted {
            self.closing = true;
            self.send(Command::Close)?;
        }
        Ok(())
    }
}

impl ApplicationThread {
    pub(super) fn attach(
        &mut self,
        id: ConnectionId,
        member: bool,
        ready: oneshot::Sender<Connection>,
    ) {
        let (tx, output) = queue::channel(RETURN_CAPACITY);
        let (terminate, terminated) = oneshot::channel();
        let limit = if member {
            framing::SESSION_LIMIT
        } else {
            framing::GUEST_LIMIT
        };
        if member {
            tx.try_send(Command::SetLimit(limit)).unwrap();
        }
        self.wires.insert(
            id,
            Wire {
                tunnel: Tunnel::new(id),
                tx,
                _terminate: terminate,
                limit,
                closing: false,
            },
        );
        let input = InputHandle {
            id,
            inbox: self.sender.clone(),
            credit: Arc::new(Semaphore::new(READ_PERMITS)),
        };
        // Cancelling the handshake drops the returned handle and sends Disconnect.
        let _ = ready.send(Connection {
            id,
            input,
            output,
            terminated,
        });
    }

    pub(super) fn decode(&mut self, c: ConnectionId, bytes: Bytes) -> io::Result<Option<Event>> {
        let Some(w) = self.wires.get_mut(&c) else {
            return Ok(None);
        };
        if w.closing {
            return Ok(None);
        }
        if bytes.len() > w.limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let frame = Frame::decode(&bytes).map_err(|_| io::ErrorKind::InvalidData)?;
        let id = frame.id;
        Ok(match w.tunnel.translate(frame)? {
            Action::Open(open) => Some(Event::Open(c, id, open)),
            Action::Continue(step) => Some(Event::Continue(c, id, step)),
            Action::Respond(reply) => Some(Event::Route(Box::new(reverse::Route::Respond(
                c, id, reply,
            )))),
            Action::Refuse(frame) => {
                w.encode(frame)?;
                None
            }
            Action::Ignore => None,
        })
    }

    pub(super) fn graceful(&mut self, c: ConnectionId) {
        if let Some(w) = self.wires.get_mut(&c)
            && !w.closing
        {
            w.closing = true;
            if w.send(Command::Close).is_err() {
                self.failed.push(c);
            }
        }
    }

    pub(super) fn server_request(&mut self, request: crate::ServerRequest) -> bool {
        use crate::ServerRequest::*;
        let c = match &request {
            Open { connection, .. } | Cancel { connection, .. } => *connection,
        };
        let Some(w) = self.wires.get_mut(&c) else {
            return self.node_output.send(request).is_ok();
        };
        if w.closing {
            return false;
        }
        match request {
            Open { id, query, .. } => {
                if w.tunnel
                    .reverse(id, query)
                    .and_then(|frame| w.encode(frame))
                    .is_err()
                {
                    self.failed.push(c);
                    return false;
                }
            }
            // The wire protocol has no cancellation message for these queries.
            // A late response is consumed by the tunnel and ignored by the owner.
            Cancel { .. } => {}
        }
        true
    }
}
