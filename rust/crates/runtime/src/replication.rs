//! Reconcile primary material against the standby's own authenticated log.
//! No customer-side share or private scope key is part of this exchange.
use auth::vault::{Master, replication::ReplicaMachine};
use blocklog::TenantId;
use datamodel::{
    block::AuthorKind,
    entities::core::*,
    operation_id::cluster,
    protocols::{
        AuthoredWrite, MasterVersion, PrimaryMaterialRequest as Request,
        PrimaryMaterialRequestMaterial as Item, messages::AcquirePrimaryMaterial as Message,
    },
};
use engine::{Engine, Error, Mutation, Result, control, replica::Standby};
use std::path::PathBuf;

fn authority(engine: &Engine, node: u64) -> Result<ControlStatement> {
    let statement = engine.control()?.ok_or(Error::Denied)?.statement;
    if !statement.standbys.iter().any(|m| m.node_id == node) {
        return Err(Error::Denied);
    }
    Ok(statement)
}

fn retained(slots: &[SecretKeyslot], node: u64, version: &MasterVersion) -> bool {
    slots.iter().any(|s| {
        s.unredacted.purpose == version.purpose
            && s.unredacted.key_version == version.key_version
            && matches!(&s.unredacted.recipient,datamodel::partitions::unredacted::SecretKeyslotRecipient::Machine(m) if m.node_id==node)
    })
}

pub fn supply(
    engine: &Engine,
    tenant: &TenantId,
    master: &Master,
    node: u64,
    request: &Request,
) -> Result<Message> {
    let s = authority(engine, node)?;
    if s.digest() != request.control_hash
        || s.leader.signing_public_key != master.signing_public_key()
        || engine.leader() != s.leader.node_id
    {
        return Err(Error::Denied);
    }
    let member = s.standbys.iter().find(|m| m.node_id == node).unwrap();
    let digest = request.digest(tenant, s.leader.node_id, node);
    control::verify(
        &member.signing_public_key,
        &digest,
        request.signature.as_ref().ok_or(Error::Denied)?,
    )?;
    match &request.material {
        Item::MasterVersion(version) => {
            if !retained(&engine.records()?, s.leader.node_id, version) {
                return Err(Error::Denied);
            }
            Ok(Message::MasterKey(
                master
                    .transfer(request, &digest, None)
                    .ok_or(Error::Unavailable)?,
            ))
        }
        Item::CustodianPairId(id) => {
            let pair = engine
                .latest::<CustodianPair>(*id)?
                .and_then(|v| v.value)
                .ok_or(Error::Denied)?;
            Ok(Message::PrimaryShare(
                master
                    .transfer(request, &digest, Some(&pair))
                    .ok_or(Error::Unavailable)?,
            ))
        }
    }
}

#[derive(Debug)]
pub struct Acquisition {
    pub request: Request,
    recipient: custody::Recipient,
}

#[derive(Debug)]
pub struct Inventory {
    machine: ReplicaMachine,
    directory: PathBuf,
    master: Option<Master>,
}

impl Inventory {
    pub fn new(machine: ReplicaMachine, directory: PathBuf) -> Self {
        Self {
            machine,
            directory,
            master: None,
        }
    }
    fn check(&self, standby: &Standby) -> Result<ControlStatement> {
        let s = authority(standby.engine(), standby.node)?;
        if !s
            .standbys
            .iter()
            .any(|m| m.node_id == standby.node && m.signing_public_key == self.machine.public_key())
        {
            return Err(Error::Denied);
        }
        Ok(s)
    }

    /// Call again after each installation has appeared in Full. A lost
    /// receipt is harmless because the replicated slot is authoritative.
    pub fn next(&mut self, standby: &Standby) -> Result<Option<Acquisition>> {
        let s = self.check(standby)?;
        let engine = standby.engine();
        let slots = engine.records::<SecretKeyslot>()?;
        let request = |material: Item| -> Result<Option<Acquisition>> {
            let recipient = custody::Recipient::new().ok_or(Error::Unavailable)?;
            let mut request = Request {
                control_hash: s.digest(),
                recipient: recipient.destination.clone(),
                material,
                signature: None,
            };
            request.signature = Some(self.machine.sign(&request.digest(
                &standby.tenant,
                s.leader.node_id,
                standby.node,
            )));
            Ok(Some(Acquisition { request, recipient }))
        };
        for slot in &slots {
            if matches!(&slot.unredacted.recipient,datamodel::partitions::unredacted::SecretKeyslotRecipient::Machine(m) if m.node_id==s.leader.node_id)
            {
                let v = MasterVersion {
                    purpose: slot.unredacted.purpose,
                    key_version: slot.unredacted.key_version,
                };
                if !retained(&slots, standby.node, &v) {
                    return request(Item::MasterVersion(v));
                }
            }
        }
        let suite = engine
            .latest::<SystemConfig>(1)?
            .and_then(|v| v.value)
            .ok_or(Error::Unavailable)?
            .unredacted
            .custody_suite;
        let master = self
            .machine
            .unlock(standby.tenant, standby.node, suite, &slots)
            .ok_or(Error::Unavailable)?;
        master.attach_store(&self.directory)?;
        let pairs = engine.records::<CustodianPair>()?;
        let missing = pairs
            .iter()
            .find(|p| master.share(p.primary_point).is_none())
            .map(|p| p.id);
        master.sweep(&pairs.iter().map(|p| p.primary_point).collect())?;
        self.master = Some(master);
        if let Some(id) = missing {
            return request(Item::CustodianPairId(id));
        }
        Ok(None)
    }

    pub fn accept(
        &mut self,
        standby: &Standby,
        acquisition: Acquisition,
        reply: Message,
        now: i64,
    ) -> Result<Option<AuthoredWrite>> {
        let s = self.check(standby)?;
        let Acquisition { request, recipient } = acquisition;
        let transfer = match (&request.material, reply) {
            (Item::MasterVersion(_), Message::MasterKey(t))
            | (Item::CustodianPairId(_), Message::PrimaryShare(t)) => t,
            _ => return Err(Error::Denied),
        };
        if s.digest() != request.control_hash
            || transfer.request_hash
                != request.digest(&standby.tenant, s.leader.node_id, standby.node)
        {
            return Err(Error::Denied);
        }
        control::verify(
            &s.leader.signing_public_key,
            &transfer.digest(),
            transfer.signature.as_ref().ok_or(Error::Denied)?,
        )?;
        match &request.material {
            Item::MasterVersion(v) => {
                if !retained(&standby.engine().records()?, s.leader.node_id, v) {
                    return Err(Error::Denied);
                }
                let slot = self
                    .machine
                    .slot(standby.tenant, standby.node, v, &recipient, &transfer)
                    .ok_or(Error::Denied)?;
                Ok(Some(self.write(
                    standby,
                    now,
                    cluster::ACQUIRE_PRIMARY_MATERIAL,
                    Mutation::Create(slot.into()),
                )?))
            }
            Item::CustodianPairId(id) => {
                let pair = standby
                    .engine()
                    .latest::<CustodianPair>(*id)?
                    .and_then(|v| v.value)
                    .ok_or(Error::Denied)?;
                let bytes = recipient.open_primary(&transfer).ok_or(Error::Denied)?;
                let share =
                    custody::Share::restore(CustodySuite::Tdh2a, &bytes).ok_or(Error::Denied)?;
                if share.public() != pair.primary_point {
                    return Err(Error::Denied);
                }
                self.master
                    .as_ref()
                    .ok_or(Error::Unavailable)?
                    .keep(share)?;
                Ok(None)
            }
        }
    }
    fn write(
        &self,
        standby: &Standby,
        now: i64,
        operation: u32,
        mutation: Mutation,
    ) -> Result<AuthoredWrite> {
        let mut w = AuthoredWrite {
            author_kind: AuthorKind::Node,
            author: standby.node,
            session: None,
            author_time: now,
            mutations: vec![mutation.into()],
            signature: None,
        };
        let mut proof = auth::authority::unsigned(standby.node).map_err(|_| Error::Unavailable)?;
        let event = w.signing_event(operation, None)?;
        let digest = proof.challenge(&standby.tenant, &event, None)?;
        proof.signature = self.machine.sign(&digest).0;
        w.signature = Some(NonEmptyBytes(datamodel::Record::encoded(&proof)));
        Ok(w)
    }

    pub fn report(&self, standby: &Standby, now: i64) -> Result<Option<AuthoredWrite>> {
        self.check(standby)?;
        let engine = standby.engine();
        let row = engine.latest::<Node>(standby.node)?.ok_or(Error::Denied)?;
        let mut n = row.value.ok_or(Error::Denied)?;
        let status = self.master.as_ref().ok_or(Error::Unavailable)?.inventory(
            standby.node,
            &[],
            &engine.records()?,
            &engine.records()?,
        );
        if n.redacted.reported.key_material.as_ref() == Some(&status) {
            return Ok(None);
        }
        n.redacted.reported.key_material = Some(status);
        Ok(Some(self.write(
            standby,
            now,
            cluster::NODE_REPORT,
            Mutation::Update {
                entity: n.into(),
                version: row.metadata.authorship.version.0 + 1,
            },
        )?))
    }

    /// Readiness is checked against local files at the exact proposed
    /// handover boundary, independently of the last reported inventory.
    pub fn promote(
        mut self,
        standby: Standby,
        record: ControlRecord,
        now: i64,
    ) -> Result<(Engine, Master)> {
        if self.next(&standby)?.is_some() {
            return Err(Error::Unavailable);
        }
        let engine = standby.promote(record, now, |digest| self.machine.sign(digest))?;
        Ok((engine, self.master.unwrap()))
    }
}

/// A standby consumes one Full subscription. Its caller owns reconnection
/// and the authenticated transport. Disk catch-up runs on the blocking pool.
pub struct Follower {
    pub standby: Standby,
    pub inventory: Inventory,
    stream: client::Exchange<client::msg::Connect>,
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
    pub async fn connect(
        client: &client::ClusterClient,
        standby: Standby,
        inventory: Inventory,
        version: String,
    ) -> FollowResult<Self> {
        use client::{msg::Connect, payload::SubscriptionMode};
        let mut stream = client.connect(standby.hello(version))?;
        match stream.next().await? {
            Connect::Welcome(w)
                if w.mode == SubscriptionMode::Full
                    && w.cluster_protocol_version == datamodel::CLUSTER_PROTOCOL_VERSION => {}
            Connect::Refused(f) => return Err(client::Error::from(f).into()),
            Connect::Rebase(_) => return Err("replica history needs a verified rebuild".into()),
            _ => return Err("standby needs an authorised full stream".into()),
        }
        let mut follower = Self {
            standby,
            inventory,
            stream,
            live: false,
        };
        while !follower.live {
            follower = follower.advance().await?;
        }
        Ok(follower)
    }

    pub async fn advance(mut self) -> FollowResult<Self> {
        use client::msg::Connect;
        let message = loop {
            match self.stream.next().await? {
                Connect::Resets(_) => continue,
                m @ Connect::CaughtUp(_) if !self.live => {
                    self.live = true;
                    break m;
                }
                m @ Connect::Replay(_) if !self.live => break m,
                m @ Connect::Full(_) if self.live => break m,
                _ => return Err("full replication interrupted".into()),
            }
        };
        self.standby = tokio::task::spawn_blocking(move || {
            let mut standby = self.standby;
            standby.receive(message)?;
            Ok::<_, Error>(standby)
        })
        .await??;
        Ok(self)
    }

    /// Wait for each accepted slot and report to appear in the local
    /// history before asking for the next item.
    pub async fn reconcile(
        mut self,
        client: &client::ClusterClient,
        now: i64,
    ) -> FollowResult<Self> {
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
                let Some(report) = self.inventory.report(&self.standby, now)? else {
                    break;
                };
                let version = report.mutations[0].header.version;
                client.node_report(report).await?;
                while self
                    .standby
                    .engine()
                    .latest::<Node>(self.standby.node)?
                    .ok_or(Error::Denied)?
                    .metadata
                    .authorship
                    .version
                    .0
                    < version
                {
                    self = self.advance().await?;
                }
                continue;
            };
            let mut exchange = client.acquire_primary_material(acquisition.request.clone())?;
            let reply = exchange.next().await?;
            if let Message::Refused(f) = reply {
                return Err(client::Error::from(f).into());
            }
            if let Some(write) = self
                .inventory
                .accept(&self.standby, acquisition, reply, now)?
            {
                exchange.send(Message::InstallSlot(write))?;
                let id = match exchange.next().await? {
                    Message::Installed(receipt) => receipt.entity_ids[0],
                    Message::Refused(f) => return Err(client::Error::from(f).into()),
                    _ => return Err("missing machine slot receipt".into()),
                };
                while self.standby.engine().latest::<SecretKeyslot>(id)?.is_none() {
                    self = self.advance().await?;
                }
            }
        }
        Ok(self)
    }
}
