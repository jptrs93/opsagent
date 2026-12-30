//! Reconcile the material of the leader against the standby's own
//! authenticated log: the guard versions, the leader share of each live
//! pair and what the leader and the standbys hold of the leader scope. No
//! share of an entitled custodian is part of this exchange.
use auth::vault::{MachineKeys, NodeKeys, replication::Supplied, verify_control_key};
use datamodel::{
    block::AuthorKind,
    entities::core::*,
    operation_id::cluster,
    protocols::{
        KeyRequest as Request, KeyRequestMaterial as Item, ProposalHeader, ProposedWrite,
        messages::AcquirePrimaryMaterial as Message,
    },
};
use engine::{Engine, Error, Mutation, Result, replica::Standby};
use std::{
    fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn open_log(data: &Path) -> std::io::Result<(blocklog::Appender, std::thread::JoinHandle<()>)> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data)?;
    blocklog::Log::open(data, 128 << 20)?.start(4 << 20)
}

/// A self-hosted leader and its passive replica use the same files.
pub fn open_engine(data: &Path, id: [u8; 32]) -> Result<Engine> {
    let path = data.join(format!("{}.mat", hex::encode(id)));
    let page = matstate::PageSize::new(16384).unwrap();
    if path.try_exists()? {
        Ok(Engine::open(path, page)?)
    } else {
        Ok(Engine::create(path, page)?)
    }
}

/// The control position of an engine, with the principal that a node
/// states and the standby assignment of that principal.
fn authority(engine: &Engine, node: u64) -> Result<(&control::Verified, u32, u32)> {
    let position = engine.control().ok_or(Error::Denied)?;
    let principal = control::standbys(&position.state)
        .find(|p| engine.participant_route(p.id) == node)
        .ok_or(Error::Denied)?;
    let assignment =
        control::standby_assignment(&position.state, principal.id).ok_or(Error::Denied)?;
    Ok((position, principal.id, assignment.value.id))
}

fn leader_scope(engine: &Engine) -> Result<Vec<CustodialKey>> {
    let mut keys = engine.records::<CustodialKey>()?;
    keys.retain(|k| k.scope() == datamodel::custody::Scope::Leader);
    Ok(keys)
}

fn established(engine: &Engine, id: u64) -> Result<GuardKey> {
    engine
        .latest::<GuardKey>(id)?
        .and_then(|v| v.value)
        .filter(|key| key.commitment.is_some())
        .ok_or(Error::Denied)
}

/// The leader answers the request of a standby, under the control head in
/// effect and for the standby assignment that the request names.
pub fn supply(
    engine: &Engine,
    node_keys: &NodeKeys,
    node: u64,
    request: &Request,
) -> Result<Message> {
    engine.check_key_request(node, request)?;
    let (position, _, _) = authority(engine, node)?;
    let digest = request.digest(&position.cluster_id);
    let guard;
    let pair;
    let supplied = match &request.material {
        Item::GuardKeyId(id) => {
            guard = established(engine, *id)?;
            Supplied::Guard(&guard)
        }
        Item::CustodianPairId(id) => {
            pair = engine
                .latest::<CustodianPair>(*id)?
                .and_then(|v| v.value)
                .ok_or(Error::Denied)?;
            Supplied::Leader(&pair)
        }
        Item::LeaderScopeKey(wanted) => {
            let (key, point) = engine
                .leader_scope_points()?
                .into_iter()
                .find(|(key, _)| *key == wanted.key_id)
                .ok_or(Error::Denied)?;
            Supplied::LeaderScope(key, point)
        }
        Item::ScopeShare(_) => return Err(Error::Denied),
    };
    Ok(Message::Material(
        node_keys
            .transfer(
                request,
                &digest,
                control::leader(&position.state).id,
                supplied,
            )
            .ok_or(Error::Unavailable)?,
    ))
}

#[derive(Debug)]
pub struct Acquisition {
    pub request: Request,
    recipient: custody::Receiver,
}

#[derive(Debug)]
pub struct Inventory {
    machine_keys: Arc<MachineKeys>,
    directory: PathBuf,
    node_keys: Option<NodeKeys>,
}

impl Inventory {
    pub fn new(machine_keys: impl Into<Arc<MachineKeys>>, directory: PathBuf) -> Self {
        Self {
            machine_keys: machine_keys.into(),
            directory,
            node_keys: None,
        }
    }

    /// Check that the standby assignment still names this machine’s signing key.
    fn check<'a>(&self, standby: &'a Standby) -> Result<(&'a control::Verified, u32, u32)> {
        let (position, principal, assignment) = authority(standby.engine(), standby.node)?;
        let own = control::principal(&position.state, principal).ok_or(Error::Denied)?;
        if own.keys.signing_key != self.machine_keys.principal_key() {
            return Err(Error::Denied);
        }
        Ok((position, principal, assignment))
    }

    pub fn check_assignment(&self, standby: &Standby) -> Result<()> {
        self.check(standby).map(drop)
    }

    fn sign(&self, digest: &[u8; 32]) -> NonEmptyBytes {
        NonEmptyBytes(self.machine_keys.signer().sign(digest).as_ref().to_vec())
    }

    fn node_keys(&mut self, engine: &Engine) -> Result<&NodeKeys> {
        if self.node_keys.is_none() {
            let suite = engine
                .latest::<SystemConfig>(1)?
                .and_then(|v| v.value)
                .ok_or(Error::Unavailable)?
                .unredacted
                .custody_suite;
            let node_keys = NodeKeys::new(self.machine_keys.clone(), suite);
            node_keys.attach_store(&self.directory)?;
            self.node_keys = Some(node_keys);
        }
        Ok(self.node_keys.as_ref().unwrap())
    }

    /// Call again after each item is in the local store. The store is
    /// authoritative, so a lost transfer is asked for again.
    pub fn next(&mut self, standby: &Standby) -> Result<Option<Acquisition>> {
        let (position, principal, assignment) = self.check(standby)?;
        let engine = standby.engine();
        let node_keys = self.node_keys(engine)?;
        let mut guards = engine.records::<GuardKey>()?;
        guards.sort_by_key(|key| key.version);
        let pairs = engine.records::<CustodianPair>()?;
        let scope = engine.leader_scope_points()?;
        let material = guards
            .iter()
            .find(|key| key.commitment.is_some() && !node_keys.holds_guard(key))
            .map(|key| Item::GuardKeyId(key.id))
            .or_else(|| {
                pairs
                    .iter()
                    .find(|p| node_keys.share(p.leader_point).is_none())
                    .map(|p| Item::CustodianPairId(p.id))
            })
            .or_else(|| {
                scope
                    .iter()
                    .find(|(_, point)| node_keys.share(*point).is_none())
                    .map(|&(key_id, _)| {
                        Item::LeaderScopeKey(datamodel::protocols::LeaderScopeKey { key_id })
                    })
            });
        node_keys.sweep(
            &pairs
                .iter()
                .map(|p| p.leader_point)
                .chain(scope.iter().map(|(_, point)| *point))
                .collect(),
        )?;
        let Some(material) = material else {
            return Ok(None);
        };
        let recipient = custody::Receiver::new().ok_or(Error::Unavailable)?;
        let mut request = Request {
            control_head: position.control_head,
            principal_id: principal,
            material,
            standby_assignment_id: Some(assignment),
            recipient: recipient.destination.clone(),
            signature: [0; 64],
        };
        request.signature = self
            .machine_keys
            .signer()
            .sign(&request.digest(&standby.tenant))
            .as_ref()
            .try_into()
            .unwrap();
        Ok(Some(Acquisition { request, recipient }))
    }

    pub fn accept(
        &mut self,
        standby: &Standby,
        acquisition: Acquisition,
        reply: Message,
    ) -> Result<()> {
        let (position, _, _) = self.check(standby)?;
        let Acquisition { request, recipient } = acquisition;
        let Message::Material(transfer) = reply else {
            return Err(Error::Denied);
        };
        // A decision since the request names another leader or another
        // standby. The next request is signed under its head.
        if position.control_head != request.control_head {
            return Err(Error::Stale);
        }
        let leader = control::leader(&position.state);
        let signed = transfer.signature.is_some_and(|signature| {
            verify_control_key(&leader.keys.signing_key, &transfer.digest(), &signature)
        });
        if transfer.request_hash != request.digest(&standby.tenant)
            || transfer.sender != Some(leader.id)
            || !signed
        {
            return Err(Error::Denied);
        }
        let bytes = recipient.open(&transfer).ok_or(Error::Denied)?;
        let node_keys = self.node_keys.as_ref().ok_or(Error::Unavailable)?;
        let engine = standby.engine();
        let point = match &request.material {
            Item::GuardKeyId(id) => {
                let key = established(engine, *id)?;
                if !node_keys.keep_guard(&key, &bytes)? {
                    return Err(Error::Denied);
                }
                return Ok(());
            }
            Item::CustodianPairId(id) => {
                engine
                    .latest::<CustodianPair>(*id)?
                    .and_then(|v| v.value)
                    .ok_or(Error::Denied)?
                    .leader_point
            }
            Item::LeaderScopeKey(wanted) => {
                engine
                    .leader_scope_points()?
                    .into_iter()
                    .find(|(key, _)| *key == wanted.key_id)
                    .ok_or(Error::Denied)?
                    .1
            }
            Item::ScopeShare(_) => return Err(Error::Denied),
        };
        let share = custody::Share::restore(node_keys.suite, &bytes).ok_or(Error::Denied)?;
        if share.public() != point {
            return Err(Error::Denied);
        }
        node_keys.keep(share)?;
        Ok(())
    }

    fn write(
        &self,
        standby: &Standby,
        now: i64,
        operation: u32,
        mutation: Mutation,
    ) -> Result<ProposedWrite> {
        let mut w = ProposedWrite {
            signing_context_hint: None,
            header: ProposalHeader {
                author_kind: AuthorKind::ControlPrincipal,
                author: u64::from(self.check(standby)?.1),
                session: None,
                author_time: now,
                operation_id: operation,
                nonce: ProposedWrite::fresh_nonce(),
            },
            mutations: vec![mutation.into()],
            signature: None,
        };
        let mut proof = auth::authority::unsigned(w.header.author);
        let event = w.signing_event(None)?;
        let digest = proof.challenge(&standby.tenant, &event, None)?;
        proof.signature = self.sign(&digest).0;
        w.signature = Some(NonEmptyBytes(datamodel::Record::encoded(&proof)));
        Ok(w)
    }

    pub fn status(&self, standby: &Standby) -> Result<KeyMaterialStatus> {
        let engine = standby.engine();
        Ok(self
            .node_keys
            .as_ref()
            .ok_or(Error::Unavailable)?
            .inventory(
                &leader_scope(engine)?,
                &engine.records()?,
                &engine.records()?,
            ))
    }

    /// A stale request must wait for a later block on the member stream.
    pub async fn acquire(
        &mut self,
        client: &client::ClusterClient,
        standby: &Standby,
        acquisition: Acquisition,
    ) -> FollowResult<bool> {
        let mut exchange = client.acquire_primary_material(acquisition.request.clone())?;
        match exchange.next().await? {
            Message::Refused(f) if f.reason == datamodel::protocols::Reason::Stale => Ok(false),
            Message::Refused(f) => Err(client::Error::from(f).into()),
            reply => {
                self.accept(standby, acquisition, reply)?;
                Ok(true)
            }
        }
    }

    pub fn report(&self, standby: &Standby, now: i64) -> Result<Option<ProposedWrite>> {
        let (control, id, _) = self.check(standby)?;
        let engine = standby.engine();
        let material = self.status(standby)?;
        if engine.reported_material(standby.node)?.as_ref() == Some(&material) {
            return Ok(None);
        }
        let current = engine.principal_inventory(id)?;
        let entity = PrincipalInventory::from(LogicalPrincipalInventory {
            id: current.as_ref().map_or(0, |(r, _)| r.unredacted.id),
            principal_id: id,
            signing_key: ::control::principal(&control.state, id)
                .ok_or(Error::Denied)?
                .keys
                .signing_key
                .clone(),
            material,
        })
        .into();
        let mutation = match current {
            Some((_, v)) => Mutation::Update {
                entity,
                version: v + 1,
            },
            None => Mutation::Create(entity),
        };
        Ok(Some(self.write(
            standby,
            now,
            cluster::REPORT_INVENTORY,
            mutation,
        )?))
    }

    /// Check the incoming machine before the outgoing writer fences its epoch.
    pub fn check_promotion(
        &mut self,
        standby: &mut Standby,
        write: &ControlWrite,
        now: i64,
    ) -> Result<()> {
        if self.next(standby)?.is_some() {
            return Err(Error::Unavailable);
        }
        standby.check_promotion(write, now)
    }

    /// Readiness is checked against local files at the exact proposed
    /// handover boundary, independently of the last reported inventory.
    pub fn promote(
        mut self,
        standby: Standby,
        write: ControlWrite,
        now: i64,
    ) -> Result<(Engine, NodeKeys)> {
        if self.next(&standby)?.is_some() {
            return Err(Error::Unavailable);
        }
        let engine = standby.promote(write, now, |digest| self.sign(digest))?;
        Ok((engine, self.node_keys.unwrap()))
    }
}

/// A standby consumes one Full subscription. Its caller owns reconnection
/// and the authenticated transport. Disk catch-up runs on the blocking pool.
pub struct Follower {
    pub standby: Standby,
    pub inventory: Inventory,
    client: client::ClusterClient,
    stream: client::Exchange<client::msg::ClusterSubscribe>,
    live: bool,
}

impl std::fmt::Debug for Follower {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Follower")
            .field("through", &self.standby.durable)
            .field("live", &self.live)
            .finish()
    }
}
type FollowResult<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

impl Follower {
    /// `accepted` is the control position that the transport verified.
    pub async fn connect(
        client: &client::ClusterClient,
        accepted: &control::Verified,
        standby: Standby,
        inventory: Inventory,
        version: String,
    ) -> FollowResult<Self> {
        use client::{msg::ClusterSubscribe, payload::SubscriptionMode};
        let mut stream = client.subscribe(standby.hello(version))?;
        match stream.next().await? {
            ClusterSubscribe::Welcome(w) if w.mode == SubscriptionMode::Full => {}
            ClusterSubscribe::Refused(f) => return Err(client::Error::from(f).into()),
            ClusterSubscribe::Rebase(_) => {
                return Err("replica history needs a verified rebuild".into());
            }
            _ => return Err("standby needs an authorised full stream".into()),
        }
        let mut follower = Self {
            standby,
            inventory,
            client: client.clone(),
            stream,
            live: false,
        };
        while !follower.live {
            (follower, _) = follower.receive().await?;
        }
        // A recovered transport may have learnt a successor before the log.
        // Never release inventory or act as a standby on a shorter fork.
        let engine = follower.standby.engine();
        let mut position = accepted.clone();
        for write in engine.control_sequence(accepted.control_seq)? {
            position = control::accept(
                &position,
                position.control_seq + 1,
                &write.changes,
                &write.signatures,
                verify_control_key,
            )?;
        }
        if engine.control().map(|replicated| replicated.control_head) != Some(position.control_head)
        {
            return Err("replicated history conflicts with standby transport".into());
        }
        follower.reconcile().await
    }

    /// Synchronise the inventory after catch-up and after each block that
    /// changes a guard version, a key or a pair. The replicated report may
    /// advance the cursor further.
    pub async fn advance(self) -> FollowResult<Self> {
        let (follower, refresh) = self.receive().await?;
        if refresh {
            return follower.reconcile().await;
        }
        Ok(follower)
    }

    async fn receive(mut self) -> FollowResult<(Self, bool)> {
        use client::msg::ClusterSubscribe;
        let message = loop {
            match self.stream.next().await? {
                ClusterSubscribe::Resets(_) | ClusterSubscribe::Connectivity(_) => continue,
                m @ ClusterSubscribe::CaughtUp(_) if !self.live => {
                    self.live = true;
                    break m;
                }
                m @ ClusterSubscribe::Replay(_) if !self.live => break m,
                m @ ClusterSubscribe::Full(_) if self.live => break m,
                _ => return Err("full replication interrupted".into()),
            }
        };
        let refresh = match &message {
            ClusterSubscribe::CaughtUp(_) => true,
            ClusterSubscribe::Full(block) => {
                use engine::series::{CUSTODIAL_KEY, CUSTODIAN_PAIR, GUARD_KEY};
                let held = [GUARD_KEY, CUSTODIAL_KEY, CUSTODIAN_PAIR];
                block.writes.iter().any(|w| {
                    w.mutations
                        .iter()
                        .any(|m| held.contains(&m.header.entity_type))
                })
            }
            _ => false,
        };
        self.standby = tokio::task::spawn_blocking(move || {
            let mut standby = self.standby;
            standby.receive(message)?;
            Ok::<_, Error>(standby)
        })
        .await??;
        Ok((self, refresh))
    }

    /// Wait for each report to appear in the local history before asking
    /// for the next item.
    pub async fn reconcile(mut self) -> FollowResult<Self> {
        // A long catch-up can cross a checkpoint. Sign each request at
        // its own creation time, independently of the block being applied.
        let now = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64
        };
        loop {
            let (standby, inventory, next) = tokio::task::spawn_blocking(move || {
                let mut inventory = self.inventory;
                let next = inventory.next(&self.standby)?;
                Ok::<_, Error>((self.standby, inventory, next))
            })
            .await??;
            self.standby = standby;
            self.inventory = inventory;
            let Some(acquisition) = next else {
                let Some(report) = self.inventory.report(&self.standby, now())? else {
                    break;
                };
                let id = self.inventory.check(&self.standby)?.1;
                let version = report.mutations[0].header.version.max(1);
                self.client.report_inventory(report).await?;
                while self
                    .standby
                    .engine()
                    .principal_inventory(id)?
                    .is_none_or(|(_, v)| v < version)
                {
                    self = self.receive().await?.0;
                }
                continue;
            };
            if !self
                .inventory
                .acquire(&self.client, &self.standby, acquisition)
                .await?
            {
                self = self.receive().await?.0;
            }
        }
        Ok(self)
    }
}
