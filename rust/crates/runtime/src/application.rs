//! One synchronous inbox and exchange owner per application thread.
mod reverse;
pub(crate) mod transfer;
pub mod wire;
use crate::{
    Charge, ConnectionId, Continuation, Exchange, ExchangeId, Host, Incoming, Input, Message,
    Output, Reply, RequestId, Services, TenantConfig,
    admission::{Admission, Class, TunnelSlot},
    backup,
    engine_thread::EngineThread,
    exchange::{Exchanges, Service},
    router::{EngineMessage, EngineSender, OutboundRouter},
    services::{Dispatch, Step},
};
use ::application::work::Executor;
use blocklog::{Appender, TenantId};
use engine::{Error, Result};
use std::{
    collections::{BTreeSet, HashMap},
    io,
    net::IpAddr,
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use tokio::sync::oneshot;

#[derive(Debug)]
pub enum Peer {
    Client,
    Renewal(Arc<[u8]>),
    Member(u64),
}

// Raw input may contain credentials. Keep it out of debug output.
pub(super) enum Event {
    Connect(TenantId, usize, Peer, Option<IpAddr>, Sender<ConnectionId>),
    Attach(
        TenantId,
        usize,
        Peer,
        Option<IpAddr>,
        Option<TunnelSlot>,
        oneshot::Sender<wire::Connection>,
    ),
    Bytes(
        ConnectionId,
        bytes::Bytes,
        tokio::sync::OwnedSemaphorePermit,
    ),
    Graceful(ConnectionId),
    Drained(ConnectionId, usize),
    Transfer(Box<transfer::Event>),
    Route(Box<reverse::Route>),
    Open(ConnectionId, ExchangeId, Exchange, usize),
    Continue(ConnectionId, ExchangeId, Continuation, usize),
    Disconnect(ConnectionId),
    Engine(Output),
    Ask(Box<crate::secrets::Ask>),
    Answer(Box<crate::secrets::Answer>),
    Completed(ConnectionId, RequestId, Box<Result<Step>>),
    Stop,
}

/// In-memory peer of one application thread. The peer chooses exchange IDs
/// and supplies decoded openings. Engine request IDs stay inside the runtime.
#[derive(Debug)]
pub struct Application {
    admission: Arc<Admission>,
    inbox: Sender<Event>,
    pub node_requests: Receiver<crate::ServerRequest>,
    pub outputs: Receiver<Output<ExchangeId>>,
}

impl Application {
    fn enqueue(&self, event: Event) -> io::Result<()> {
        self.inbox
            .send(event)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub fn connect(&mut self, tenant: TenantId) -> io::Result<ConnectionId> {
        self.connect_from(tenant, Peer::Client, None)
    }

    /// Trusted cluster transport only. Supply the peer leaf from the
    /// authenticated TLS session, never certificate bytes from a request.
    pub fn connect_node(
        &mut self,
        tenant: TenantId,
        peer_certificate_pem: Vec<u8>,
    ) -> io::Result<ConnectionId> {
        self.connect_from(tenant, Peer::Renewal(peer_certificate_pem.into()), None)
    }

    /// In-memory adapter for an already authenticated member, including
    /// the primary's local worker. The peer cannot supply its own identity.
    pub fn connect_member(&mut self, tenant: TenantId, node: u64) -> io::Result<ConnectionId> {
        self.connect_from(tenant, Peer::Member(node), None)
    }

    /// The trusted adapter supplies the socket address. Local peers have none.
    pub fn connect_from(
        &mut self,
        tenant: TenantId,
        peer: Peer,
        source: Option<IpAddr>,
    ) -> io::Result<ConnectionId> {
        let route = self.admission.tenants.get(&tenant);
        let engine = route.ok_or(io::ErrorKind::NotFound)?.engine;
        let (tx, rx) = mpsc::channel();
        self.enqueue(Event::Connect(tenant, engine, peer, source, tx))?;
        rx.recv().map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub fn open(
        &self,
        connection: ConnectionId,
        id: ExchangeId,
        exchange: Exchange,
    ) -> io::Result<()> {
        self.enqueue(Event::Open(connection, id, exchange, 0))
    }

    /// Send the next client message on a live exchange.
    pub fn send(
        &self,
        connection: ConnectionId,
        id: ExchangeId,
        message: Continuation,
    ) -> io::Result<()> {
        self.enqueue(Event::Continue(connection, id, message, 0))
    }

    pub fn disconnect(&self, connection: ConnectionId) -> io::Result<()> {
        self.enqueue(Event::Disconnect(connection))
    }
}

struct ApplicationThread {
    index: usize,
    next_connection: u64,
    wires: HashMap<ConnectionId, wire::Wire>,
    guests: BTreeSet<(Instant, ConnectionId)>,
    failed: Vec<ConnectionId>,
    transfers: transfer::Transfers,
    directory: Arc<std::sync::Mutex<reverse::Directory>>,
    router: OutboundRouter,
    admission: Arc<Admission>,
    reverse: reverse::Reverse,
    node_output: Sender<crate::ServerRequest>,
    inbox: Receiver<Event>,
    sender: Sender<Event>,
    executor: Executor,
    storage: Arc<crate::assets::Storage>,
    stopping: Arc<AtomicBool>,
    engines: Vec<EngineSender>,
    connections: HashMap<ConnectionId, (TenantId, usize, Option<IpAddr>)>,
    exchanges: Exchanges,
    services: Arc<Services>,
    output: Sender<Output<ExchangeId>>,
}

impl ApplicationThread {
    fn emit(&mut self, mut output: Output<ExchangeId>) -> io::Result<()> {
        if let Output::Send {
            connection,
            message:
                Message::Reply {
                    result: Ok(Reply::NodeData(delivery)),
                    ..
                },
        } = &mut output
        {
            delivery.credit = Some(wire::DeliveryCredit {
                connection: *connection,
                inbox: self.sender.clone(),
                charge: delivery.charge,
            });
        }
        let connection = match &output {
            Output::Send { connection, .. } | Output::Close { connection } => connection,
        };
        if let Some(wire) = self.wires.get_mut(connection) {
            match output {
                Output::Send {
                    connection,
                    message,
                } => {
                    if wire.output(message).is_err() {
                        self.failed.push(connection);
                    }
                }
                Output::Close { connection } => {
                    self.wires.remove(&connection);
                }
            }
            return Ok(());
        }
        self.output
            .send(output)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    fn dispatch(&self, connection: ConnectionId, id: RequestId) -> Dispatch<'_> {
        Dispatch {
            services: &self.services,
            executor: &self.executor,
            inbox: &self.sender,
            connection,
            tenant: self.connections[&connection].0,
            source: self.connections[&connection].2,
            id,
        }
    }

    fn send(
        &self,
        connection: ConnectionId,
        tenant: TenantId,
        engine: usize,
        message: Incoming,
        charge: Option<Charge>,
    ) -> io::Result<()> {
        if let Err(error) = self.engines[engine].send(Input {
            tenant,
            connection,
            message,
            charge,
        }) && !self.stopping.load(Ordering::Acquire)
        {
            return Err(error);
        }
        Ok(())
    }

    fn reply(
        &mut self,
        connection: ConnectionId,
        id: ExchangeId,
        result: Result<Reply>,
    ) -> io::Result<()> {
        self.emit(Output::Send {
            connection,
            message: Message::Reply { id, result },
        })
    }

    fn step(
        &mut self,
        connection: ConnectionId,
        id: RequestId,
        step: Result<Step>,
    ) -> io::Result<()> {
        let exchange = self.exchanges.pending[&id];
        let result = match step {
            Ok(Step::Submitted) => {
                self.exchanges.services.insert(id, Service::Working);
                return Ok(());
            }
            Ok(Step::Call(request, _)) if !self.binds(connection, &request) => Err(Error::Busy),
            Ok(Step::Call(request, task)) => {
                let id = self.exchanges.renew(connection, id);
                if let Some(task) = task {
                    self.exchanges.services.insert(id, Service::Engine(task));
                }
                let (tenant, engine, _) = self.connections[&connection];
                return self.send(
                    connection,
                    tenant,
                    engine,
                    Incoming::Request { id, request },
                    None,
                );
            }
            Ok(Step::Wait(reply, waiting)) => {
                self.exchanges
                    .services
                    .insert(id, Service::Waiting(waiting));
                return self.reply(connection, exchange, Ok(reply));
            }
            Ok(Step::Transfer(plan)) => return self.offer(connection, id, *plan),
            Ok(Step::Reply(reply)) => Ok(reply),
            Err(error) => Err(error),
        };
        let message = self
            .exchanges
            .receive(connection, Message::Reply { id, result });
        self.emit(Output::Send {
            connection,
            message,
        })
    }

    fn receive(&mut self, connection: ConnectionId, message: Message) -> io::Result<()> {
        if !self.connections.contains_key(&connection) {
            return Ok(());
        }
        if let Message::Reply {
            id,
            result: Ok(Reply::LoggedOut),
        } = &message
        {
            // A service result for the old identity must never reach a new one.
            let range = (connection, ExchangeId(0))..=(connection, ExchangeId(u64::MAX));
            let cancel: Vec<_> = self
                .exchanges
                .active
                .range(range)
                .map(|(_, id)| *id)
                .filter(|i| {
                    matches!(
                        self.exchanges.services.get(i),
                        Some(
                            Service::Working
                                | Service::Waiting(_)
                                | Service::Observing
                                | Service::Transfer(_)
                                | Service::Claim(_)
                                | Service::Transferring { .. }
                        )
                    )
                })
                .collect();
            for old in cancel {
                self.cancel_routes(old);
                self.cancel_transfer(old);
                self.step(connection, old, Err(Error::Denied))?;
            }
            self.unbound(connection);
            return self.step(connection, *id, Ok(Step::Reply(Reply::LoggedOut)));
        }
        // A cancelled observation may still have an engine resolution in flight.
        if let Message::Reply { id, .. } = &message
            && !self.exchanges.pending.contains_key(id)
        {
            return Ok(());
        }
        if let Message::Reply { id, result } = &message
            && self.exchanges.logins.get(&connection) == Some(id)
        {
            self.bound(connection, matches!(result, Ok(Reply::Authenticated(_))));
        }
        let message = match message {
            Message::Reply {
                id,
                result: Ok(Reply::Welcome(mut welcome)),
            } => {
                if let Some(api) = &self.services.member_api {
                    welcome.api = api.clone();
                }
                Message::Reply {
                    id,
                    result: Ok(Reply::Welcome(welcome)),
                }
            }
            Message::Reply { id, result }
                if matches!(self.exchanges.services.get(&id), Some(Service::Claim(_))) =>
            {
                return self.approve(connection, id, result);
            }
            Message::Reply {
                id,
                result: Ok(Reply::Plan(plan)),
            } => return self.observe(connection, id, *plan),
            Message::Reply {
                id,
                result: Ok(reply),
            } => {
                if let Some(Service::Engine(task)) = self.exchanges.services.remove(&id) {
                    let id = self.exchanges.renew(connection, id);
                    let step = self.dispatch(connection, id).start(task, reply);
                    return self.step(connection, id, step);
                }
                Message::Reply {
                    id,
                    result: Ok(reply),
                }
            }
            other => other,
        };
        let message = self.exchanges.receive(connection, message);
        self.emit(Output::Send {
            connection,
            message,
        })
    }

    fn resume(
        &mut self,
        connection: ConnectionId,
        exchange: ExchangeId,
        message: Continuation,
    ) -> io::Result<()> {
        let Some(&id) = self.exchanges.active.get(&(connection, exchange)) else {
            return Ok(());
        };
        if !matches!(self.exchanges.services.get(&id), Some(Service::Waiting(_))) {
            return Ok(());
        }
        let Some(Service::Waiting(waiting)) = self.exchanges.services.remove(&id) else {
            unreachable!()
        };
        let id = self.exchanges.renew(connection, id);
        let step = self.dispatch(connection, id).resume(*waiting, message);
        self.step(connection, id, step)
    }

    fn register(
        &mut self,
        tenant: TenantId,
        engine: usize,
        peer: Peer,
        source: Option<IpAddr>,
    ) -> io::Result<ConnectionId> {
        self.next_connection += 1;
        let connection = ConnectionId {
            application: self.index,
            id: self.next_connection,
        };
        self.connections
            .insert(connection, (tenant, engine, source));
        match peer {
            Peer::Client => {}
            Peer::Renewal(leaf) => {
                self.exchanges.peers.insert(connection, leaf);
            }
            Peer::Member(node) => {
                self.register_member(connection, node)?;
                return Ok(connection);
            }
        }
        self.send(connection, tenant, engine, Incoming::Register, None)?;
        Ok(connection)
    }

    fn run(mut self) -> io::Result<()> {
        while let Some(event) = self.next_event()? {
            if self.stopping.load(Ordering::Acquire) || matches!(event, Event::Stop) {
                break;
            }
            self.handle(event)?;
        }
        Ok(())
    }

    fn handle(&mut self, event: Event) -> io::Result<()> {
        let (connection, tenant, engine, message) = match event {
            Event::Connect(tenant, engine, peer, source, tx) => {
                let c = self.register(tenant, engine, peer, source)?;
                if tx.send(c).is_err() {
                    self.failed.push(c);
                }
                return Ok(());
            }
            Event::Attach(tenant, engine, peer, source, slot, tx) => {
                let member = matches!(peer, Peer::Member(_));
                let c = self.register(tenant, engine, peer, source)?;
                self.attach(c, member, slot, tx);
                return Ok(());
            }
            Event::Bytes(c, bytes, _guard) => {
                match self.decode(c, bytes) {
                    Ok(Some(action)) => self.handle(action)?,
                    Ok(None) => {}
                    Err(_) => self.failed.push(c),
                }
                return Ok(());
            }
            Event::Graceful(c) => {
                self.graceful(c);
                return Ok(());
            }
            Event::Transfer(step) => return self.transfer(*step),
            Event::Route(route) => {
                self.handle_route(*route)?;
                return Ok(());
            }
            Event::Open(connection, exchange, opening, bytes) => {
                let Some(&(tenant, engine, source)) = self.connections.get(&connection) else {
                    return Ok(());
                };
                // A reply on a reused live ID would be ambiguous.
                let range = (connection, ExchangeId(0))..=(connection, ExchangeId(u64::MAX));
                if self.exchanges.contains(connection, exchange)
                    || self
                        .exchanges
                        .active
                        .range(range)
                        .nth(wire::MAX_EXCHANGES - 1)
                        .is_some()
                {
                    self.connections.remove(&connection);
                    let message = self.detach(connection, tenant);
                    self.emit(Output::Close { connection })?;
                    (connection, tenant, engine, message)
                } else {
                    let opened = self
                        .admit(connection, tenant, source, &opening, bytes)
                        .and_then(|charge| {
                            let (id, request) =
                                self.exchanges.open(connection, exchange, opening)?;
                            Ok((id, request, charge))
                        });
                    match opened {
                        Ok((id, request, _)) if !self.binds(connection, &request) => {
                            return self.step(connection, id, Err(Error::Busy));
                        }
                        Ok((id, request, charge)) => {
                            let message = Incoming::Request { id, request };
                            return self.send(connection, tenant, engine, message, Some(charge));
                        }
                        Err(error) => {
                            self.emit(Output::Send {
                                connection,
                                message: Message::Reply {
                                    id: exchange,
                                    result: Err(error),
                                },
                            })?;
                            return Ok(());
                        }
                    }
                }
            }
            Event::Continue(connection, exchange, message, bytes) => {
                if !matches!(message, Continuation::Stop | Continuation::Acquire(_)) {
                    self.resume(connection, exchange, message)?;
                    return Ok(());
                }
                if let Some(&id) = self.exchanges.active.get(&(connection, exchange))
                    && matches!(self.exchanges.services.get(&id), Some(Service::Observing))
                {
                    self.cancel_routes(id);
                    self.step(connection, id, Err(Error::Unavailable))?;
                    return Ok(());
                }
                let stop = matches!(message, Continuation::Stop);
                let Some((id, request)) = self.exchanges.advance(connection, exchange, message)
                else {
                    return Ok(());
                };
                let (tenant, engine, source) = self.connections[&connection];
                let message = Incoming::Request { id, request };
                if !stop {
                    let reserved = self.admission.reserve(tenant, Class::Member, bytes, source);
                    let Some(charge) = reserved else {
                        return self.step(connection, id, Err(Error::Busy));
                    };
                    return self.send(connection, tenant, engine, message, Some(charge));
                }
                (connection, tenant, engine, message)
            }
            Event::Drained(connection, bytes) => {
                let Some(&(tenant, engine, _)) = self.connections.get(&connection) else {
                    return Ok(());
                };
                (connection, tenant, engine, Incoming::Drained(bytes))
            }
            Event::Disconnect(connection) => {
                let Some((tenant, engine, _)) = self.connections.remove(&connection) else {
                    return Ok(());
                };
                let message = self.detach(connection, tenant);
                self.wires.remove(&connection);
                (connection, tenant, engine, message)
            }
            // End on the original request is the only client-visible completion.
            Event::Engine(Output::Send {
                message:
                    Message::Reply {
                        result: Ok(Reply::Unsubscribed),
                        ..
                    },
                ..
            }) => return Ok(()),
            Event::Engine(Output::Send {
                connection,
                message,
            }) => {
                self.receive(connection, message)?;
                return Ok(());
            }
            Event::Ask(ask) => {
                self.ask(*ask);
                return Ok(());
            }
            Event::Answer(answer) => {
                self.answer(*answer);
                return Ok(());
            }
            Event::Completed(connection, id, result) => {
                if self.exchanges.services.remove(&id).is_some() {
                    self.step(connection, id, *result)?;
                }
                return Ok(());
            }
            Event::Engine(Output::Close { connection }) => {
                // A queued terminal message closes the wire in order.
                // Dropping its handle sends Disconnect after the last flush.
                if self.wires.get(&connection).is_some_and(|wire| wire.closing) {
                    return Ok(());
                }
                if let Some((tenant, _, _)) = self.connections.remove(&connection) {
                    self.detach(connection, tenant);
                    self.emit(Output::Close { connection })?;
                }
                return Ok(());
            }
            Event::Stop => unreachable!(),
        };
        self.send(connection, tenant, engine, message, None)
    }

    // A refusal here leaves nothing behind: no exchange and no engine request.
    fn admit(
        &self,
        connection: ConnectionId,
        tenant: TenantId,
        source: Option<IpAddr>,
        opening: &Exchange,
        bytes: usize,
    ) -> Result<Charge> {
        if let Some(source) = source
            && opening.credential_attempt()
            && !self.admission.credential_attempt(source)
        {
            return Err(Error::Busy);
        }
        let class = if self.exchanges.members.contains_key(&connection) {
            Class::Member
        } else if self
            .wires
            .get(&connection)
            .is_some_and(|w| w.authenticated_limit())
        {
            Class::Session
        } else {
            Class::Guest
        };
        self.admission
            .reserve(tenant, class, bytes, source)
            .ok_or(Error::Busy)
    }
}

/// Static assignment for a group of application and engine threads sharing one appender.
#[derive(Debug)]
pub struct Runtime {
    pub backup: backup::Service,
    io: tokio::runtime::Handle,
    owned_io: Option<tokio::runtime::Runtime>,
    next_owner: Arc<std::sync::atomic::AtomicUsize>,
    applications: Vec<Application>,
    stopping: Arc<AtomicBool>,
    workers: Vec<JoinHandle<io::Result<()>>>,
    engines: Vec<(EngineSender, JoinHandle<Result<()>>)>,
}

impl Runtime {
    /// Use this handle for the listener when starting from a synchronous host.
    pub fn io_handle(&self) -> &tokio::runtime::Handle {
        &self.io
    }

    pub fn start<H: Host + Send + 'static>(
        appender: Appender,
        applications: NonZeroUsize,
        assignments: Vec<Vec<TenantConfig>>,
        requests_per_turn: NonZeroUsize,
        host: impl FnMut() -> H,
    ) -> Result<Self> {
        Self::start_with_services(
            appender,
            applications,
            assignments,
            requests_per_turn,
            Arc::new(Services::default()),
            host,
        )
    }

    pub fn start_with_services<H: Host + Send + 'static>(
        appender: Appender,
        applications: NonZeroUsize,
        assignments: Vec<Vec<TenantConfig>>,
        requests_per_turn: NonZeroUsize,
        services: Arc<Services>,
        mut host: impl FnMut() -> H,
    ) -> Result<Self> {
        let mut routes = HashMap::new();
        for (engine, tenants) in assignments.iter().enumerate() {
            for tenant in tenants {
                assert!(
                    routes.insert(tenant.id, engine).is_none(),
                    "assign a tenant to one engine"
                );
            }
        }
        // A host can enter its existing runtime before starting the primary.
        // Standalone synchronous callers share one runtime across all owners.
        let (io, owned_io) = match tokio::runtime::Handle::try_current() {
            Ok(handle) => (handle, None),
            Err(_) => {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()?;
                (runtime.handle().clone(), Some(runtime))
            }
        };
        let executor = Executor::new(
            io.clone(),
            services.expensive_limit,
            services.provider_limit,
        );
        let storage = Arc::new(crate::assets::Storage::new(
            services.assets.clone(),
            services.transfer_limit,
        )?);
        // Only a dedicated physical log can take its destination from
        // tenant settings. An explicit host target always takes precedence.
        let backup = backup::Service::start(
            &io,
            appender.reader.physical.clone(),
            services.backup_policy,
            backup::Config::Disabled,
        )?;
        let dedicated = routes.len() == 1
            && appender
                .reader
                .tenants()
                .iter()
                .all(|id| routes.contains_key(id));
        let admission = Arc::new(Admission::new(services.limits, routes.into_iter()));
        let (senders, inboxes): (Vec<_>, Vec<_>) =
            (0..applications.get()).map(|_| mpsc::channel()).unzip();
        let stopping = Arc::new(AtomicBool::new(false));
        let router = OutboundRouter {
            inboxes: senders,
            stopping: stopping.clone(),
            replay: crate::node_subscription::ReplayPool::new(
                io.clone(),
                services.expensive_limit.get(),
            ),
        };
        let mut engines = Vec::new();
        for tenants in assignments {
            let host = host();
            let local = dedicated && tenants.first().is_some_and(|t| !host.managed(t.id));
            let progress = local.then(|| crate::settings::Progress {
                tenant: tenants[0].id,
                log: appender.reader.physical.clone(),
                updates: backup.updates.clone(),
            });
            match EngineThread::start(
                appender.clone(),
                tenants,
                requests_per_turn,
                host,
                router.clone(),
                (local && services.backup.is_none()).then(|| backup.config.clone()),
                progress,
            ) {
                Ok(worker) => {
                    if local {
                        let owner = worker.0.owner.clone();
                        let mut updates = backup.updates.clone();
                        io.spawn(async move {
                            while updates.changed().await.is_ok() {
                                owner.unpark();
                            }
                        });
                    }
                    engines.push(worker);
                }
                Err(error) => {
                    stopping.store(true, Ordering::Release);
                    for (sender, worker) in engines {
                        sender.owner.unpark();
                        let _ = worker.join();
                    }
                    return Err(error);
                }
            }
        }
        if let Some(config) = &services.backup {
            backup.config.send_replace(config.clone());
        }
        let directory = Arc::new(std::sync::Mutex::new(reverse::Directory::default()));
        let mut applications = Vec::new();
        let mut workers = Vec::new();
        for (id, inbox) in inboxes.into_iter().enumerate() {
            let (output, outputs) = mpsc::channel();
            let (node_output, node_requests) = mpsc::channel();
            let owner = ApplicationThread {
                index: id,
                next_connection: 0,
                wires: HashMap::new(),
                guests: BTreeSet::new(),
                failed: Vec::new(),
                transfers: Default::default(),
                directory: directory.clone(),
                router: router.clone(),
                admission: admission.clone(),
                reverse: Default::default(),
                node_output,
                inbox,
                sender: router.inboxes[id].clone(),
                executor: executor.clone(),
                storage: storage.clone(),
                stopping: stopping.clone(),
                output,
                connections: HashMap::new(),
                exchanges: Exchanges::default(),
                services: services.clone(),
                engines: engines.iter().map(|(sender, _)| sender.clone()).collect(),
            };
            workers.push(thread::spawn(move || owner.run()));
            applications.push(Application {
                node_requests,
                admission: admission.clone(),
                inbox: router.inboxes[id].clone(),
                outputs,
            });
        }
        Ok(Self {
            io,
            owned_io,
            backup,
            next_owner: Default::default(),
            applications,
            stopping,
            workers,
            engines,
        })
    }

    fn owner(&self, tenant: &TenantId) -> Result<&EngineSender> {
        let route = self.applications[0].admission.tenants.get(tenant);
        Ok(&self.engines[route.ok_or(Error::Unavailable)?.engine].0)
    }

    /// The reply follows durable publication of the decision.
    pub async fn apply_control(
        &self,
        tenant: TenantId,
        submission: datamodel::protocols::ControlSubmission,
    ) -> Result<()> {
        let (reply, completion) = oneshot::channel();
        self.owner(&tenant)?.post(EngineMessage::Control {
            tenant,
            submission: Box::new(submission),
            reply,
        })?;
        completion.await.map_err(|_| Error::Unavailable)?
    }

    /// Withdraw external routing first. Busy means a turn is still queued or
    /// in flight. The decision hands leadership over at the final head after
    /// it drains.
    pub async fn retire(
        &self,
        tenant: TenantId,
        control_seq: u32,
        write: datamodel::entities::core::ControlWrite,
    ) -> Result<engine::Engine> {
        let (reply, completion) = oneshot::channel();
        self.owner(&tenant)?.post(EngineMessage::Retire {
            tenant,
            control_seq,
            write: Box::new(write),
            reply,
        })?;
        completion.await.map_err(|_| Error::Unavailable)?
    }

    pub fn application(&mut self, id: usize) -> &mut Application {
        &mut self.applications[id]
    }

    /// Abandon exchanges. Only the engine waits for storage.
    pub fn shutdown(mut self) -> Result<()> {
        self.stop()
    }

    fn stop(&mut self) -> Result<()> {
        self.stopping.store(true, Ordering::Release);
        for app in &self.applications {
            let _ = app.enqueue(Event::Stop);
        }
        for (sender, _) in &self.engines {
            sender.owner.unpark();
        }
        if let Some(runtime) = self.owned_io.take() {
            // A running blocking provider cannot be preempted. Its reply can
            // be discarded without holding up the independent engine sync.
            runtime.shutdown_background();
        }
        let mut result = Ok(());
        for (_, worker) in self.engines.drain(..) {
            result = result.and(worker.join().unwrap());
        }
        for worker in self.workers.drain(..) {
            result = result.and(worker.join().unwrap().map_err(Into::into));
        }
        result
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if !self.engines.is_empty() || !self.workers.is_empty() {
            let _ = self.stop();
        }
    }
}
