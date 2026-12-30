use crate::limiter::{Principal, Traffic};
use crate::{
    ConnectionId, Identity, Incoming, Input, Message, Output, Request, RequestId, dispatch,
    node_subscription::{CheckCursor, Read},
    router::{EngineMessage, EngineSender, OutboundRouter},
    scheduler::Scheduler,
    secrets::Purpose,
    subscriptions::Subscriptions,
};
use blocklog::{Appender, TenantId};
use datamodel::{
    block::Block,
    entities::core::{ControlWrite, NonEmptyBytes},
    protocols::{ControlSubmission, SubscriptionMode},
};
use engine::{
    Caller, Committed, Committer, Engine, Error, Proposal, Result, control::ControlInput,
};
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
    fn signing_origin(&self, _tenant: TenantId) -> Option<(&str, &str)> {
        None
    }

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
    /// Optional durability gate for a previously caught up, provisioned peer.
    fn replication(&self, _tenant: TenantId) -> Option<engine::replica::Replication> {
        None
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
    fn sign(&self, tenant: TenantId, proposal: &Proposal) -> io::Result<NonEmptyBytes>;
    fn verify(&self, tenant: &TenantId, block: &Block) -> Result<()>;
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
    pub charge: Option<crate::Charge>,
}

#[derive(Debug, Default)]
pub(super) struct Tenant {
    pub challenges: HashMap<ConnectionId, (Caller, i64, [u8; 16])>,
    pub connections: HashMap<ConnectionId, Option<Identity>>,
    pub expiries: BTreeSet<(i64, ConnectionId)>,
    pub subscriptions: Subscriptions,
    pub forest: projection::Forest,
    pub nodes: crate::members::Nodes,
    pub acquisitions: crate::secrets::Acquisitions,
    pub local: crate::secrets::LocalCustodian,
    pub keys: crate::secrets::Reconciler,
    /// Of the open block. They leave when it is published.
    pub answers: VecDeque<crate::secrets::Answer>,
    control_reply: Option<tokio::sync::oneshot::Sender<Result<()>>>,
    pub log_size: u64,
    pub backup_status: Option<datamodel::wire::BackupStatus>,
    pub pending: VecDeque<Queued>,
    pub limiter: crate::limiter::RequestLimiter,
}

#[derive(Debug)]
pub(super) enum Queued {
    Request(Command),
    Connected(u64, Option<std::net::IpAddr>),
    Disconnected(u64),
    Disconnect(ConnectionId),
    /// The answer to a standby whose cursor is not a block of the log.
    Rebase(
        ConnectionId,
        RequestId,
        Option<datamodel::wire::CheckpointPin>,
    ),
}
impl Tenant {
    pub(super) fn disconnect(&mut self, id: ConnectionId) {
        self.challenges.remove(&id);
        self.acquisitions.disconnect(id);
        // A peer disconnect can cross an engine-initiated close.
        if let Some(Some(identity)) = self.connections.remove(&id) {
            self.expiries.remove(&(identity.expires_at, id));
            self.subscriptions.remove_all(id, |_| {});
        }
    }

    /// A member came or left, or has a place for a request again.
    pub(super) fn wake(&mut self) {
        self.local.wake();
        self.keys.wake();
    }

    pub(super) fn answered(&mut self, member: ConnectionId, purpose: Purpose) {
        self.acquisitions.requests.close(member, purpose);
        self.wake();
    }

    fn reconfigure(&mut self, node: u64, mode: SubscriptionMode, outbox: &mut VecDeque<Output>) {
        if let Some(stream) = self.nodes.streams.get(&node)
            && stream.mode != mode
        {
            self.close_member(node, stream.connection, outbox);
        }
    }

    fn close_member(&mut self, node: u64, connection: ConnectionId, outbox: &mut VecDeque<Output>) {
        if self.nodes.disconnect(node, connection) {
            self.pending.push_back(Queued::Disconnected(node));
            self.terminate(connection, outbox);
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
    reader: blocklog::Reader,
    reads: VecDeque<Read>,
    cursors: VecDeque<CheckCursor>,
    writer: Committer<Batch>,
    tenants: HashMap<TenantId, Tenant>,
    scheduler: Scheduler,
    requests_per_turn: NonZeroUsize,
    // The time of the turn, for what is admitted on receipt.
    now: i64,
    pub outbox: VecDeque<Output>,
    asks: VecDeque<crate::secrets::Ask>,
    answers: VecDeque<crate::secrets::Answer>,
}

impl EngineRuntime {
    pub fn new(appender: Appender, requests_per_turn: NonZeroUsize) -> Self {
        Self {
            reader: appender.reader.clone(),
            reads: VecDeque::new(),
            cursors: VecDeque::new(),
            writer: Committer::new(appender),
            backup: None,
            tenants: HashMap::new(),
            scheduler: Scheduler::default(),
            requests_per_turn,
            now: 0,
            outbox: VecDeque::new(),
            asks: VecDeque::new(),
            answers: VecDeque::new(),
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
        if let Some(route) = host.replication(id) {
            self.writer.require_replica(id, route)?;
        }
        let mut tenant = Tenant {
            log_size: self.writer.log_size(&id),
            ..Tenant::default()
        };
        tenant.nodes.primary = primary.node;
        let result = self.writer.run(
            id,
            |engine| {
                tenant.forest = projection::Forest::build(engine)?;
                tenant.nodes.decisions =
                    crate::decisions::Decisions::load(engine, &self.reader, id)?;
                tenant.nodes.refresh(engine);
                log_checkpoint(&tenant.nodes.decisions, engine);
                tenant.nodes.seq = engine.head().map_or(0, |h| h.block_seq.0);
                if let Some(backup) = &mut self.backup {
                    backup.refresh(id, engine, host);
                }
                engine.start_primary(primary.node, primary.epoch, now)?;
                if host.vault(id).and_then(|vault| vault.current()).is_some() {
                    engine.set_secrets_unlocked(now, true)?;
                    if let Ok(vault) = crate::secrets::node_keys(host, id) {
                        tenant.local.resume(engine, &vault)?;
                        tenant.keys.resume(engine)?;
                    }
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

    /// Apply a signed decision between ordinary turns. The caller signs it
    /// again on the new head if another decision won.
    pub fn apply_control(
        &mut self,
        id: TenantId,
        submission: ControlSubmission,
        host: &impl Host,
    ) -> Result<()> {
        if !self
            .tenants
            .get(&id)
            .ok_or(Error::Unavailable)?
            .pending
            .is_empty()
            || self.writer.ready(&id).is_none()
        {
            return Err(Error::Busy);
        }
        self.writer.run(
            id,
            |engine| {
                let ControlSubmission {
                    control_seq,
                    write,
                    nodes,
                } = submission;
                let input = ControlInput {
                    nodes,
                    leader: None,
                };
                engine.apply_control(host.now(), control_seq.0, write, input)?;
                Ok(Batch::new())
            },
            |proposal| host.sign(id, proposal),
        )?;
        self.schedule(id);
        Ok(())
    }

    /// After routing has stopped, drain accepted turns before fencing this
    /// writer. A late replay completion cannot restart the retired tenant.
    pub fn retire(
        &mut self,
        id: TenantId,
        control_seq: u32,
        write: &ControlWrite,
    ) -> Result<Engine> {
        if !self
            .tenants
            .get(&id)
            .ok_or(Error::Unavailable)?
            .pending
            .is_empty()
        {
            return Err(Error::Busy);
        }
        let engine = self.writer.retire(id, control_seq, write)?;
        self.scheduler.cancel(id);
        self.reads.retain(|read| read.tenant != id);
        self.cursors.retain(|check| check.tenant != id);
        let tenant = self.tenants.remove(&id).unwrap();
        self.outbox.extend(
            tenant
                .connections
                .into_keys()
                .map(|connection| Output::Close { connection }),
        );
        Ok(engine)
    }

    pub fn receive(&mut self, input: Input) {
        let Input {
            tenant: id,
            connection,
            message,
            charge,
        } = input;
        let now = self.now;
        let Some(tenant) = self.tenants.get_mut(&id) else {
            if matches!(
                message,
                Incoming::Register | Incoming::MemberAuthenticated { .. }
            ) {
                self.outbox.push_back(Output::Close { connection });
            }
            return;
        };
        let message = match message {
            Incoming::Request {
                id: request,
                request: Request::MemberSubscribe(hello),
            } if hello
                .full_through
                .as_ref()
                .is_some_and(|c| c.block_seq > 0 && c.block_seq <= tenant.nodes.seq)
                && tenant
                    .nodes
                    .sessions
                    .get(&connection)
                    .is_some_and(|node| tenant.nodes.standbys.contains(node)) =>
            {
                self.cursors.push_back(CheckCursor {
                    tenant: id,
                    connection,
                    id: request,
                    hello,
                });
                return;
            }
            Incoming::CheckedHello {
                id: request,
                hello,
                matched,
            } => {
                let Some(&node) = tenant.nodes.sessions.get(&connection) else {
                    return;
                };
                match matched {
                    Ok(true) => Incoming::Request {
                        id: request,
                        request: Request::MemberSubscribe(hello),
                    },
                    Ok(false) => {
                        tenant.pending.push_back(Queued::Rebase(
                            connection,
                            request,
                            hello.checkpoint,
                        ));
                        self.schedule(id);
                        return;
                    }
                    Err(_) => {
                        tenant.close_member(node, connection, &mut self.outbox);
                        self.schedule(id);
                        return;
                    }
                }
            }
            message => message,
        };
        match message {
            Incoming::CheckedHello { .. } => unreachable!(),
            Incoming::Register => {
                tenant.connections.insert(connection, None);
            }
            Incoming::MemberAuthenticated { node } => {
                // A committed eviction may have raced transport authentication.
                let principal = Principal::Member(node, Traffic::Connections);
                if (!tenant.forest.is_member(node) && !tenant.nodes.participants.contains(&node))
                    || charge
                        .is_some_and(|c| !tenant.limiter.admit(c.limits(), principal, None, now))
                {
                    self.outbox.push_back(Output::Close { connection });
                    return;
                }
                tenant.connections.insert(connection, None);
                tenant.nodes.sessions.insert(connection, node);
            }
            Incoming::NodeConnected { node, source } => {
                if tenant.nodes.sessions.get(&connection) != Some(&node) {
                    return;
                }
                if let Some(&old) = tenant.nodes.members.get(&node) {
                    tenant.terminate(old, &mut self.outbox);
                }
                tenant.nodes.connect(node, connection);
                tenant.pending.push_back(Queued::Connected(node, source));
                self.schedule(id);
            }
            Incoming::Transferred {
                node,
                key,
                transfer,
            } => {
                if tenant.nodes.members.get(&node) == Some(&connection) {
                    tenant.local.transferred(node, key, transfer);
                    tenant.answered(connection, Purpose::Transfer(key));
                    self.schedule(id);
                }
            }
            Incoming::Rewrapped {
                node,
                key,
                exchange,
                write,
            } => {
                if tenant.nodes.members.get(&node) == Some(&connection) {
                    tenant.keys.rewrapped(node, key, exchange, write);
                    tenant.answered(connection, Purpose::Copy(key));
                    self.schedule(id);
                }
            }
            Incoming::Declined { node, purpose } => {
                if tenant.nodes.members.get(&node) == Some(&connection) {
                    tenant.answered(connection, purpose);
                    self.schedule(id);
                }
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
            Incoming::Drained(_) | Incoming::Replay(_) => {
                // A late batch or credit belongs only to that exact connection.
                let Some(stream) = tenant.nodes.stream(connection) else {
                    return;
                };
                match message {
                    Incoming::Drained(bytes) => stream.drained(bytes),
                    Incoming::Replay(Ok(batch)) => stream.received(batch, &mut self.outbox),
                    Incoming::Replay(Err(_)) => {
                        let node = tenant.nodes.sessions[&connection];
                        tenant.close_member(node, connection, &mut self.outbox);
                        self.schedule(id);
                        return;
                    }
                    _ => unreachable!(),
                }
                self.reads.extend(tenant.nodes.advance(
                    id,
                    &tenant.forest,
                    connection,
                    &mut self.outbox,
                ));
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
                    charge,
                }));
                if tenant.pending.len() == 1 && self.writer.ready(&id).is_some() {
                    self.scheduler.ready(id);
                }
            }
        }
    }

    fn schedule(&mut self, id: TenantId) {
        let tenant = self.tenants.get_mut(&id).unwrap();
        let engine = self.writer.ready(&id);
        if engine.is_some()
            && (!tenant.pending.is_empty()
                || tenant.nodes.ready()
                || tenant.local.ready(self.now)
                || tenant.keys.ready(self.now))
        {
            self.scheduler.ready(id);
        } else {
            let expiry = tenant.expiries.first().map(|&(at, _)| at);
            let deadline = expiry
                .into_iter()
                .chain(tenant.acquisitions.deadline())
                .chain(tenant.local.deadline())
                .chain(tenant.keys.deadline())
                .chain(engine.and_then(Engine::next_wakeup))
                .min();
            self.scheduler.arm(id, deadline);
        }
    }

    fn expire(&mut self, id: TenantId, now: i64) {
        let tenant = self.tenants.get_mut(&id).unwrap();
        if tenant.acquisitions.requests.expire(now) {
            tenant.wake();
        }
        for (connection, id) in tenant.acquisitions.expire(now) {
            self.outbox.push_back(Output::Send {
                connection,
                message: Message::Reply {
                    id,
                    result: Ok(crate::secrets::RETRY_CUSTODY),
                },
            });
        }
        while let Some(&(at, connection)) = tenant.expiries.first()
            && at <= now
        {
            tenant.terminate(connection, &mut self.outbox);
        }
    }

    pub fn run_ready(&mut self, now: i64, host: &impl Host) -> Result<bool> {
        self.now = now;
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
                    let context = dispatch::Context {
                        tenant: id,
                        now,
                        host,
                    };
                    if tenant.local.ready(now) {
                        tenant.local.run(
                            engine,
                            &context,
                            &mut tenant.acquisitions,
                            &tenant.nodes.members,
                            &mut self.asks,
                        )?;
                        return Ok(Batch::new());
                    }
                    if tenant.keys.ready(now) {
                        tenant.keys.run(
                            engine,
                            &context,
                            &tenant.nodes.members,
                            &mut tenant.acquisitions.requests,
                            &mut self.asks,
                            &mut tenant.answers,
                        )?;
                        return Ok(Batch::new());
                    }
                    dispatch::batch(id, tenant, engine, now, self.requests_per_turn.get(), host)
                },
                |proposal| host.sign(id, proposal),
            )?;
            if let Some(replies) = result {
                // A turn with no block has nothing to wait for.
                self.answers.append(&mut tenant.answers);
                self.deliver(id, replies);
            }
        }
        self.schedule(id);
        Ok(true)
    }

    /// Publish all available completions before admitting more work. Each
    /// tenant can contribute at most one block until we run it again.
    pub fn try_accept(&mut self, now: i64, host: &impl Host) -> Result<bool> {
        self.now = now;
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
        let decided = done.changes.contains_key(&engine::series::CONTROL_WRITE);
        let keys_changed = decided || done.changes.contains_key(&engine::series::GUARD_KEY);
        self.answers.append(&mut tenant.answers);
        host.published(id, engine, &done.changes)?;
        let vault = crate::secrets::node_keys(host, id);
        if let Ok(node_keys) = &vault {
            tenant.local.published(engine, node_keys, &done.changes)?;
        }
        tenant.keys.published(engine, &done.changes)?;
        if decided && let Ok(node_keys) = &vault {
            crate::secrets::withdraw(engine, node_keys)?;
        }
        if let Some(pairs) = done.changes.get(&engine::series::CUSTODIAN_PAIR)
            && let Ok(node_keys) = vault
        {
            for (&pair, change) in pairs {
                if change.deleted
                    && let Some(version) = change.previous
                    && let Some(old) = engine
                        .version::<datamodel::entities::core::CustodianPair>(pair, version)?
                        .and_then(|r| r.value)
                {
                    node_keys.retire(old.leader_point)?;
                    node_keys.retire(old.custodian_point)?;
                }
            }
        }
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
                    if let Some(stream) = tenant.nodes.streams.get(&node) {
                        let id = stream.request;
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
        // A decision changes who is a standby and who holds an entitlement.
        // Recheck every member before publishing anything from this block.
        if decided {
            tenant.nodes.decisions.push(engine);
            log_checkpoint(&tenant.nodes.decisions, engine);
        }
        if decided || done.changes.contains_key(&engine::series::NODE) {
            tenant.nodes.refresh(engine);
            for (&node, &connection) in &tenant.nodes.members.clone() {
                if engine::hosting::standalone(node) && !tenant.nodes.participants.contains(&node)
                    || decided
                        && tenant.nodes.streams.get(&node).is_some_and(|s| {
                            s.delegated
                                || s.mode == SubscriptionMode::Projection
                                    && !engine
                                        .control()
                                        .unwrap()
                                        .state
                                        .verification
                                        .value
                                        .leader_projections
                        })
                {
                    tenant.close_member(node, connection, &mut self.outbox);
                } else if tenant.nodes.streams.contains_key(&node) {
                    match tenant.nodes.mode(engine, node) {
                        Ok(mode) => tenant.reconfigure(node, mode, &mut self.outbox),
                        Err(engine::Error::Denied) => {
                            tenant.close_member(node, connection, &mut self.outbox)
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
        if done
            .changes
            .contains_key(&engine::series::NIX_STORE_GENERATION)
        {
            let resets = tenant.forest.member_resets();
            for (&node, stream) in &tenant.nodes.streams {
                if engine::hosting::standalone(node) {
                    continue;
                }
                let (connection, id) = (stream.connection, stream.request);
                self.outbox.push_back(Output::Send {
                    connection,
                    message: Message::Reply {
                        id,
                        result: Ok(crate::Reply::Resets(resets.clone())),
                    },
                });
            }
        }
        let slow = tenant.nodes.publish(
            &tenant.forest,
            &delta,
            engine,
            &done.block,
            done.record_bytes,
            &mut self.outbox,
        )?;
        for (node, connection) in slow {
            tenant.close_member(node, connection, &mut self.outbox);
        }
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
                result: Ok(reply), ..
            } = message
                && let crate::Reply::Written {
                    frame, mutations, ..
                } = reply
                && let Some(Some(session)) = tenant.connections.get(connection)
            {
                // A self-revoked caller has no projection. Flush the block
                // metadata alone before closing this tunnel.
                if let [change] = mutations.as_slice()
                    && match session.caller {
                        Caller::UserSession(id) => {
                            (change.entity_type, change.entity_id)
                                == (engine::series::USER_SESSION, id)
                        }
                        Caller::AgentSession(id) => {
                            (change.entity_type, change.entity_id)
                                == (engine::series::AGENT_SESSION, id)
                        }
                        _ => false,
                    }
                {
                    *reply = crate::Reply::SelfRevoked(Box::new(datamodel::wire::BlockFrame {
                        block: engine.head().unwrap().clone(),
                        core: None,
                        reported: None,
                        log_size_bytes: 0,
                    }));
                    continue;
                }
                match tenant.forest.scope(engine, *session, now) {
                    Ok(scope) => {
                        *frame = Some(
                            tenant
                                .forest
                                .receipt(engine.head().unwrap(), &delta, &scope, mutations)
                                .into(),
                        )
                    }
                    Err(Error::Denied) => {} // No further projection after closing a read session.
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
        let secrets = (keys_changed || delta.rescope)
            .then(|| crate::root::status(engine, host, id))
            .transpose()?;
        tenant.publish_state(engine, now, &delta, secrets, keys_changed, &mut self.outbox)?;
        if let Some(reply) = tenant.control_reply.take() {
            let _ = reply.send(Ok(()));
        }
        self.schedule(id);
        Ok(())
    }

    fn deliver(&mut self, id: TenantId, replies: Batch) {
        let tenant = self.tenants.get_mut(&id).unwrap();
        let mut starts = vec![];
        for (connection, message) in replies {
            if tenant.connections.contains_key(&connection) {
                if matches!(
                    message,
                    Message::Reply {
                        result: Ok(crate::Reply::Welcome(_)),
                        ..
                    }
                ) {
                    starts.push(connection)
                }
                self.outbox.push_back(Output::Send {
                    connection,
                    message,
                });
            }
        }
        for connection in starts {
            self.reads.extend(tenant.nodes.advance(
                id,
                &tenant.forest,
                connection,
                &mut self.outbox,
            ));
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

fn log_checkpoint(decisions: &crate::decisions::Decisions, engine: &Engine) {
    let pin = decisions.pin(engine);
    log::info!(target: "opendeploy",
        "control checkpoint {}:{}",
        pin.control_seq.0,
        hex::encode(pin.digest)
    );
}

pub(super) struct EngineThread<H> {
    runtime: EngineRuntime,
    host: H,
    inbox: Receiver<EngineMessage>,
    router: OutboundRouter,
    sender: EngineSender,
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
        let inbox_tx = tx.clone();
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
                sender: EngineSender {
                    inbox: inbox_tx,
                    owner: thread::current(),
                },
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
        for check in self.runtime.cursors.drain(..) {
            self.router
                .replay
                .check(check, self.runtime.reader.clone(), self.sender.clone());
        }
        for read in self.runtime.reads.drain(..) {
            self.router
                .replay
                .start(read, self.runtime.reader.clone(), self.sender.clone());
        }
        for output in self.runtime.outbox.drain(..) {
            self.router.send(output)?;
        }
        for ask in self.runtime.asks.drain(..) {
            self.router.ask(ask)?;
        }
        for answer in self.runtime.answers.drain(..) {
            self.router.answer(answer)?;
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
                        match input {
                            EngineMessage::Input(input) => self.runtime.receive(input),
                            EngineMessage::Control {
                                tenant,
                                submission,
                                reply,
                            } => {
                                match self.runtime.apply_control(tenant, *submission, &self.host) {
                                    Ok(()) => {
                                        self.runtime
                                            .tenants
                                            .get_mut(&tenant)
                                            .unwrap()
                                            .control_reply = Some(reply)
                                    }
                                    Err(e) => {
                                        let _ = reply.send(Err(e));
                                    }
                                }
                            }
                            EngineMessage::Retire {
                                tenant,
                                control_seq,
                                write,
                                reply,
                            } => {
                                let result = self.runtime.retire(tenant, control_seq, &write);
                                if result.is_ok()
                                    && self.progress.as_ref().is_some_and(|p| p.tenant == tenant)
                                {
                                    self.progress = None;
                                }
                                let _ = reply.send(result);
                            }
                        }
                        active = true;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => return self.runtime.shutdown(),
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
            // A network acknowledgement or stream stop can produce output
            // even when every tenant is waiting for its appender.
            if !self.runtime.outbox.is_empty()
                || !self.runtime.reads.is_empty()
                || !self.runtime.cursors.is_empty()
            {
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

#[test]
fn mode_change_reconnects_before_publication_and_rejects_stale_completions() {
    use crate::node_subscription::Subscription;
    use SubscriptionMode::*;
    let mut tenant = Tenant::default();
    let mut output = VecDeque::new();
    let old = ConnectionId {
        application: 2,
        id: 3,
    };
    tenant.nodes.seq = 9;
    tenant.nodes.connect(4, old);
    tenant
        .nodes
        .streams
        .insert(4, Subscription::new(old, RequestId(1), Entities, 0, 9));
    let read = tenant
        .nodes
        .advance([1; 32], &tenant.forest, old, &mut output)
        .unwrap();
    tenant.reconfigure(4, Entities, &mut output);
    assert!(output.is_empty());
    tenant.reconfigure(4, Projection, &mut output);
    assert!(matches!(output.pop_front(),Some(Output::Close{connection}) if connection==old));
    assert!(matches!(
        tenant.pending.pop_front(),
        Some(Queued::Disconnected(4))
    ));
    let new = ConnectionId { id: 4, ..old };
    tenant.nodes.connect(4, new);
    tenant
        .nodes
        .streams
        .insert(4, Subscription::new(new, RequestId(1), Projection, 9, 9));
    assert!(tenant.nodes.stream(read.connection).is_none());
    assert!(!tenant.nodes.disconnect(4, old));
    assert_eq!(tenant.nodes.stream(new).unwrap().mode, Projection);
    tenant.reconfigure(4, Entities, &mut output);
    assert!(matches!(output.pop_front(),Some(Output::Close{connection}) if connection==new));
}
