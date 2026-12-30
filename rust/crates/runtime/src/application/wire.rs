//! Transport-facing handles. Socket tasks never inspect the protocol.
use super::*;
use crate::admission::{Accepted, Listener, Queued, TunnelSlot};
use crate::tunnel::{Action, Tunnel};
use ::protocol::{Frame, Sent, framing};
use bytes::Bytes;
use std::{sync::atomic::AtomicUsize, time::Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc as queue, oneshot};

pub const READ_PERMITS: usize = 4;
pub const RETURN_CAPACITY: usize = 32;
pub const MAX_EXCHANGES: usize = 64;

#[derive(Debug, Clone)]
pub struct Gateway {
    pub(super) owners: Arc<[Sender<Event>]>,
    admission: Arc<Admission>,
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
            admission: self.applications[0].admission.clone(),
            next: self.next_owner.clone(),
        }
    }
}

impl Gateway {
    /// Call at socket accept, before any TLS work. None refuses the socket.
    pub fn accept(&self, listener: Listener, source: IpAddr) -> Option<Accepted> {
        self.admission.accept(listener, source)
    }

    pub fn queued(&self) -> Queued {
        self.admission.queued()
    }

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
        let route = self.admission.tenants.get(&tenant);
        let engine = route.ok_or(io::ErrorKind::NotFound)?.engine;
        let slot = match peer {
            Peer::Client => Some(
                self.admission
                    .tunnel(tenant, source)
                    .ok_or(io::ErrorKind::ResourceBusy)?,
            ),
            Peer::Member(_) => None,
        };
        let owner = self.next.fetch_add(1, Ordering::Relaxed) % self.owners.len();
        let (tx, rx) = oneshot::channel();
        self.owners[owner]
            .send(Event::Attach(tenant, engine, peer, source, slot, tx))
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

// The last owner of the encoded body returns the credit. Enqueueing a
// command or handing a clone to HTTP/2 cannot release it early.
#[derive(Debug)]
pub(crate) struct DeliveryCredit {
    pub inbox: Sender<Event>,
    pub connection: ConnectionId,
    pub charge: usize,
}
struct DeliveryBody {
    bytes: Vec<u8>,
    _credit: DeliveryCredit,
    live_bytes: Option<Arc<AtomicUsize>>,
}
impl AsRef<[u8]> for DeliveryBody {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}
impl Drop for DeliveryBody {
    fn drop(&mut self) {
        if let Some(bytes) = &self.live_bytes {
            bytes.fetch_sub(self.bytes.len(), Ordering::Relaxed);
        }
    }
}
impl Drop for DeliveryCredit {
    fn drop(&mut self) {
        let _ = self
            .inbox
            .send(Event::Drained(self.connection, self.charge));
    }
}

#[derive(PartialEq, Eq)]
enum Stage {
    Greeting,
    Ready,
    Active,
}

pub(super) struct Wire {
    tunnel: Tunnel,
    stage: Stage,
    live_bytes: Arc<AtomicUsize>,
    tx: queue::Sender<Command>,
    _terminate: oneshot::Sender<()>,
    limit: usize,
    pub(super) closing: bool,
    pub(super) slot: Option<TunnelSlot>,
    heard: Instant,
}

impl Wire {
    pub(super) fn activate(&mut self, request: &crate::Request) -> bool {
        if self.stage != Stage::Ready
            || request.operation_id() == datamodel::operation_id::cluster::PUBLISH_CONNECTIVITY
        {
            return false;
        }
        self.stage = Stage::Active;
        true
    }

    pub(super) fn authenticated_limit(&self) -> bool {
        self.limit == framing::SESSION_LIMIT
    }

    fn guest(&self) -> bool {
        self.slot.as_ref().is_some_and(TunnelSlot::guest)
    }

    fn send(&self, command: Command) -> io::Result<()> {
        self.tx
            .try_send(command)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    fn read(&mut self, bytes: &Bytes) -> io::Result<Option<(ExchangeId, Action)>> {
        if bytes.len() > self.limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.heard = Instant::now();
        let action = self.tunnel.read(bytes)?;
        if (self.stage == Stage::Greeting)
            != matches!(action, Some((_, Action::Open(crate::Exchange::Connect(_)))))
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(action)
    }

    fn encode(&self, frame: impl Into<Sent>, credit: Option<DeliveryCredit>) -> io::Result<()> {
        // The engine sees shared projection leaves, not their encoded size.
        // Enforce a byte window here too. A single snapshot has its own
        // SERVER_LIMIT allowance, so a large snapshot cannot starve updates.
        use ::protocol::{Message::ClusterSubscribe, msg::ClusterSubscribe as C};
        let frame = frame.into();
        let live = matches!(
            &frame,
            Sent::Frame(Frame {
                message: ClusterSubscribe(
                    C::Update(_) | C::Core(_) | C::EntityUpdate(_) | C::Full(_)
                ),
                ..
            })
        );
        if live && self.live_bytes.load(Ordering::Relaxed) >= crate::node_subscription::CREDIT_BYTES
        {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let body = frame.encode();
        if body.len() > framing::SERVER_LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let bytes = match credit {
            Some(credit) => Bytes::from_owner(DeliveryBody {
                live_bytes: live.then(|| {
                    self.live_bytes.fetch_add(body.len(), Ordering::Relaxed);
                    self.live_bytes.clone()
                }),
                bytes: body,
                _credit: credit,
            }),
            None => body.into(),
        };
        self.send(Command::Send(bytes))
    }

    pub(super) fn output(&mut self, mut message: Message<ExchangeId>) -> io::Result<()> {
        if self.closing {
            return Ok(());
        }
        if let Message::Reply {
            result: Ok(reply), ..
        } = &message
        {
            if let Reply::ClusterBootstrap(page) = reply
                && self.stage == Stage::Greeting
                && !page.more
            {
                self.stage = Stage::Ready;
            }
            let limit = match reply {
                // The inventory proves the key of a signer of the root on
                // this tunnel. Allow a decision or a write of the root of
                // full size without binding a user session.
                Reply::RecoveryInventory(_) | Reply::Authenticated(_) | Reply::SignedIn { .. } => {
                    framing::SESSION_LIMIT
                }
                Reply::LoggedOut => framing::GUEST_LIMIT,
                _ => self.limit,
            };
            if limit != self.limit {
                self.limit = limit;
                self.send(Command::SetLimit(limit))?;
            }
        }
        let terminal = matches!(
            &message,
            Message::Reply {
                result: Ok(Reply::Evicted | Reply::SelfRevoked(_)),
                ..
            }
        );
        let credit = match &mut message {
            Message::Reply {
                result: Ok(Reply::NodeData(delivery)),
                ..
            } => delivery.credit.take(),
            _ => None,
        };
        let frame = self.tunnel.output(message)?;
        self.encode(frame, credit)?;
        if terminal {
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
        slot: Option<TunnelSlot>,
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
        let heard = Instant::now();
        if slot.is_some() {
            self.guests
                .insert((heard + self.services.limits.guest_idle, id));
        }
        self.wires.insert(
            id,
            Wire {
                tunnel: Tunnel::new(id),
                stage: if member {
                    Stage::Greeting
                } else {
                    Stage::Active
                },
                live_bytes: Arc::default(),
                tx,
                _terminate: terminate,
                limit,
                closing: false,
                slot,
                heard,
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

    /// False refuses a request that binds a session: the sessions are full.
    pub(super) fn binds(&mut self, connection: ConnectionId, request: &crate::Request) -> bool {
        use crate::Request;
        let slot = match request {
            Request::ResumeSession(_) | Request::Issue { .. } => self
                .wires
                .get_mut(&connection)
                .and_then(|w| w.slot.as_mut()),
            _ => None,
        };
        slot.is_none_or(TunnelSlot::sign_in)
    }

    pub(super) fn bound(&mut self, connection: ConnectionId, session: bool) {
        if let Some(slot) = self
            .wires
            .get_mut(&connection)
            .and_then(|w| w.slot.as_mut())
        {
            slot.signed_in(session);
        }
    }

    pub(super) fn unbound(&mut self, connection: ConnectionId) {
        if let Some(wire) = self.wires.get_mut(&connection)
            && let Some(slot) = &mut wire.slot
        {
            slot.signed_out();
            wire.heard = Instant::now();
            self.guests
                .insert((wire.heard + self.services.limits.guest_idle, connection));
        }
    }

    // A message moves no entry. Each is checked against the last message
    // when it is due.
    pub(super) fn expire_guests(&mut self) {
        let now = Instant::now();
        let limits = self.services.limits;
        while let Some(&(at, connection)) = self.guests.first()
            && at <= now
        {
            self.guests.pop_first();
            let Some(wire) = self.wires.get_mut(&connection) else {
                continue;
            };
            if !wire.guest() || wire.closing {
                continue;
            }
            let range = (connection, ExchangeId(0))..=(connection, ExchangeId(u64::MAX));
            let allowed = match self.exchanges.active.range(range).next() {
                Some(_) => limits.guest_exchange,
                None => limits.guest_idle,
            };
            if wire.heard + allowed > now {
                self.guests.insert((wire.heard + allowed, connection));
                continue;
            }
            // The close can wait on a peer that does not read.
            wire.slot = None;
            self.graceful(connection);
        }
    }

    pub(super) fn decode(&mut self, c: ConnectionId, bytes: Bytes) -> io::Result<Option<Event>> {
        let Some(w) = self.wires.get_mut(&c) else {
            return Ok(None);
        };
        if w.closing {
            return Ok(None);
        }
        let Some((id, action)) = w.read(&bytes)? else {
            return Ok(None);
        };
        Ok(match action {
            Action::Open(open) => Some(Event::Open(c, id, open, bytes.len())),
            Action::Continue(step) => Some(Event::Continue(c, id, step, bytes.len())),
            Action::Respond(reply) => Some(Event::Route(Box::new(reverse::Route::Respond(
                c, id, reply,
            )))),
            Action::Refuse(frame) => {
                w.encode(frame, None)?;
                None
            }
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
            Open { connection, .. } | Cancel { connection, .. } | Answer { connection, .. } => {
                *connection
            }
        };
        let Some(w) = self.wires.get_mut(&c) else {
            return self.node_output.send(request).is_ok();
        };
        if w.closing {
            return false;
        }
        let frame = match request {
            Open { id, query, .. } => w.tunnel.reverse(id, query),
            Answer { id, result, .. } => w.tunnel.answer(id, result),
            // The wire protocol has no cancellation message for these queries.
            // A late response is consumed by the tunnel and ignored by the owner.
            Cancel { .. } => return true,
        };
        if frame.and_then(|frame| w.encode(frame, None)).is_err() {
            self.failed.push(c);
            return false;
        }
        true
    }
}

#[test]
fn delivery_credit_waits_for_the_last_transport_buffer() {
    use ::protocol::msg::ClusterSubscribe;
    use datamodel::wire::{
        ProjectionEntry, ProjectionFrame, ProjectionNode, ProjectionNodeKind, ProjectionPath,
    };
    let (inbox, events) = mpsc::channel();
    let connection = ConnectionId {
        application: 2,
        id: 3,
    };
    let (tx, mut output) = queue::channel(RETURN_CAPACITY);
    let (terminate, _terminated) = oneshot::channel();
    let wire = Wire {
        tunnel: Tunnel::new(connection),
        stage: Stage::Active,
        live_bytes: Arc::default(),
        tx,
        _terminate: terminate,
        limit: framing::SESSION_LIMIT,
        closing: false,
        slot: None,
        heard: Instant::now(),
    };
    let send = |payload| {
        wire.encode(
            Frame {
                id: ExchangeId(1),
                message: ClusterSubscribe::Update(ProjectionFrame {
                    control: None,
                    block_seq: 7,
                    snapshot: false,
                    entries: vec![ProjectionEntry {
                        path: ProjectionPath { elements: vec![1] },
                        removed: false,
                        node: Some(ProjectionNode {
                            key: 1,
                            kind: ProjectionNodeKind::Leaf,
                            leaf: payload,
                            children: vec![],
                        }),
                    }],
                })
                .into(),
            },
            Some(DeliveryCredit {
                inbox: inbox.clone(),
                connection,
                charge: 33,
            }),
        )
    };
    send(vec![0; crate::node_subscription::CREDIT_BYTES]).unwrap();
    assert!(events.try_recv().is_err());
    let Command::Send(bytes) = output.try_recv().unwrap() else {
        panic!()
    };
    let held = bytes.clone();
    drop(bytes);
    assert!(events.try_recv().is_err());
    assert_eq!(wire.live_bytes.load(Ordering::Relaxed), held.len());
    drop(held);
    assert_eq!(wire.live_bytes.load(Ordering::Relaxed), 0);
    assert!(matches!(events.try_recv(),Ok(Event::Drained(c,33)) if c==connection));
    send(vec![0; crate::node_subscription::CREDIT_BYTES]).unwrap();
    assert_eq!(send(vec![1]).unwrap_err().kind(), io::ErrorKind::WouldBlock);
}
