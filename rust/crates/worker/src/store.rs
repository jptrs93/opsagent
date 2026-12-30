//! One database per node. The full desired snapshot is replaced atomically
//! before its sequence can be acknowledged to the primary.
use crate::{Config, Result};
use datamodel::{
    Record,
    control::{BlockReference, ControlCheckpoint, EntityVersion},
    entities::core::ControlWrite,
    protocols::ReplayBatch,
    wire::{CheckpointPin, ControlSequence, CoreStreamFrame, WriteStreamOpening},
};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use worker_store::{Batch, Shared, series::*};

// Version the local projection separately from the wire format. Older
// projections did not track which space scopes were still live.
const CUSTODY_VERSION: u8 = 1;

// Independent of the cached rendering and the replay cursor. A worker
// may have followed a projection beyond the last frame it verified.
const VIEW_POSITION: [u8; 1] = [3];

#[derive(Debug, PartialEq)]
pub(crate) struct Trust {
    pub genesis: Option<[u8; 32]>,
    pub checkpoint: Option<CheckpointPin>,
    pub verify_history: bool,
}

pub(crate) struct Store {
    pub(crate) db: Shared,
    pub(crate) trust: Trust,
    control: Option<control::Verified>,
    connected_leader: Option<datamodel::control::ParticipantKeys>,
    pub(crate) entities: bool,
    pub(crate) next_supplier: usize,
    signer: Option<std::sync::Arc<auth::authority::NodeSigner>>,
    pub(crate) inventory_position: Option<engine::verifier::InventoryPosition>,
    pub(crate) sent_inventory: Option<u32>,
    pub(crate) replica_inventory: Option<datamodel::entities::core::KeyMaterialStatus>,
    pub(crate) inventory: Option<datamodel::entities::core::KeyMaterialStatus>,
    pub(crate) sent_version: u32,
    pub(crate) machine_keys: std::sync::Arc<auth::node::MachineKeys>,
    pub(crate) node: u64,
    heads: BTreeMap<u64, u32>,
    // The last version of each instance that the primary may hold: one
    // sent to it, or one an earlier run of the process stored.
    sent: BTreeMap<u64, u32>,
    /// What the primary was too busy for: the instances whose newest
    /// status waits, in the order they are tried, the status of the node
    /// and its facts. `retry_at` is when they are tried again.
    pub(crate) waiting: VecDeque<u64>,
    pub(crate) node_waits: bool,
    pub(crate) facts_wait: bool,
    pub(crate) retry_at: Option<tokio::time::Instant>,
    pub(crate) facts: Option<Value>,
    pub(crate) activated: bool,
}

impl Store {
    pub(crate) fn open(cfg: &Config, node: u64) -> Result<Self> {
        Self::open_at(&cfg.data, node, cfg.primary.as_ref())
    }

    fn open_at(
        data: &std::path::Path,
        node: u64,
        primary: Option<&std::sync::Arc<auth::authority::NodeSigner>>,
    ) -> Result<Self> {
        let entities = match std::env::var("OPENDEPLOY_ENTITY_REPLAY").as_deref() {
            Ok("1") => true,
            Ok("0") | Err(std::env::VarError::NotPresent) => false,
            _ => return Err("OPENDEPLOY_ENTITY_REPLAY must be 0 or 1".into()),
        };
        let mut trust = trust(data)?;
        let machine_keys = application::local::machine_keys(data)?;
        let cluster = match (trust.genesis, primary) {
            (Some(pin), Some(leader)) if leader.tenant != pin => {
                return Err("local worker genesis mismatch".into());
            }
            (pin, leader) => pin.or(leader.as_ref().map(|leader| leader.tenant)),
        };
        trust.genesis = cluster;
        let entities = primary.is_none() && (entities || trust.verify_history);
        let db = Shared::open(data, node)?;
        let control = match stored(&db, u32::MAX)? {
            Some(sequence) => Some(
                verify(
                    cluster.as_ref(),
                    trust.checkpoint.as_ref(),
                    &sequence,
                    |_| (),
                )
                .map_err(|e| format!("stored control history: {e}"))?,
            ),
            None => None,
        };
        let signer = match primary {
            Some(leader) => Some(leader.clone()),
            None => control
                .as_ref()
                .map(|position| position.cluster_id)
                .or(cluster)
                .map(|cluster| {
                    std::sync::Arc::new(auth::authority::NodeSigner::new(cluster, &machine_keys))
                }),
        };
        // Earlier stores kept the block only in the rendered snapshot.
        // Capture its position before learning any new decisions.
        if let Some(position) = &control
            && db.get(SNAPSHOT, &VIEW_POSITION)?.is_none()
            && let Some(row) = db.get(SNAPSHOT, &[0])?
            && let Ok((_, view)) = serde_json::from_slice::<(bool, Value)>(&row)
            && let Some(block) = view["state"]["block_seq"].as_u64()
        {
            db.put(
                SNAPSHOT,
                VIEW_POSITION,
                serde_json::to_vec(&(position.control_seq, block))?,
            )?;
        }
        Ok(Self {
            db,
            trust,
            control,
            connected_leader: None,
            next_supplier: usize::from_be_bytes(
                machine_keys.signing_key().public_key.0[..size_of::<usize>()]
                    .try_into()
                    .unwrap(),
            ),
            entities,
            signer,
            inventory: None,
            inventory_position: None,
            sent_inventory: None,
            replica_inventory: None,
            sent_version: 0,
            machine_keys: std::sync::Arc::new(machine_keys),
            node,
            heads: BTreeMap::new(),
            sent: BTreeMap::new(),
            waiting: VecDeque::new(),
            node_waits: false,
            facts_wait: false,
            retry_at: None,
            facts: None,
            activated: false,
        })
    }

    // Drop only what the primary sends again. The control history the node
    // pinned, its key material, sealed inputs, reports and logs are its own.
    pub(crate) fn drop_unreadable(&self) -> Result<bool> {
        if self.readable()? {
            return Ok(false);
        }
        let unread = self.db.get(SNAPSHOT, &[1])?.is_some() || self.dropped_self()?;
        let mut tx = Batch::default();
        tx.delete(SNAPSHOT, [0]);
        tx.delete(SNAPSHOT, [1]);
        for series in [CORE, CURSOR, CUSTODY] {
            for key in self.db.keys(series, &[])? {
                tx.delete(series, key);
            }
        }
        if unread {
            tx.put(SNAPSHOT, [2], vec![1]);
        }
        self.db.commit(tx)?;
        Ok(true)
    }

    /// The node dropped leaves of itself that it could not read and has
    /// kept none since, so it does not know whether it runs containers.
    pub(crate) fn dropped_self(&self) -> Result<bool> {
        Ok(self.db.get(SNAPSHOT, &[2])?.is_some())
    }

    pub(crate) fn had_containers(&self) -> Result<bool> {
        Ok(self.db.get(SNAPSHOT, &[0])?.is_some() || self.dropped_self()?)
    }

    fn readable(&self) -> Result<bool> {
        use datamodel::{operations::EntityType, views::validate_core_value};
        if let Some(row) = self.db.get(SNAPSHOT, &[1])?
            && !serde_json::from_slice(&row)
                .is_ok_and(|leaves| crate::state::SelfState::resolve(&leaves, true).is_ok())
        {
            return Ok(false);
        }
        if let Some(row) = self.db.get(SNAPSHOT, &[0])?
            && serde_json::from_slice::<(bool, Value)>(&row).is_err()
        {
            return Ok(false);
        }
        if self.core_cursor().is_err() {
            return Ok(false);
        }
        for row in self.db.records(CUSTODY, &[])? {
            let kind = u32::from_be_bytes(row.key[..4].try_into().unwrap());
            if validate_core_value(kind, &row.bytes).is_err() {
                return Ok(false);
            }
        }
        let mut readable = true;
        self.db.scan(CORE, |_, bytes| -> Result<()> {
            readable &= CoreStreamFrame::decode(bytes).is_ok_and(|frame| {
                frame
                    .events
                    .iter()
                    .flat_map(|event| &event.mutations)
                    .filter(|m| !EntityType::is_reported(m.header.entity_type))
                    .all(|m| {
                        m.unredacted.as_deref().is_none_or(|body| {
                            validate_core_value(m.header.entity_type, body).is_ok()
                        })
                    })
            });
            Ok(())
        })?;
        Ok(readable)
    }

    pub(crate) fn live_scope(&self, scope: datamodel::custody::Scope) -> Result<bool> {
        let datamodel::custody::Scope::Space(space) = scope else {
            return Ok(true);
        };
        let kind = datamodel::operations::EntityType::Space as u32;
        let key = [kind.to_be_bytes().as_slice(), &space.0.to_be_bytes()].concat();
        Ok(self.db.get(CUSTODY, &key)?.is_some())
    }

    pub(crate) fn custody_records<T: Record>(
        &self,
        kind: datamodel::operations::EntityType,
    ) -> Result<Vec<T>> {
        self.db
            .records(CUSTODY, &(kind as u32).to_be_bytes())?
            .into_iter()
            .map(|row| T::decode(&row.bytes).map_err(|_| "invalid local custody record".into()))
            .collect()
    }

    /// A worker with no pinned cluster ID first learns it from the control
    /// that it verified over the enrolled member tunnel. All writes,
    /// including status reports, use the same cluster ID.
    pub(crate) fn prepare_signer(&mut self) -> Result<()> {
        if self.signer.is_none() {
            let cluster = self.control()?.cluster_id;
            self.signer = Some(std::sync::Arc::new(auth::authority::NodeSigner::new(
                cluster,
                &self.machine_keys,
            )));
        }
        Ok(())
    }

    pub(crate) fn control(&self) -> Result<&control::Verified> {
        self.control
            .as_ref()
            .ok_or_else(|| "missing control history".into())
    }

    pub(crate) fn responsibilities(&self) -> Option<control::Responsibilities> {
        let state = &self.control.as_ref()?.state;
        Some(control::responsibilities_by_key(
            state,
            &self.machine_keys.principal_key(),
        ))
    }

    // Neither cached rendering proves its source. In particular, learning a
    // stricter policy during a failed session must survive the next restart.
    pub(crate) fn may_resume(&self) -> bool {
        !self.entities
            && !engine::hosting::standalone(self.node)
            && self.responsibilities().is_none_or(|roles| {
                roles.worker_minimum == datamodel::control::VerificationLevel::Projection
                    && roles.leadership != control::Leadership::Standby
            })
    }

    pub(crate) fn signer(&self) -> &std::sync::Arc<auth::authority::NodeSigner> {
        self.signer
            .as_ref()
            .expect("the live subscription installs the node signer")
    }

    /// The position after a sequence. The first sequence gives the anchor:
    /// genesis under the cluster ID, or the checkpoint under the pinned
    /// digest. A write up to the stored position equals the stored one,
    /// and a later write follows the last. Projection and redacted history
    /// advance at independent rates during a mode change. Neither can
    /// replace an already accepted decision.
    fn accept(
        &self,
        tx: &mut Batch,
        position: Option<control::Verified>,
        sequence: &ControlSequence,
    ) -> Result<control::Verified> {
        let previous = position.as_ref().map_or(0, |p| p.control_seq);
        let cluster = self.signer.as_ref().map(|signer| &signer.tenant);
        let position = control::sequence::receive(
            cluster,
            self.trust.checkpoint.as_ref(),
            sequence,
            position,
            |seq| Ok(tx.get(&self.db, CONTROL, &u64::from(seq).to_be_bytes())?),
            auth::vault::verify_control_key,
            |_| (),
        )?;
        if previous == 0
            && let Some(anchor) = &sequence.checkpoint
        {
            tx.put(CONTROL, 0u64.to_be_bytes(), anchor.encoded());
        }
        for (write, seq) in sequence.writes.iter().zip(sequence.first.0..=u32::MAX) {
            if seq > previous {
                tx.put(CONTROL, u64::from(seq).to_be_bytes(), write.encoded());
            }
        }
        Ok(position)
    }

    // Full replay and public recovery can each advance ahead of the other.
    // Merge their common prefix without rolling either cursor back.
    pub(crate) fn merge_standby_control(&mut self, writes: &[ControlWrite]) -> Result<()> {
        if writes.is_empty() {
            return Ok(());
        }
        let sequence = ControlSequence {
            checkpoint: None,
            first: EntityVersion(1),
            writes: writes.to_vec(),
        };
        let mut tx = Batch::default();
        let position = self.accept(&mut tx, self.control.clone(), &sequence)?;
        self.db.commit(tx)?;
        self.control = Some(position);
        Ok(())
    }

    pub(crate) fn control_query(&self) -> datamodel::protocols::ControlQuery {
        let after = self.control.as_ref().map(control::sequence::position);
        let checkpoint = if after.is_none() {
            self.trust.checkpoint.clone()
        } else {
            None
        };
        datamodel::protocols::ControlQuery { after, checkpoint }
    }

    pub(crate) fn save_control(
        &mut self,
        sequence: Option<&ControlSequence>,
        snapshot: bool,
    ) -> Result<()> {
        let Some(sequence) = sequence else {
            if snapshot {
                return Err("projection snapshot has no control sequence".into());
            }
            return Ok(());
        };
        let mut tx = Batch::default();
        let position = self.accept(&mut tx, self.control.clone(), sequence)?;
        let last = u64::from(sequence.first.0) + sequence.writes.len() as u64;
        if last != u64::from(position.control_seq) + 1 {
            return Err("control sequence omits accepted control history".into());
        }
        self.db.commit(tx)?;
        self.control = Some(position);
        self.check_connected_leader()
    }

    pub(crate) fn begin_connection(&mut self, keys: Option<datamodel::control::ParticipantKeys>) {
        self.connected_leader = keys;
    }

    pub(crate) fn check_connected_leader(&self) -> Result<()> {
        if let Some(peer) = &self.connected_leader
            && let Some(control) = &self.control
            && &control::leader(&control.state).keys != peer
        {
            return Err("leader identity changed, reconnect with the verified keys".into());
        }
        Ok(())
    }

    pub(crate) fn remember_routes(
        &self,
        routes: &datamodel::wire::ClusterConnectivity,
    ) -> Result<()> {
        let mut tx = Batch::default();
        tx.put(MEMBERSHIP, [1], routes.encoded());
        self.db.commit(tx)?;
        Ok(())
    }

    pub(crate) fn routes(&self) -> Result<datamodel::wire::ClusterConnectivity> {
        self.db
            .get(MEMBERSHIP, &[1])?
            .map(|v| {
                datamodel::wire::ClusterConnectivity::decode(&v)
                    .map_err(|_| "invalid stored connectivity".into())
            })
            .unwrap_or_else(|| Ok(Default::default()))
    }

    pub(crate) fn member_addresses(&self, cfg: &Config) -> Result<Vec<String>> {
        let mut addresses = vec![cfg.cluster.clone()];
        if cfg.primary.is_none() {
            for endpoint in self.routes()?.member {
                if !addresses.contains(&endpoint.address) {
                    addresses.push(endpoint.address);
                }
            }
        }
        Ok(addresses)
    }

    // Replay may start before enrolment, or before a later decision learned
    // in projection mode. It must catch up before a snapshot can go live.
    // `replayed` is the position that the verifier of the core stream
    // reached. Its decisions up to a pinned checkpoint did not pass through
    // `accept`, so its head is compared here.
    pub(crate) fn check_replayed_control(
        &self,
        replayed: Option<&control::Verified>,
    ) -> Result<()> {
        match (&self.control, replayed) {
            (None, None) if self.connected_leader.is_none() => Ok(()),
            (Some(known), Some(replayed)) if known.control_head == replayed.control_head => {
                self.check_connected_leader()
            }
            _ => Err("replay omits accepted control history".into()),
        }
    }

    // The first handover after a view decides whether it survived. A
    // second handover can already be past the old height on the new log.
    fn handover_after(&self, seq: u32) -> Result<Option<BlockReference>> {
        let end = self.control()?.control_seq;
        for next in u64::from(seq) + 1..=u64::from(end) {
            let bytes = self
                .db
                .get(CONTROL, &next.to_be_bytes())?
                .ok_or("missing accepted control write")?;
            let write = ControlWrite::decode(&bytes).map_err(|_| "invalid stored control write")?;
            if let Some(parent) = control::resume_from(&write.changes) {
                return Ok(Some(parent.clone()));
            }
        }
        Ok(None)
    }

    // A reconnect or replay can advance control before the replacement
    // projection arrives. Keep the live view’s position across restarts.
    pub(crate) fn superseded(&self, snapshot: Option<u64>) -> Result<bool> {
        if let Some(block) = snapshot
            && let Some(parent) = &self.control()?.state.leader_assignment.value.resume_from
            && block <= parent.block_seq
        {
            return Err("snapshot predates the accepted handover".into());
        }
        let Some(bytes) = self.db.get(SNAPSHOT, &VIEW_POSITION)? else {
            return Ok(false);
        };
        let (seq, block): (u32, u64) = serde_json::from_slice(&bytes)?;
        let superseded = self
            .handover_after(seq)?
            .is_some_and(|parent| parent.block_seq < block);
        if !superseded && snapshot.is_some_and(|next| next < block) {
            return Err("snapshot would rewind the accepted view".into());
        }
        Ok(superseded)
    }

    pub(crate) fn accept_view(&mut self, block: u64, rebuild: bool) -> Result<()> {
        let seq = self.control()?.control_seq;
        let mut tx = Batch::default();
        if rebuild {
            // A replacement instance or input can have the same ID and
            // version. Keep the new leader's watermarks and all key material.
            for series in [REPORTS, INPUTS, SNAPSHOT] {
                for key in self.db.keys(series, &[])? {
                    tx.delete(series, key);
                }
            }
        }
        tx.put(SNAPSHOT, VIEW_POSITION, serde_json::to_vec(&(seq, block))?);
        self.db.commit(tx)?;
        if rebuild {
            self.sent.clear();
            self.facts = None;
        }
        Ok(())
    }

    // The leader compares the control head in effect at the block of the
    // cursor. The store can hold later decisions than its replay reached.
    pub(crate) fn core_subscription_cursor(
        &self,
    ) -> Result<Option<datamodel::protocols::CoreCursor>> {
        let through = self.core_cursor()?;
        if through == 0 {
            return Ok(None);
        }
        let replayed = self
            .db
            .get(CURSOR, &[1])?
            .ok_or("missing redacted control history")?;
        let replayed = u32::from_be_bytes(replayed.as_slice().try_into()?);
        let sequence = stored(&self.db, replayed)?.ok_or("missing control history")?;
        let cluster = self.signer.as_ref().map(|signer| &signer.tenant);
        let position = verify(cluster, self.trust.checkpoint.as_ref(), &sequence, |_| ())?;
        // A replay that stopped below a pinned checkpoint has no head that
        // this store verified. It starts again.
        if position.control_seq != replayed {
            self.drop_replay()?;
            return Ok(None);
        }
        Ok(Some(datamodel::protocols::CoreCursor {
            block_seq: datamodel::entities::core::PositiveU64(through),
            control_head: position.control_head,
        }))
    }

    fn drop_replay(&self) -> Result<()> {
        let mut tx = Batch::default();
        for series in [CORE, CURSOR, CUSTODY] {
            for key in self.db.keys(series, &[])? {
                tx.delete(series, key);
            }
        }
        self.db.commit(tx)?;
        Ok(())
    }

    pub(crate) fn rebase(&mut self, sequence: &ControlSequence) -> Result<()> {
        self.save_control(Some(sequence), true)?;
        if self
            .responsibilities()
            .is_some_and(|r| r.leadership == control::Leadership::Standby)
        {
            return Err("replica history needs a verified rebuild".into());
        }
        let through = self.core_cursor()?;
        let bytes = self
            .db
            .get(CURSOR, &[1])?
            .ok_or("missing replay control position")?;
        let seq = u32::from_be_bytes(bytes.as_slice().try_into()?);
        let parent = self
            .handover_after(seq)?
            .filter(|parent| parent.block_seq < through)
            .ok_or("no handover supersedes the replay cursor")?;

        // Historical redacted delivery can omit reported-only blocks.
        // The last disclosed core head still applies across such a gap.
        // Replay verifies the exact parent seal before going live.
        let mut matches = false;
        self.read_core(|frame| {
            if frame.block_seq > parent.block_seq
                && frame.events.iter().flat_map(|e| &e.mutations).any(|m| {
                    m.header.entity_type == datamodel::operations::EntityType::ControlWrite as u32
                })
            {
                return Err("handover discards an accepted control decision".into());
            }
            if frame.block_seq <= parent.block_seq {
                matches = datamodel::redacted::head_digest(&frame.core_head)
                    == parent.core_head_hash
                    && (frame.block_seq < parent.block_seq
                        || (frame.write_seq == parent.write_seq
                            && frame.reported_head_hash == parent.reported_head_hash));
            }
            Ok(())
        })?;
        if !matches {
            return Err("handover conflicts with the accepted prefix".into());
        }
        self.drop_replay()
    }

    // A rewritten log can have the same control head and cursor but
    // different stream hashes. Refetch a cache from an earlier format.
    pub(crate) fn core_cursor(&self) -> Result<u64> {
        let Some(bytes) = self.db.get(CURSOR, &[0])? else {
            return Ok(0);
        };
        let seq = bytes
            .strip_prefix(&engine::BLOCK_VERSION.to_be_bytes())
            .and_then(|seq| seq.strip_prefix(&[CUSTODY_VERSION]))
            .and_then(|seq| seq.try_into().ok())
            .ok_or("invalid cursor")?;
        Ok(u64::from_be_bytes(seq))
    }

    pub(crate) fn check_core_tip(&self, frame: &CoreStreamFrame) -> Result<()> {
        if self
            .db
            .get(CORE, &frame.block_seq.to_be_bytes())?
            .as_deref()
            != Some(&frame.encoded())
        {
            return Err("replica conflicts with the accepted core history".into());
        }
        Ok(())
    }

    pub(crate) fn save_replay(
        &mut self,
        batch: ReplayBatch,
        mut check: impl FnMut(&CoreStreamFrame) -> Result<()>,
    ) -> Result<()> {
        let frames = batch
            .redacted_frames(self.core_cursor()?)
            .map_err(|_| "invalid redacted replay batch")?;
        for frame in &frames {
            check(frame)?;
        }
        self.save_core(batch.through, frames)?;
        Ok(())
    }

    /// Rebuild the subscriber's indexes from the durable prefix before
    /// accepting new frames, including after a change of subscription mode.
    pub(crate) fn read_core(
        &self,
        mut accept: impl FnMut(&CoreStreamFrame) -> Result<()>,
    ) -> Result<()> {
        let mut cursor = 0u64;
        self.db.scan(CORE, |key, bytes| -> Result<()> {
            let frame = CoreStreamFrame::decode(bytes).map_err(|_| "invalid stored core frame")?;
            // Reported-only blocks may be absent. The verifier checks the
            // hash chain across each gap before rebuilding local indexes.
            if (cursor == 0 && frame.block_seq != 1)
                || frame.block_seq <= cursor
                || key != frame.block_seq.to_be_bytes()
            {
                return Err("inconsistent stored core history".into());
            }
            accept(&frame)?;
            cursor = frame.block_seq;
            Ok(())
        })?;
        if cursor != self.core_cursor()? {
            return Err("stored core history does not match its cursor".into());
        }
        Ok(())
    }

    pub(crate) fn save_core(
        &mut self,
        through: u64,
        frames: impl IntoIterator<Item = CoreStreamFrame>,
    ) -> Result<bool> {
        let mut changed = false;
        let mut cursor = self.core_cursor()?;
        let mut tx = Batch::default();
        let mut position = self.control.clone();
        for frame in frames {
            if (cursor == 0 && frame.block_seq != 1) || frame.block_seq <= cursor {
                return Err("out-of-order core frame".into());
            }
            cursor = frame.block_seq;
            for m in frame.events.iter().flat_map(|event| &event.mutations) {
                use datamodel::{block::MutationKind, operations::EntityType};
                let kind = m.header.entity_type;
                let own_node = kind == EntityType::Node as u32 && m.header.entity_id == self.node;
                if !own_node
                    && ![
                        EntityType::GuardKey,
                        EntityType::Space,
                        EntityType::CustodialKey,
                        EntityType::CustodianPair,
                        EntityType::SystemConfig,
                        EntityType::ControlWrite,
                    ]
                    .iter()
                    .any(|&t| t as u32 == kind)
                {
                    continue;
                }
                changed = true;
                if kind == EntityType::ControlWrite as u32 {
                    let body = m.unredacted.as_deref().ok_or("missing control write")?;
                    let control_seq = m.header.version;
                    // The stream starts at block 1 whatever the worker
                    // pinned. A checkpoint stands for the decisions up to
                    // its own, and `check_replayed_control` compares the
                    // head that the replay reached.
                    if self
                        .trust
                        .checkpoint
                        .as_ref()
                        .is_none_or(|pin| control_seq > pin.control_seq.0)
                    {
                        let sequence = ControlSequence {
                            checkpoint: None,
                            first: EntityVersion(control_seq),
                            writes: vec![
                                ControlWrite::decode(body)
                                    .map_err(|_| "invalid redacted control write")?,
                            ],
                        };
                        position = Some(self.accept(&mut tx, position, &sequence)?);
                    }
                    tx.put(CURSOR, [1], control_seq.to_be_bytes().to_vec());
                    continue;
                }
                let key = [
                    kind.to_be_bytes().as_slice(),
                    &m.header.entity_id.to_be_bytes(),
                ]
                .concat();
                if m.header.kind == MutationKind::Delete {
                    tx.delete(CUSTODY, key);
                } else {
                    let body = m
                        .unredacted
                        .as_deref()
                        .ok_or("missing core custody record")?;
                    tx.put(CUSTODY, key, body.to_vec());
                }
            }
            tx.put(CORE, frame.block_seq.to_be_bytes(), frame.encoded());
        }
        if cursor != through {
            return Err("core frames do not reach the advertised block".into());
        }
        let mut cursor = engine::BLOCK_VERSION.to_be_bytes().to_vec();
        cursor.push(CUSTODY_VERSION);
        cursor.extend_from_slice(&through.to_be_bytes());
        tx.put(CURSOR, [0], cursor);
        self.db.commit(tx)?;
        self.control = position;
        Ok(changed)
    }

    pub(crate) fn inputs(&self) -> Result<Value> {
        let rows = self
            .db
            .records(INPUTS, &[])?
            .into_iter()
            .map(|r| serde_json::from_slice(&r.bytes))
            .collect::<serde_json::Result<_>>()?;
        Ok(Value::Array(rows))
    }

    pub(crate) fn save_input(&self, sealed: &Value) -> Result<()> {
        let mut key = Vec::with_capacity(24);
        for field in ["Kind", "RefID", "RefVersion"] {
            key.extend(
                sealed[field]
                    .as_i64()
                    .ok_or("invalid sealed input key")?
                    .to_be_bytes(),
            );
        }
        self.db.put(INPUTS, key, serde_json::to_vec(sealed)?)?;
        Ok(())
    }

    pub(crate) fn drop_input(&self, key: [i64; 3]) -> Result<()> {
        let mut tx = Batch::default();
        tx.delete(INPUTS, key.map(i64::to_be_bytes).concat());
        self.db.commit(tx)?;
        Ok(())
    }

    pub(crate) fn evict(&mut self) -> Result<()> {
        let mut tx = Batch::default();
        for series in [
            INPUTS, REPORTS, CUSTODY, MATERIAL, MEMBERSHIP, CONTROL, CORE, CURSOR, SNAPSHOT,
        ] {
            for key in self.db.keys(series, &[])? {
                tx.delete(series, key);
            }
        }
        self.db.commit(tx)?;
        self.control = None;
        self.heads.clear();
        Ok(())
    }

    /// The leaves the node holds of itself, for a start without the feed.
    pub(crate) fn save_self(&self, leaves: &crate::state::Leaves) -> Result<()> {
        let mut tx = Batch::default();
        tx.put(SNAPSHOT, [1], serde_json::to_vec(leaves)?);
        tx.delete(SNAPSHOT, [2]);
        self.db.commit(tx)?;
        Ok(())
    }

    // As the cached rendering, the leaves alone have no provenance.
    pub(crate) fn stored_self(&self) -> Result<Option<crate::state::Leaves>> {
        if !self.may_resume() || self.superseded(None)? {
            return Ok(None);
        }
        self.kept_self()
    }

    /// What the node last kept of itself, whether or not it may act on it.
    pub(crate) fn kept_self(&self) -> Result<Option<crate::state::Leaves>> {
        Ok(match self.db.get(SNAPSHOT, &[1])? {
            Some(row) => Some(serde_json::from_slice(&row)?),
            None => None,
        })
    }

    pub(crate) fn snapshot(&self, desired: &Value) -> Result<()> {
        self.db.put(
            SNAPSHOT,
            [0],
            serde_json::to_vec(&(self.entities, desired))?,
        )?;
        Ok(())
    }

    // The local proxy has no placement entity. Its last runner status is
    // embedded in the node report. Only resume it for the same release.
    pub(crate) fn proxy(&self, mut release: Value) -> Result<Value> {
        if let Some(report) = self.latest(0)?
            && report["proxy"]["version"] == release["version"]
            && release["version"].is_string()
        {
            release["status"] = report["proxy"].clone();
        }
        Ok(release)
    }

    pub(crate) fn stored(&self, proxy: Value) -> Result<Option<Value>> {
        // The cached rendering alone has no provenance. Reconstruct it
        // from authenticated history and matching bodies after reconnect.
        if !self.may_resume() || self.superseded(None)? {
            return Ok(None);
        }
        let Some(row) = self.db.get(SNAPSHOT, &[0])? else {
            return Ok(None);
        };
        // The legacy mode marker grants no permission to resume.
        let (_, mut snapshot): (bool, Value) = serde_json::from_slice(&row)?;
        // A cached snapshot may start existing instances but cannot
        // authorize a volume sweep or start an ACME order.
        snapshot["proxy"] = self.proxy(proxy)?;
        snapshot["state"]["stored"] = true.into();
        snapshot["state"]["live"] = Value::Null;
        snapshot["state"]["acme"]["live"] = false.into();
        if let Some(instances) = snapshot["state"]["instances"].as_array_mut() {
            for instance in instances {
                if let Some(status) = self.latest(instance["instance"]["id"].as_u64().unwrap())? {
                    instance["status"] = status;
                }
            }
        }
        Ok(Some(snapshot))
    }

    // Zero is the node-status stream. All real instance IDs are positive.
    pub(crate) fn resume(&mut self, opening: WriteStreamOpening) {
        self.heads.clear();
        self.heads.insert(0, opening.node_status_version);
        for w in opening.status_watermarks {
            self.heads.insert(w.instance_id, w.version);
        }
    }

    fn latest_report(&self, instance: u64) -> Result<Option<(u32, Vec<u8>)>> {
        Ok(self
            .db
            .last(REPORTS, &instance.to_be_bytes())?
            .map(|r| (u32::from_be_bytes(r.key[8..].try_into().unwrap()), r.bytes)))
    }

    pub(crate) fn latest(&self, instance: u64) -> Result<Option<Value>> {
        Ok(self
            .latest_report(instance)?
            .map(|(_, bytes)| serde_json::from_slice(&bytes))
            .transpose()?)
    }

    /// Store the newest status of an instance. It takes the place of a
    /// version the primary cannot hold yet, so at most one version of an
    /// instance waits behind the one in flight.
    pub(crate) fn record(&mut self, instance: u64, body: &Value) -> Result<()> {
        let bytes = serde_json::to_vec(body)?;
        let head = self.heads.get(&instance).copied().unwrap_or_default();
        let mut seq = head;
        let latest = self.latest_report(instance)?;
        let stored = latest.as_ref().map_or(0, |(version, _)| *version);
        let sent = *self.sent.entry(instance).or_insert(stored);
        if let Some((version, data)) = latest {
            if version >= seq && data == bytes {
                return Ok(());
            }
            seq = if version > head.max(sent) {
                version - 1
            } else {
                seq.max(version)
            };
        }
        let key = |version: u32| [&instance.to_be_bytes()[..], &version.to_be_bytes()].concat();
        // The primary refuses a status of the node that repeats the one before it.
        if self.db.get(REPORTS, &key(seq))?.as_ref() == Some(&bytes) {
            let mut batch = Batch::default();
            batch.delete(REPORTS, key(seq + 1));
            return Ok(self.db.commit(batch)?);
        }
        let version = seq.checked_add(1).ok_or("report versions exhausted")?;
        self.db.put(REPORTS, key(version), bytes)?;
        Ok(())
    }

    pub(crate) fn pending(&self, instance: u64) -> Result<Vec<(u32, Value)>> {
        let held = self.heads.get(&instance).copied().unwrap_or_default();
        let mut pending = vec![];
        // Walk back only over unacknowledged versions. A primary watermark
        // can jump past the local tail, leaving holes in the stored history.
        for row in self
            .db
            .after(REPORTS, &instance.to_be_bytes(), &held.to_be_bytes())?
        {
            let version = u32::from_be_bytes(row.key[8..].try_into().unwrap());
            pending.push((version, serde_json::from_slice(&row.bytes)?));
        }
        Ok(pending)
    }

    /// Drop each status of the node that waits for the primary and that
    /// this release cannot read: an earlier release stored it in another
    /// form, and the reconciler states the status again at its start. A
    /// status behind a dropped one takes the version that follows. Call
    /// after `resume`. Returns whether one was dropped.
    pub(crate) fn drop_unreadable_statuses(
        &mut self,
        readable: impl Fn(&Value) -> bool,
    ) -> Result<bool> {
        let held = self.heads.get(&0).copied().unwrap_or_default();
        let node = 0u64.to_be_bytes();
        let mut next = None;
        let mut tx = Batch::default();
        for row in self.db.after(REPORTS, &node, &held.to_be_bytes())? {
            let version = u32::from_be_bytes(row.key[8..].try_into().unwrap());
            let kept = serde_json::from_slice(&row.bytes).is_ok_and(|v| readable(&v));
            match (kept, next) {
                (true, None) => continue,
                (true, Some(to)) => {
                    tx.put(
                        REPORTS,
                        [&node[..], &u32::to_be_bytes(to)].concat(),
                        row.bytes,
                    );
                    next = Some(to + 1);
                }
                (false, None) => next = Some(version),
                (false, Some(_)) => {}
            }
            tx.delete(REPORTS, row.key);
        }
        let Some(first) = next else {
            return Ok(false);
        };
        self.db.commit(tx)?;
        // The primary holds no version this release could not have sent.
        if let Some(sent) = self.sent.get_mut(&0) {
            *sent = (*sent).min(first - 1);
        }
        Ok(true)
    }

    fn head(&self, instance: u64) -> u32 {
        self.heads.get(&instance).copied().unwrap_or_default()
    }

    /// The status the primary holds of an instance, when this store holds
    /// that version.
    pub(crate) fn held(&self, instance: u64) -> Result<Option<Value>> {
        let key = [
            &instance.to_be_bytes()[..],
            &self.head(instance).to_be_bytes(),
        ]
        .concat();
        let row = self.db.get(REPORTS, &key)?;
        Ok(row
            .map(|bytes| serde_json::from_slice(&bytes))
            .transpose()?)
    }

    /// The primary holds what the newest status of an instance states. The
    /// version it holds takes the bytes of the newest, and no version waits.
    pub(crate) fn settle(&mut self, instance: u64) -> Result<()> {
        let stream = instance.to_be_bytes();
        let head = self.head(instance).to_be_bytes();
        let mut tx = Batch::default();
        let mut newest = None;
        for row in self.db.after(REPORTS, &stream, &head)? {
            tx.delete(REPORTS, row.key);
            newest = Some(row.bytes);
        }
        if let Some(bytes) = newest {
            tx.put(REPORTS, [&stream[..], &head].concat(), bytes);
        }
        self.sent.insert(instance, self.head(instance));
        Ok(self.db.commit(tx)?)
    }

    /// The primary holds what `version` states as the version before it.
    /// That version takes the bytes, so the same status is not stored
    /// again, and a version behind takes the one that follows.
    pub(crate) fn repeats(&mut self, instance: u64, version: u32) -> Result<()> {
        let stream = instance.to_be_bytes();
        let key = |version: u32| [&stream[..], &version.to_be_bytes()].concat();
        let mut tx = Batch::default();
        for row in self
            .db
            .after(REPORTS, &stream, &(version - 1).to_be_bytes())?
        {
            let version = u32::from_be_bytes(row.key[8..].try_into().unwrap());
            tx.delete(REPORTS, row.key);
            tx.put(REPORTS, key(version - 1), row.bytes);
        }
        Ok(self.db.commit(tx)?)
    }

    pub(crate) fn accepted(&mut self, instance: u64, version: u32) {
        self.heads.insert(instance, version);
    }

    /// Call before a version leaves for the primary, and `unsent` with
    /// what it returns when the primary states that it applied nothing.
    pub(crate) fn sending(&mut self, instance: u64, version: u32) -> u32 {
        self.sent.insert(instance, version).unwrap_or(version - 1)
    }

    pub(crate) fn unsent(&mut self, instance: u64, before: u32) {
        self.sent.insert(instance, before);
    }

    /// The primary was too busy for the newest status of the instance, or
    /// of the node for instance 0.
    pub(crate) fn wait(&mut self, instance: u64) {
        if instance == 0 {
            self.node_waits = true;
        } else if !self.waiting.contains(&instance) {
            self.waiting.push_back(instance);
        }
        self.retry_later();
    }

    pub(crate) fn retry_later(&mut self) {
        self.retry_at
            .get_or_insert_with(|| tokio::time::Instant::now() + crate::status::BUSY_RETRY);
    }
}

/// Import a signed extension while the member is stopped. The installation
/// supplies the trust anchor and the database lock serialises the update.
pub fn import_control(data: &std::path::Path, mut sequence: ControlSequence) -> Result<u32> {
    if !data.join(auth::node::MachineKeys::FILE).is_file() || data.join("member/evicted").exists() {
        return Err("no installed member keys".into());
    }
    let node = if data.join("principal.id").is_file() {
        engine::hosting::principal_route(
            std::fs::read_to_string(data.join("principal.id"))?
                .trim()
                .parse()?,
        )
    } else {
        std::fs::read_to_string(data.join("member/node.id"))?
            .trim()
            .parse()?
    };
    let mut store = Store::open_at(data, node, None)?;
    if store.trust.genesis.is_none() && store.trust.checkpoint.is_none() {
        return Err("control import needs an installed trust anchor".into());
    }
    if let Some(pin) = &store.trust.checkpoint
        && sequence.first.0 == 1
        && sequence.checkpoint.is_none()
        && store.control().is_ok()
    {
        let count = pin.control_seq.0 as usize;
        if sequence.writes.len() < count {
            return Err("control file predates checkpoint".into());
        }
        sequence.writes.drain(..count);
        sequence.first.0 = pin
            .control_seq
            .0
            .checked_add(1)
            .ok_or("control sequence exhausted")?;
    }
    store.save_control(Some(&sequence), true)?;
    Ok(store.control()?.control_seq)
}

/// The decisions that a store holds, up to and including `through`, as the
/// sequence from its anchor.
fn stored(db: &Shared, through: u32) -> Result<Option<ControlSequence>> {
    let rows = db.records(CONTROL, &[])?;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut sequence = ControlSequence {
        checkpoint: None,
        first: EntityVersion(1),
        writes: vec![],
    };
    for row in rows {
        let control_seq = u64::from_be_bytes(row.key.as_slice().try_into()?);
        if control_seq == 0 {
            let checkpoint = ControlCheckpoint::decode(&row.bytes)
                .map_err(|_| "invalid stored control checkpoint")?;
            sequence.first = EntityVersion(
                checkpoint
                    .control_seq
                    .0
                    .checked_add(1)
                    .ok_or("invalid checkpoint sequence")?,
            );
            sequence.checkpoint = Some(checkpoint);
        } else if control_seq <= u64::from(through) {
            if control_seq != u64::from(sequence.first.0) + sequence.writes.len() as u64 {
                return Err("control history gap".into());
            }
            sequence.writes.push(
                ControlWrite::decode(&row.bytes).map_err(|_| "invalid stored control history")?,
            );
        }
    }
    Ok(Some(sequence))
}

/// The position that a sequence leads to from the pins of a worker.
/// `reached` sees the anchor and the position after each write.
pub(crate) fn verify(
    cluster: Option<&[u8; 32]>,
    pin: Option<&CheckpointPin>,
    sequence: &ControlSequence,
    reached: impl FnMut(&control::Verified),
) -> Result<control::Verified> {
    control::sequence::verify(
        cluster,
        pin,
        sequence,
        auth::vault::verify_control_key,
        reached,
    )
}

pub(crate) fn checkpoint_pin(value: &str) -> Result<CheckpointPin> {
    let (control_seq, digest) = value
        .split_once(':')
        .ok_or("expected a checkpoint as SEQ:HEX")?;
    Ok(CheckpointPin {
        control_seq: EntityVersion(control_seq.parse()?),
        digest: hex::decode(digest)?
            .try_into()
            .map_err(|_| "expected a 32-byte checkpoint digest")?,
    })
}

pub(crate) fn trust(data: &std::path::Path) -> Result<Trust> {
    // Existing installations and the manual replay override retain their policy.
    let authority = data.join("member/authority");
    let genesis = data.join("member/genesis");
    let checkpoint = data.join("member/checkpoint");
    let mut pin = None;
    let mut check = |value: &str| -> Result<()> {
        let digest = hex::decode(value)?
            .try_into()
            .map_err(|_| "expected 32-byte genesis digest")?;
        if pin.replace(digest).is_some_and(|old| old != digest) {
            return Err("conflicting worker genesis pins".into());
        }
        Ok(())
    };
    if genesis.try_exists()? {
        check(&std::fs::read_to_string(genesis)?)?;
    }
    let mut verify = authority.try_exists()?;
    if verify {
        let pins = std::fs::read_to_string(authority)?;
        // Older installations also stored the invitation origin on line two.
        check(pins.lines().next().ok_or("invalid worker authority pins")?)?;
    }
    if let Some(value) = std::env::var_os("OPENDEPLOY_TRUSTED_GENESIS") {
        check(value.to_str().ok_or("invalid trusted genesis")?)?;
        verify = true;
    }
    let checkpoint = match checkpoint.try_exists()? {
        true => Some(checkpoint_pin(&std::fs::read_to_string(checkpoint)?)?),
        false => None,
    };
    Ok(Trust {
        genesis: pin,
        checkpoint,
        verify_history: verify,
    })
}
