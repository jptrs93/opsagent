//! One database per node. The full desired snapshot is replaced atomically
//! before its sequence can be acknowledged to the primary.
use crate::{Config, Result};
use datamodel::{
    Record,
    control::{ControlCheckpoint, EntityVersion},
    entities::core::ControlWrite,
    protocols::{NodeCertificate, ReplayBatch},
    wire::{CheckpointPin, ControlSequence, CoreStreamFrame, WriteStreamOpening},
};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use worker_store::{Batch, Shared, series::*};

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
    cluster_ca: Option<[u8; 32]>,
    pub(crate) entities: bool,
    signer: Option<std::sync::Arc<auth::authority::NodeSigner>>,
    pub(crate) authority: Option<engine::verifier::AuthorityPolicy>,
    pub(crate) inventory: Option<datamodel::entities::core::KeyMaterialStatus>,
    pub(crate) sent_version: u32,
    pub(crate) seed: auth::node::Seed,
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
        let entities = match std::env::var("OPENDEPLOY_ENTITY_REPLAY").as_deref() {
            Ok("1") => true,
            Ok("0") | Err(std::env::VarError::NotPresent) => false,
            _ => return Err("OPENDEPLOY_ENTITY_REPLAY must be 0 or 1".into()),
        };
        let trust = trust(&cfg.data)?;
        let authority = trust
            .genesis
            .filter(|_| trust.verify_history)
            .map(|tenant| engine::verifier::AuthorityPolicy {
                tenant,
                origin: String::new(),
                rp_id: String::new(),
            });
        let seed = application::local::seed(&cfg.data)?;
        let cluster = match (trust.genesis, &cfg.primary) {
            (Some(pin), Some(leader)) if leader.tenant != pin => {
                return Err("local worker genesis mismatch".into());
            }
            (pin, leader) => pin.or(leader.as_ref().map(|leader| leader.tenant)),
        };
        let entities = entities || authority.is_some();
        let db = Shared::open(&cfg.data, node)?;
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
        let signer = match &cfg.primary {
            Some(leader) => Some(leader.clone()),
            None => control
                .as_ref()
                .map(|position| position.cluster_id)
                .or(cluster)
                .map(|cluster| {
                    std::sync::Arc::new(auth::authority::NodeSigner::new(cluster, &seed))
                }),
        };
        let cluster_ca = crate::enrollment::local_pin(cfg)?;
        // The host refreshes its own certificate before the local agent sees
        // the decision. Remote members can also learn a successor on the old
        // tunnel before it closes. Neither may act on a snapshot until the
        // active pin matches the control head.
        if cfg.primary.is_none()
            && let Some(local) = cluster_ca
            && let Some(position) = &control
            && position.state.cluster_identity.value.cluster_ca_fingerprint != local
            && !position.history.retired_ca_fingerprints.contains(&local)
        {
            return Err("stored CA conflicts with control policy".into());
        }
        Ok(Self {
            db,
            trust,
            control,
            cluster_ca,
            entities,
            signer,
            authority,
            inventory: None,
            sent_version: 0,
            seed,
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
        for series in [SNAPSHOT, CORE, CURSOR, CUSTODY] {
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
                cluster, &self.seed,
            )));
        }
        Ok(())
    }

    pub(crate) fn control(&self) -> Result<&control::Verified> {
        self.control
            .as_ref()
            .ok_or_else(|| "missing control history".into())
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
        let pin = self.trust.checkpoint.as_ref();
        let mut writes = (sequence.first.0..).zip(&sequence.writes);
        let mut position = match position {
            Some(position) => {
                if let Some(stated) = &sequence.checkpoint
                    && pin.is_none_or(|pin| control::checkpoint_digest(stated) != pin.digest)
                {
                    return Err("control sequence starts at a checkpoint that is not pinned".into());
                }
                position
            }
            None => {
                let cluster = self.signer.as_ref().map(|signer| &signer.tenant);
                let (position, key, row) = anchor(cluster, pin, sequence, &mut writes)?;
                tx.put(CONTROL, key.to_be_bytes(), row);
                position
            }
        };
        for (control_seq, write) in writes {
            let key = u64::from(control_seq).to_be_bytes();
            if control_seq > position.control_seq {
                position = follow(&position, control_seq, write)?;
                tx.put(CONTROL, key, write.encoded());
                continue;
            }
            match tx.get(&self.db, CONTROL, &key)? {
                Some(stored) if stored == write.encoded() => {}
                Some(_) => return Err("conflicting control history".into()),
                None => {
                    return Err("control sequence does not start at the pinned checkpoint".into());
                }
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
        self.commit_control(sequence, None)?;
        self.check_active_ca()
    }

    // Install the whole certificate and its authenticated pin at one MatDB root.
    // The PEM files are compatibility copies, repaired from this record at boot.
    pub(crate) fn install_certificate(
        &mut self,
        sequence: &ControlSequence,
        certificate: &NodeCertificate,
    ) -> Result<()> {
        let pin = application::pki::fingerprint(&certificate.ca_certificate)
            .ok_or("invalid cluster CA")?;
        if certificate.node_id != self.node {
            return Err("certificate names another node".into());
        }
        self.commit_control(sequence, Some((certificate, pin)))?;
        self.cluster_ca = Some(pin);
        Ok(())
    }

    pub(crate) fn refresh_local_ca(&mut self, cfg: &Config) -> Result<()> {
        self.cluster_ca = crate::enrollment::local_pin(cfg)?;
        Ok(())
    }

    pub(crate) fn ca_changed(&self) -> bool {
        match (&self.control, self.cluster_ca) {
            (Some(position), Some(local)) => {
                position.state.cluster_identity.value.cluster_ca_fingerprint != local
            }
            _ => false,
        }
    }

    pub(crate) fn check_active_ca(&self) -> Result<()> {
        if self.ca_changed() {
            return Err("cluster CA changed, reconnect with a new certificate".into());
        }
        Ok(())
    }

    fn commit_control(
        &mut self,
        sequence: &ControlSequence,
        certificate: Option<(&NodeCertificate, [u8; 32])>,
    ) -> Result<()> {
        let mut tx = Batch::default();
        let position = self.accept(&mut tx, self.control.clone(), sequence)?;
        let last = u64::from(sequence.first.0) + sequence.writes.len() as u64;
        if last != u64::from(position.control_seq) + 1 {
            return Err("control sequence omits accepted control history".into());
        }
        if let Some((certificate, pin)) = certificate {
            if position.state.cluster_identity.value.cluster_ca_fingerprint != pin {
                return Err("certificate does not match control policy".into());
            }
            tx.put(MEMBERSHIP, [0], certificate.encoded());
        }
        self.db.commit(tx)?;
        self.control = Some(position);
        Ok(())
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
            (None, None) if self.cluster_ca.is_none() => Ok(()),
            (Some(known), Some(replayed)) if known.control_head == replayed.control_head => {
                self.check_active_ca()
            }
            _ => Err("replay omits accepted control history".into()),
        }
    }

    // The leader compares the control head in effect at the block of the
    // cursor. The store can hold later decisions than its replay reached.
    pub(crate) fn redacted_cursor(&self) -> Result<Option<datamodel::protocols::RedactedCursor>> {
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
        Ok(Some(datamodel::protocols::RedactedCursor {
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
            .and_then(|seq| seq.try_into().ok())
            .ok_or("invalid cursor")?;
        Ok(u64::from_be_bytes(seq))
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
        if self.authority.is_some() {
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
        if self.authority.is_some() {
            return Ok(None);
        }
        let Some(row) = self.db.get(SNAPSHOT, &[0])? else {
            return Ok(None);
        };
        let (entities, mut snapshot): (bool, Value) = serde_json::from_slice(&row)?;
        if self.entities && !entities {
            return Ok(None);
        }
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
            sequence.first = EntityVersion(checkpoint.control_seq.0 + 1);
            sequence.checkpoint = Some(checkpoint);
        } else if control_seq <= u64::from(through) {
            sequence.writes.push(
                ControlWrite::decode(&row.bytes).map_err(|_| "invalid stored control history")?,
            );
        }
    }
    Ok(Some(sequence))
}

/// The anchor of a sequence under the pins of a worker, with its row of
/// series `CONTROL`: genesis under the cluster ID, or the checkpoint beside
/// the sequence under the pinned digest.
fn anchor<'a>(
    cluster: Option<&[u8; 32]>,
    pin: Option<&CheckpointPin>,
    sequence: &'a ControlSequence,
    writes: &mut impl Iterator<Item = (u32, &'a ControlWrite)>,
) -> Result<(control::Verified, u64, Vec<u8>)> {
    match (pin, &sequence.checkpoint) {
        (None, None) => {
            let (first, founding) = writes.next().ok_or("the control sequence is empty")?;
            if first != 1 {
                return Err("control sequence does not start at genesis".into());
            }
            let founded = match cluster {
                Some(id) => control::genesis_pinned(&founding.changes, &founding.signatures, id)?,
                None => control::genesis(&founding.changes, &founding.signatures)?,
            };
            Ok((founded, 1, founding.encoded()))
        }
        (Some(pin), Some(stated)) => {
            let position = control::resume(stated.clone(), &pin.digest)?;
            if position.control_seq != pin.control_seq.0 {
                return Err("control checkpoint is not at the pinned sequence number".into());
            }
            if cluster.is_some_and(|id| *id != position.cluster_id) {
                return Err("the pinned checkpoint is of another cluster".into());
            }
            Ok((position, 0, stated.encoded()))
        }
        (Some(_), None) => Err("control sequence does not start at the pinned checkpoint".into()),
        (None, Some(_)) => Err("control sequence starts at a checkpoint that is not pinned".into()),
    }
}

fn follow(
    position: &control::Verified,
    control_seq: u32,
    write: &ControlWrite,
) -> Result<control::Verified> {
    control::accept(
        position,
        control_seq,
        &write.changes,
        &write.signatures,
        auth::vault::verify_control_key,
    )
    .map_err(|error| match error {
        control::Error::Stale => "control history gap".into(),
        error => error.into(),
    })
}

/// The position that a sequence leads to from the pins of a worker.
/// `reached` sees the anchor and the position after each write.
pub(crate) fn verify(
    cluster: Option<&[u8; 32]>,
    pin: Option<&CheckpointPin>,
    sequence: &ControlSequence,
    mut reached: impl FnMut(&control::Verified),
) -> Result<control::Verified> {
    let mut writes = (sequence.first.0..).zip(&sequence.writes);
    let (mut position, ..) = anchor(cluster, pin, sequence, &mut writes)?;
    reached(&position);
    for (control_seq, write) in writes {
        position = follow(&position, control_seq, write)?;
        reached(&position);
    }
    Ok(position)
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
