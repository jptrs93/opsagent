//! One database per node. The full desired snapshot is replaced atomically
//! before its sequence can be acknowledged to the primary.
use crate::{Config, Result};
use datamodel::{
    Record,
    entities::core::ControlRecord,
    protocols::ReplayBatch,
    wire::{CoreStreamFrame, WriteStreamOpening},
};
use serde_json::Value;
use std::collections::BTreeMap;
use worker_store::{Batch, Shared, series::*};

pub(crate) struct Store {
    pub(crate) db: Shared,
    pub(crate) entities: bool,
    pub(crate) signer: Option<std::sync::Arc<auth::authority::NodeSigner>>,
    pub(crate) authority: Option<engine::verifier::AuthorityPolicy>,
    pub(crate) inventory: Option<datamodel::entities::core::KeyMaterialStatus>,
    pub(crate) sent_version: u32,
    pub(crate) custody_path: std::path::PathBuf,
    pub(crate) node: u64,
    heads: BTreeMap<u64, u32>,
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
        let authority = authority_policy(&cfg.data)?;
        let signer = match (&authority, &cfg.primary) {
            (None, _) => None,
            (Some(policy), Some(primary)) => {
                if primary.tenant != policy.tenant {
                    return Err("local worker genesis mismatch".into());
                }
                Some(primary.clone())
            }
            (Some(policy), None) => Some(Self::member_signer(cfg, policy.tenant)?),
        };
        let entities = entities || authority.is_some();
        let db = Shared::open(&cfg.data, node)?;
        Ok(Self {
            db,
            entities,
            signer,
            authority,
            inventory: None,
            sent_version: 0,
            custody_path: cfg.data.join("member/custody.key"),
            node,
            heads: BTreeMap::new(),
            facts: None,
            activated: false,
        })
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

    fn member_signer(
        cfg: &Config,
        tenant: [u8; 32],
    ) -> Result<std::sync::Arc<auth::authority::NodeSigner>> {
        let seed =
            auth::credentials::Credential(std::fs::read(cfg.data.join("member/signing.key"))?);
        if seed.0.len() != 32 {
            return Err("invalid worker signing key".into());
        }
        Ok(std::sync::Arc::new(auth::authority::NodeSigner::new(
            tenant, seed,
        )))
    }

    /// Projection-only workers learn genesis over the enrolled member tunnel.
    /// Use that same tenant for the endorsement and the workload's proof.
    pub(crate) fn instance_signer(
        &self,
        cfg: &Config,
    ) -> Result<std::sync::Arc<auth::authority::NodeSigner>> {
        if let Some(signer) = self.signer.as_ref().or(cfg.primary.as_ref()) {
            return Ok(signer.clone());
        }
        let genesis = self
            .db
            .get(CONTROL, &1u64.to_be_bytes())?
            .ok_or("missing control genesis")?;
        let record = ControlRecord::decode(&genesis).map_err(|_| "invalid control genesis")?;
        Self::member_signer(cfg, record.statement.digest())
    }

    /// Pin genesis on first contact over the enrolled mTLS connection.
    /// Projection and redacted history advance at independent rates during
    /// a mode change. Neither can replace an already accepted decision.
    fn accept_control(&self, tx: &mut Batch, record: &ControlRecord) -> Result<()> {
        let read = |epoch: u64| -> Result<Option<ControlRecord>> {
            let raw = tx.get(&self.db, CONTROL, &epoch.to_be_bytes())?;
            raw.map(|bytes| {
                ControlRecord::decode(&bytes).map_err(|_| "invalid control history".into())
            })
            .transpose()
        };
        let epoch = record.statement.sequence.0;
        if let Some(old) = read(epoch)? {
            if old.statement != record.statement {
                return Err("conflicting control history".into());
            }
            return Ok(());
        }
        let (id, previous) = if epoch == 1 {
            (
                self.authority
                    .as_ref()
                    .map_or_else(|| record.statement.digest(), |p| p.tenant),
                None,
            )
        } else {
            let first = read(1)?.ok_or("missing control genesis")?;
            let previous = read(epoch.checked_sub(1).ok_or("invalid control epoch")?)?
                .ok_or("control history gap")?;
            (first.statement.digest(), Some(previous.statement))
        };
        datamodel::control::verify_record(
            &id,
            previous.as_ref(),
            record,
            auth::vault::valid_signature,
        )?;
        tx.put(CONTROL, epoch.to_be_bytes(), record.encoded());
        Ok(())
    }
    pub(crate) fn save_control(&mut self, records: &[ControlRecord], snapshot: bool) -> Result<()> {
        if !snapshot && records.is_empty() {
            return Ok(());
        }
        let mut tx = Batch::default();
        let mut latest = self
            .db
            .last(CONTROL, &[])?
            .map(|r| u64::from_be_bytes(r.key.try_into().unwrap()))
            .unwrap_or_default();
        for r in records {
            self.accept_control(&mut tx, r)?;
            latest = latest.max(r.statement.sequence.0);
        }
        if records.last().map(|r| r.statement.sequence.0) != Some(latest)
            || snapshot && records.len() as u64 != latest
        {
            return Err("projection omits accepted control history".into());
        }
        self.db.commit(tx)?;
        Ok(())
    }

    pub(crate) fn redacted_cursor(&self) -> Result<Option<datamodel::protocols::RedactedCursor>> {
        use datamodel::{entities::core::*, operations::EntityType};
        let through = self.core_cursor()?;
        if through == 0 {
            return Ok(None);
        }
        let record = self
            .custody_records::<ControlRecord>(EntityType::ControlRecord)?
            .pop()
            .ok_or("missing redacted control history")?;
        Ok(Some(datamodel::protocols::RedactedCursor {
            block_seq: PositiveU64(through),
            control_hash: record.statement.digest(),
        }))
    }
    pub(crate) fn core_cursor(&self) -> Result<u64> {
        Ok(self
            .db
            .get(CURSOR, &[0])?
            .map(|b| {
                b.try_into()
                    .map(u64::from_be_bytes)
                    .map_err(|_| "invalid cursor")
            })
            .transpose()?
            .unwrap_or(0))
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
            let frame =
                CoreStreamFrame::decode_cached(bytes).map_err(|_| "invalid stored core frame")?;
            if cursor.checked_add(1) != Some(frame.block_seq)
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
        for frame in frames {
            if cursor.checked_add(1) != Some(frame.block_seq) {
                return Err("noncontiguous core frame".into());
            }
            cursor = frame.block_seq;
            for m in frame.events.iter().flat_map(|event| &event.mutations) {
                use datamodel::{block::MutationKind, operations::EntityType};
                let kind = m.header.entity_type;
                let own_node = kind == EntityType::Node as u32 && m.header.entity_id == self.node;
                if !own_node
                    && ![
                        EntityType::CustodyAssignment,
                        EntityType::CustodialKey,
                        EntityType::CustodianPair,
                        EntityType::SystemConfig,
                        EntityType::RootKey,
                        EntityType::ControlRecord,
                    ]
                    .iter()
                    .any(|&t| t as u32 == kind)
                {
                    continue;
                }
                changed = true;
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
                    if kind == EntityType::ControlRecord as u32 {
                        self.accept_control(
                            &mut tx,
                            &ControlRecord::decode(body)
                                .map_err(|_| "invalid redacted control record")?,
                        )?;
                    }
                    tx.put(CUSTODY, key, body.to_vec());
                }
            }
            tx.put(CORE, frame.block_seq.to_be_bytes(), frame.encoded());
        }
        if cursor != through {
            return Err("core frames do not reach the advertised block".into());
        }
        tx.put(CURSOR, [0], through.to_be_bytes().to_vec());
        self.db.commit(tx)?;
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
            INPUTS, REPORTS, CUSTODY, MATERIAL, CONTROL, CORE, CURSOR, SNAPSHOT,
        ] {
            for key in self.db.keys(series, &[])? {
                tx.delete(series, key);
            }
        }
        self.db.commit(tx)?;
        self.heads.clear();
        Ok(())
    }

    /// The leaves the node holds of itself, for a start without the feed.
    pub(crate) fn save_self(&self, leaves: &crate::state::Leaves) -> Result<()> {
        self.db.put(SNAPSHOT, [1], serde_json::to_vec(leaves)?)?;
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

    pub(crate) fn record(&self, instance: u64, body: &Value) -> Result<()> {
        let bytes = serde_json::to_vec(body)?;
        let mut seq = self.heads.get(&instance).copied().unwrap_or_default();
        if let Some((version, data)) = self.latest_report(instance)? {
            if version >= seq && data == bytes {
                return Ok(());
            }
            seq = seq.max(version);
        }
        let version = seq.checked_add(1).ok_or("report versions exhausted")?;
        let key = [instance.to_be_bytes().as_slice(), &version.to_be_bytes()].concat();
        self.db.put(REPORTS, key, bytes)?;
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

    pub(crate) fn accepted(&mut self, instance: u64, version: u32) {
        self.heads.insert(instance, version);
    }
}

fn authority_policy(data: &std::path::Path) -> Result<Option<engine::verifier::AuthorityPolicy>> {
    use std::env::{VarError, var};
    let path = data.join("member/authority");
    let (genesis, origin) = if path.try_exists()? {
        let pins = std::fs::read_to_string(path)?;
        let (genesis, origin) = pins
            .split_once('\n')
            .ok_or("invalid worker authority pins")?;
        if var("OPENDEPLOY_TRUSTED_GENESIS").is_ok_and(|v| v != genesis)
            || var("OPENDEPLOY_AUTH_ORIGIN").is_ok_and(|v| v != origin)
        {
            return Err("configured authority conflicts with signed node invite".into());
        }
        (genesis.to_owned(), origin.to_owned())
    } else {
        match var("OPENDEPLOY_TRUSTED_GENESIS") {
            Ok(id) => (id, var("OPENDEPLOY_AUTH_ORIGIN")?),
            Err(VarError::NotPresent)
                if std::env::var_os("OPENDEPLOY_AUTH_ORIGIN").is_none()
                    && std::env::var_os("OPENDEPLOY_VERIFY_INVITES").is_none() =>
            {
                return Ok(None);
            }
            Err(err) => return Err(err.into()),
        }
    };
    let tenant = hex::decode(genesis)?
        .try_into()
        .map_err(|_| "expected 32-byte genesis digest")?;
    let url = url::Url::parse(&origin)?;
    let local = url.scheme() == "http" && url.domain() == Some("localhost");
    if !(url.scheme() == "https" || local) || url.origin().ascii_serialization() != origin {
        return Err("expected a canonical HTTPS or localhost origin without path".into());
    }
    let rp_id = url
        .domain()
        .ok_or("expected DNS name for passkeys")?
        .to_owned();
    let verify_invites = match var("OPENDEPLOY_VERIFY_INVITES").as_deref() {
        Ok("1") => true,
        Ok("0") | Err(VarError::NotPresent) => false,
        _ => return Err("OPENDEPLOY_VERIFY_INVITES must be 0 or 1".into()),
    };
    Ok(Some(engine::verifier::AuthorityPolicy {
        tenant,
        origin,
        rp_id,
        verify_invites,
        allow_external_keys: false,
    }))
}
