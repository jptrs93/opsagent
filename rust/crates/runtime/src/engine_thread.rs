use crate::{
    ConnectionId, Identity, Incoming, Input, Message, Output, Request, RequestId, dispatch,
    router::{EngineSender, OutboundRouter},
    scheduler::Scheduler,
    subscriptions::Subscriptions,
};
use blocklog::{Appender, TenantId};
use datamodel::{
    block::Block,
    entities::core::{NonEmptyBytes, SealedSecret},
};
use engine::{Caller, Committed, Committer, Engine, Error, Proposal, Result};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    io,
    num::NonZeroUsize,
    sync::atomic::Ordering,
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Synchronous services on the engine thread. Invalid credentials return Denied.
pub trait Host {
    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }
    fn authenticate(
        &self,
        _tenant: TenantId,
        engine: &Engine,
        _now: i64,
        credential: &[u8],
    ) -> Result<Caller> {
        crate::authenticate(engine, credential)
    }
    fn local_ca_available(&self, _tenant: TenantId) -> bool {
        false
    }
    /// A managed host fixes the host sections of the cluster settings.
    fn managed(&self, _tenant: TenantId) -> bool {
        false
    }
    /// Runs after each block of the tenant is durable, before its replies
    /// leave. The host refreshes what it derives from the committed state.
    fn published(
        &self,
        _tenant: TenantId,
        _engine: &Engine,
        _changes: &engine::EntityChanges,
    ) -> Result<()> {
        Ok(())
    }
    fn vault(&self, _tenant: TenantId) -> Option<&crate::vault::Vault> {
        None
    }
    fn seal(&self, tenant: TenantId, id: u64, value: &[u8]) -> Result<SealedSecret> {
        self.vault(tenant)
            .and_then(|v| v.current())
            .and_then(|m| m.seal(id, value))
            .ok_or(Error::Unavailable)
    }
    fn sign(&self, tenant: TenantId, proposal: &Proposal) -> io::Result<NonEmptyBytes>;
    fn verify(&self, tenant: &TenantId, block: &Block) -> Result<()>;
    fn unseal(&self, tenant: TenantId, id: u64, secret: &SealedSecret) -> Result<Vec<u8>> {
        self.vault(tenant)
            .and_then(|v| v.current())
            .and_then(|m| m.unseal(id, secret))
            .ok_or(Error::Unavailable)
    }
}

#[derive(Debug)]
pub struct Primary {
    pub node: u64,
    pub epoch: u64,
}

#[derive(Debug)]
pub struct TenantConfig {
    pub id: TenantId,
    pub engine: Engine,
    pub primary: Primary,
}

pub(super) type Batch = Vec<(ConnectionId, Message)>;

#[derive(Debug)]
pub(super) struct Command {
    pub connection: ConnectionId,
    pub id: RequestId,
    pub request: Request,
}

#[derive(Debug, Default)]
pub(super) struct Tenant {
    pub connections: HashMap<ConnectionId, Option<Identity>>,
    pub expiries: BTreeSet<(i64, ConnectionId)>,
    pub subscriptions: Subscriptions,
    pub forest: projection::Forest,
    pub nodes: crate::drains::Nodes,
    pub log_size: u64,
    pub backup_status: Option<datamodel::wire::BackupStatus>,
    pub pending: VecDeque<Queued>,
}

#[derive(Debug)]
pub(super) enum Queued {
    Request(Command),
    Connected(u64, Option<std::net::IpAddr>),
    Disconnected(u64),
    Disconnect(ConnectionId),
}
impl Tenant {
    pub(super) fn disconnect(&mut self, id: ConnectionId) {
        // A peer disconnect can cross an engine-initiated close.
        if let Some(Some(identity)) = self.connections.remove(&id) {
            self.expiries.remove(&(identity.expires_at, id));
            self.subscriptions.remove_all(id, |_| {});
        }
    }

    fn terminate(&mut self, connection: ConnectionId, outbox: &mut VecDeque<Output>) {
        self.disconnect(connection);
        outbox.push_back(Output::Close { connection });
    }
}

/// One owner drives all tenants assigned to this runtime.
#[derive(Debug)]
pub struct EngineRuntime {
    backup: Option<crate::settings::Backup>,
    writer: Committer<Batch>,
    tenants: HashMap<TenantId, Tenant>,
    scheduler: Scheduler,
    requests_per_turn: NonZeroUsize,
    pub outbox: VecDeque<Output>,
}

impl EngineRuntime {
    pub fn new(appender: Appender, requests_per_turn: NonZeroUsize) -> Self {
        Self {
            writer: Committer::new(appender),
            backup: None,
            tenants: HashMap::new(),
            scheduler: Scheduler::default(),
            requests_per_turn,
            outbox: VecDeque::new(),
        }
    }

    pub fn attach(&mut self, config: TenantConfig, now: i64, host: &impl Host) -> Result<()> {
        let TenantConfig {
            id,
            engine,
            primary,
        } = config;
        self.writer
            .attach(id, engine, |tenant, block| host.verify(tenant, block))?;
        let mut tenant = Tenant {
            log_size: self.writer.log_size(&id),
            ..Tenant::default()
        };
        let result = self.writer.run(
            id,
            |engine| {
                tenant.forest = projection::Forest::build(engine)?;
                tenant.nodes.seq = engine.head().map_or(0, |h| h.block_seq.0);
                if let Some(backup) = &mut self.backup {
                    backup.refresh(id, engine, host);
                }
                engine.start_primary(primary.node, primary.epoch, now)?;
                if host.vault(id).and_then(|vault| vault.current()).is_some() {
                    engine.set_secrets_unlocked(now, true)?;
                }
                Ok(Batch::new())
            },
            |proposal| host.sign(id, proposal),
        );
        if let Err(error) = result {
            self.writer.detach(&id);
            return Err(error);
        }
        self.tenants.insert(id, tenant);
        self.schedule(id);
        Ok(())
    }

    pub fn receive(&mut self, input: Input) {
        let Input {
            tenant: id,
            connection,
            message,
        } = input;
        let tenant = self.tenants.get_mut(&id).unwrap();
        match message {
            Incoming::Register => {
                tenant.connections.insert(connection, None);
            }
            Incoming::NodeConnected { node, source } => {
                // A committed eviction may have raced transport authentication.
                if !tenant.forest.is_member(node) {
                    self.outbox.push_back(Output::Close { connection });
                    return;
                }
                tenant.connections.insert(connection, None);
                tenant.nodes.connect(node, connection);
                tenant.pending.push_back(Queued::Connected(node, source));
                self.schedule(id);
            }
            Incoming::NodeDisconnected { node } => {
                if tenant.nodes.disconnect(node, connection) {
                    tenant.pending.push_back(Queued::Disconnected(node));
                }
                tenant.pending.push_back(Queued::Disconnect(connection));
                self.schedule(id);
            }
            Incoming::Request {
                id: request,
                request: Request::NetworkStatus(progress),
            } => {
                tenant.nodes.report(connection, progress);
                self.outbox.push_back(Output::Send {
                    connection,
                    message: Message::Reply {
                        id: request,
                        result: Ok(crate::Reply::Done),
                    },
                });
                if tenant.nodes.ready() {
                    self.schedule(id);
                }
            }
            Incoming::Request {
                request: Request::Unsubscribe { subscription },
                ..
            } if tenant.nodes.stop(connection, subscription) => {
                self.outbox.push_back(Output::Send {
                    connection,
                    message: Message::End { id: subscription },
                });
                if tenant.nodes.ready() {
                    self.schedule(id);
                }
            }
            Incoming::Disconnect => {
                if tenant.pending.is_empty() {
                    tenant.disconnect(connection);
                    self.schedule(id);
                } else {
                    tenant.pending.push_back(Queued::Disconnect(connection));
                }
            }
            Incoming::Request {
                id: request_id,
                request,
            } => {
                tenant.pending.push_back(Queued::Request(Command {
                    connection,
                    id: request_id,
                    request,
                }));
                if tenant.pending.len() == 1 && self.writer.ready(&id).is_some() {
                    self.scheduler.ready(id);
                }
            }
        }
    }

    fn schedule(&mut self, id: TenantId) {
        let tenant = &self.tenants[&id];
        let engine = self.writer.ready(&id);
        if engine.is_some() && (!tenant.pending.is_empty() || tenant.nodes.ready()) {
            self.scheduler.ready(id);
        } else {
            let expiry = tenant.expiries.first().map(|&(at, _)| at);
            let deadline = expiry
                .into_iter()
                .chain(engine.and_then(Engine::next_wakeup))
                .min();
            self.scheduler.arm(id, deadline);
        }
    }

    fn expire(&mut self, id: TenantId, now: i64) {
        let tenant = self.tenants.get_mut(&id).unwrap();
        while let Some(&(at, connection)) = tenant.expiries.first()
            && at <= now
        {
            tenant.terminate(connection, &mut self.outbox);
        }
    }

    pub fn run_ready(&mut self, now: i64, host: &impl Host) -> Result<bool> {
        let Some(id) = self.scheduler.pop(now) else {
            return Ok(false);
        };
        self.expire(id, now);
        if self.writer.ready(&id).is_some() {
            let tenant = self.tenants.get_mut(&id).unwrap();
            let result = self.writer.run(
                id,
                |engine| {
                    engine.wake_with_releases(now, tenant.nodes.take_releases())?;
                    dispatch::batch(id, tenant, engine, now, self.requests_per_turn.get(), host)
                },
                |proposal| host.sign(id, proposal),
            )?;
            if let Some(replies) = result {
                self.deliver(id, replies);
            }
        }
        self.schedule(id);
        Ok(true)
    }

    /// Publish all available completions before admitting more work. Each
    /// tenant can contribute at most one block until we run it again.
    pub fn try_accept(&mut self, now: i64, host: &impl Host) -> Result<bool> {
        let mut published = false;
        while let Some(done) = self.writer.try_accept()? {
            self.publish(done, now, host)?;
            published = true;
        }
        Ok(published)
    }

    fn publish(&mut self, mut done: Committed<Batch>, now: i64, host: &impl Host) -> Result<()> {
        let id = done.tenant;
        self.expire(id, now);
        // Fresh sign-ins become visible only after successful publication.
        let tenant = self.tenants.get_mut(&id).unwrap();
        let engine = self.writer.ready(&id).unwrap();
        tenant.log_size += done.record_bytes;
        let delta = tenant.forest.apply(engine, &done.changes)?;
        host.published(id, engine, &done.changes)?;
        if let Some(backup) = &mut self.backup
            && done.changes.contains_key(&engine::series::SYSTEM_CONFIG)
        {
            backup.refresh(id, engine, host);
        }
        // Eviction ends the member connection even when it has no projection
        // stream. The eviction itself already wrote the offline observation.
        if let Some(changed) = done.changes.get(&engine::series::NODE) {
            for &node in changed.keys() {
                if let Some(&connection) = tenant.nodes.members.get(&node)
                    && !tenant.forest.is_member(node)
                {
                    if let Some(&id) = tenant.nodes.control.get(&connection) {
                        self.outbox.push_back(Output::Send {
                            connection,
                            message: Message::Reply {
                                id,
                                result: Ok(crate::Reply::Evicted),
                            },
                        });
                    }
                    tenant.nodes.disconnect(node, connection);
                    tenant.terminate(connection, &mut self.outbox);
                }
            }
        }
        if done.changes.contains_key(&engine::series::NIX_STORE_RESET) {
            let resets = tenant.forest.member_resets();
            for (&connection, &id) in &tenant.nodes.control {
                self.outbox.push_back(Output::Send {
                    connection,
                    message: Message::Reply {
                        id,
                        result: Ok(crate::Reply::Resets(resets.clone())),
                    },
                });
            }
        }
        tenant.nodes.publish(
            &tenant.forest,
            &delta,
            engine,
            done.block.block_seq.0,
            &mut self.outbox,
        );
        for (connection, message) in &mut done.replies {
            // An invite has no viewer session. Its receipt is restricted
            // to the single newly created node, even in a mixed batch.
            if let Message::Reply {
                result: Ok(reply), ..
            } = message
                && let crate::Reply::NodeSubmitted(mutations) = reply
            {
                let frame = tenant
                    .forest
                    .enrollment_receipt(engine.head().unwrap(), mutations[0].entity_id);
                *reply = crate::Reply::Written {
                    seq: done.block.block_seq.0,
                    mutations: std::mem::take(mutations),
                    frame: Some(frame.into()),
                };
                continue;
            }
            if let Message::Reply {
                result:
                    Ok(crate::Reply::Written {
                        frame, mutations, ..
                    }),
                ..
            } = message
                && let Some(Some(session)) = tenant.connections.get(connection)
            {
                match tenant.forest.scope(engine, *session, now) {
                    Ok(scope) => {
                        *frame = Some(
                            tenant
                                .forest
                                .receipt(engine.head().unwrap(), &delta, &scope, mutations)
                                .into(),
                        )
                    }
                    Err(Error::Denied) => {} // The operation revoked its own session.
                    Err(error) => return Err(error),
                }
            }
            if let Message::Reply {
                result: Ok(crate::Reply::Authenticated(session)),
                ..
            } = message
                && let Some(binding) = tenant.connections.get_mut(connection)
            {
                *binding = Some(*session);
                tenant.expiries.insert((session.expires_at, *connection));
            }
        }
        self.deliver(id, done.replies);
        let tenant = self.tenants.get_mut(&id).unwrap();
        if Engine::sessions_changed(&done.changes) {
            let engine = self.writer.ready(&id).unwrap();
            let mut revoked = Vec::new();
            for &(_, connection) in &tenant.expiries {
                let session = tenant.connections[&connection].unwrap();
                match engine.session_expiry(session.caller, now) {
                    Ok(_) => {}
                    Err(Error::Denied) => revoked.push(connection),
                    Err(error) => return Err(error),
                }
            }
            for connection in revoked {
                tenant.terminate(connection, &mut self.outbox);
            }
        }
        tenant
            .subscriptions
            .publish(&done.block, &done.changes, &mut self.outbox);
        let engine = self.writer.ready(&id).unwrap();
        let secrets = done
            .changes
            .contains_key(&engine::series::ROOT_KEY)
            .then(|| crate::root::status(engine, host, id))
            .transpose()?;
        tenant.publish_state(engine, now, &delta, secrets, &mut self.outbox)?;
        self.schedule(id);
        Ok(())
    }

    fn deliver(&mut self, id: TenantId, replies: Batch) {
        let tenant = &self.tenants[&id];
        for (connection, message) in replies {
            if tenant.connections.contains_key(&connection) {
                self.outbox.push_back(Output::Send {
                    connection,
                    message,
                });
            }
        }
    }

    /// Absolute Unix milliseconds. Run ready work before waiting on a deadline.
    pub fn next_wakeup(&self) -> Option<i64> {
        self.scheduler.next_wakeup()
    }

    /// Stop scheduling. Finish only blocks already submitted to the appender.
    pub fn shutdown(mut self) -> Result<()> {
        while self.writer.wait()?.is_some() {}
        for id in self.tenants.keys() {
            self.writer.detach(id).close()?;
        }
        Ok(())
    }

    /// Drive a finite workload to completion in deterministic tests.
    pub fn drain(mut self, host: &impl Host) -> Result<VecDeque<Output>> {
        loop {
            while self.run_ready(host.now(), host)? {}
            let Some(done) = self.writer.wait()? else {
                break;
            };
            self.publish(done, host.now(), host)?;
        }
        for id in self.tenants.keys() {
            self.writer.detach(id).close()?;
        }
        Ok(self.outbox)
    }
}

pub(super) struct EngineThread<H> {
    runtime: EngineRuntime,
    host: H,
    inbox: Receiver<Input>,
    router: OutboundRouter,
    progress: Option<crate::settings::Progress>,
}

impl<H: Host + Send + 'static> EngineThread<H> {
    pub(super) fn start(
        appender: Appender,
        tenants: Vec<TenantConfig>,
        limit: NonZeroUsize,
        host: H,
        router: OutboundRouter,
        backup: Option<tokio::sync::watch::Sender<crate::backup::Config>>,
        mut progress: Option<crate::settings::Progress>,
    ) -> Result<(EngineSender, thread::JoinHandle<Result<()>>)> {
        let (tx, inbox) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut runtime = EngineRuntime::new(appender, limit);
            for tenant in tenants {
                if !host.managed(tenant.id) {
                    runtime.backup = backup.clone().map(crate::settings::Backup::new);
                }
                if let Err(error) = runtime.attach(tenant, host.now(), &host) {
                    ready.send(Err(error)).unwrap();
                    return Ok(());
                }
            }
            if let Some(p) = &mut progress {
                runtime.tenants.get_mut(&p.tenant).unwrap().backup_status = Some(p.read());
            }
            ready.send(Ok(())).unwrap();
            Self {
                runtime,
                host,
                inbox,
                router,
                progress,
            }
            .run()
        });
        if let Err(error) = started.recv().unwrap() {
            worker.join().unwrap()?;
            return Err(error);
        }
        Ok((
            EngineSender {
                inbox: tx,
                owner: worker.thread().clone(),
            },
            worker,
        ))
    }

    fn flush(&mut self) -> Result<()> {
        for output in self.runtime.outbox.drain(..) {
            self.router.send(output)?;
        }
        Ok(())
    }

    fn run(mut self) -> Result<()> {
        loop {
            if self.router.stopping.load(Ordering::Acquire) {
                return self.runtime.shutdown();
            }
            if self.runtime.try_accept(self.host.now(), &self.host)? {
                self.flush()?;
            }
            if let Some(p) = &mut self.progress
                && p.updates.has_changed().unwrap_or(false)
            {
                let tenant = self.runtime.tenants.get_mut(&p.tenant).unwrap();
                tenant.publish_backup(p.read(), &mut self.runtime.outbox);
            }
            let mut active = false;
            for _ in 0..self.runtime.requests_per_turn.get() {
                match self.inbox.try_recv() {
                    Ok(input) => {
                        self.runtime.receive(input);
                        active = true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => return self.runtime.shutdown(),
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            // A network acknowledgement or stream stop can produce output
            // even when every tenant is waiting for its appender.
            if !self.runtime.outbox.is_empty() {
                self.flush()?;
            }
            if self.runtime.run_ready(self.host.now(), &self.host)? {
                self.flush()?;
                active = true;
            }
            if active {
                continue;
            }
            // Both senders enqueue before unparking. Recheck all sources
            // after a wakeup since several sends can share one wake token.
            match self.runtime.next_wakeup() {
                Some(at) => {
                    let wait = (at - self.host.now()).max(0) as u64;
                    thread::park_timeout(Duration::from_millis(wait));
                }
                None => thread::park(),
            }
        }
    }
}
