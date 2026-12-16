//! One database per node. The full desired snapshot is replaced atomically
//! before its sequence can be acknowledged to the primary.
use crate::{Config, Result};
use datamodel::{
    Record,
    entities::core::ControlRecord,
    protocols::ReplayBatch,
    wire::{CoreStreamFrame, WriteStreamOpening},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) struct Store {
    pub(crate) db: Connection,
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
            (Some(policy), None) => {
                let seed = auth::credentials::Credential(std::fs::read(
                    cfg.data.join("member/signing.key"),
                )?);
                if seed.0.len() != 32 {
                    return Err("invalid worker signing key".into());
                }
                Some(std::sync::Arc::new(auth::authority::NodeSigner::new(
                    policy.tenant,
                    seed,
                )))
            }
        };
        let entities = entities || authority.is_some();
        let mut db = Connection::open(cfg.data.join("worker.sqlite"))?;
        db.execute_batch("
           PRAGMA journal_mode=WAL;
           PRAGMA synchronous=FULL;
           CREATE TABLE IF NOT EXISTS custody_records (
               node INTEGER NOT NULL, kind INTEGER NOT NULL, id INTEGER NOT NULL, body BLOB NOT NULL, PRIMARY KEY(node,kind,id));
           CREATE TABLE IF NOT EXISTS custody_material (
               node INTEGER NOT NULL, id INTEGER NOT NULL, context BLOB NOT NULL, sealed BLOB NOT NULL, PRIMARY KEY(node,id));
           CREATE TABLE IF NOT EXISTS control_history (
               node INTEGER NOT NULL, epoch INTEGER NOT NULL, record BLOB NOT NULL, PRIMARY KEY(node,epoch));
           CREATE TABLE IF NOT EXISTS core_cursor (node INTEGER PRIMARY KEY, through INTEGER NOT NULL);
           CREATE TABLE IF NOT EXISTS core_frames (
               node INTEGER NOT NULL, seq INTEGER NOT NULL, frame BLOB NOT NULL, PRIMARY KEY(node,seq));
           CREATE TABLE IF NOT EXISTS snapshot (node INTEGER PRIMARY KEY, data BLOB NOT NULL);
           CREATE TABLE IF NOT EXISTS inputs (
               node INTEGER NOT NULL, kind INTEGER NOT NULL, id INTEGER NOT NULL, version INTEGER NOT NULL, sealed BLOB NOT NULL,
               PRIMARY KEY(node,kind,id,version));
           CREATE TABLE IF NOT EXISTS reports (
               node INTEGER NOT NULL, instance INTEGER NOT NULL, version INTEGER NOT NULL, body BLOB NOT NULL,
               PRIMARY KEY(node,instance,version));
        ")?;
        // Old cursors covered sparse frames with a different payload encoding.
        // Rebuild those indexes from genesis, retaining key material and pins.
        match db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? {
            0 => {
                let tx = db.transaction()?;
                tx.execute_batch(
                    "DELETE FROM core_frames;
                     DELETE FROM core_cursor;
                     DELETE FROM custody_records;
                     ALTER TABLE snapshot ADD COLUMN entities INTEGER NOT NULL DEFAULT 0;
                     PRAGMA user_version=1;",
                )?;
                tx.commit()?;
            }
            1 => {}
            _ => return Err("unsupported worker database version".into()),
        }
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
        let mut q = self
            .db
            .prepare("SELECT body FROM custody_records WHERE node=? AND kind=? ORDER BY id")?;
        let mut rows = q.query(params![self.node, kind as u32])?;
        let mut result = vec![];
        while let Some(row) = rows.next()? {
            result.push(
                T::decode(row.get_ref(0)?.as_blob()?)
                    .map_err(|_| "invalid local custody record")?,
            );
        }
        Ok(result)
    }

    /// Pin genesis on first contact over the enrolled mTLS connection.
    /// Projection and redacted history advance at independent rates during
    /// a mode change. Neither can replace an already accepted decision.
    fn accept_control(
        tx: &rusqlite::Transaction<'_>,
        node: u64,
        record: &ControlRecord,
    ) -> Result<()> {
        let read = |epoch: u64| -> Result<Option<ControlRecord>> {
            let raw: Option<Vec<u8>> = tx
                .query_row(
                    "SELECT record FROM control_history WHERE node=? AND epoch=?",
                    params![node, epoch],
                    |row| row.get(0),
                )
                .optional()?;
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
            (record.statement.digest(), None)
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
        tx.execute(
            "INSERT INTO control_history VALUES(?,?,?)",
            params![node, epoch, record.encoded()],
        )?;
        Ok(())
    }
    pub(crate) fn save_control(&mut self, records: &[ControlRecord], snapshot: bool) -> Result<()> {
        if !snapshot && records.is_empty() {
            return Ok(());
        }
        let tx = self.db.transaction()?;
        for r in records {
            Self::accept_control(&tx, self.node, r)?;
        }
        let latest: u64 = tx.query_row(
            "SELECT MAX(epoch) FROM control_history WHERE node=?",
            [self.node],
            |row| row.get(0),
        )?;
        if records.last().map(|r| r.statement.sequence.0) != Some(latest)
            || snapshot && records.len() as u64 != latest
        {
            return Err("projection omits accepted control history".into());
        }
        tx.commit()?;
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
            .query_row(
                "SELECT through FROM core_cursor WHERE node=?",
                [self.node],
                |row| row.get(0),
            )
            .optional()?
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
        let mut query = self
            .db
            .prepare("SELECT seq,frame FROM core_frames WHERE node=? ORDER BY seq")?;
        let mut rows = query.query([self.node])?;
        let mut cursor = 0u64;
        while let Some(row) = rows.next()? {
            let frame = CoreStreamFrame::decode(row.get_ref(1)?.as_blob()?)
                .map_err(|_| "invalid stored core frame")?;
            if cursor.checked_add(1) != Some(frame.block_seq)
                || frame.block_seq != row.get::<_, u64>(0)?
            {
                return Err("inconsistent stored core history".into());
            }
            accept(&frame)?;
            cursor = frame.block_seq;
        }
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
        let tx = self.db.transaction()?;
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
                if m.header.kind == MutationKind::Delete {
                    tx.execute(
                        "DELETE FROM custody_records WHERE node=? AND kind=? AND id=?",
                        params![self.node, kind, m.header.entity_id],
                    )?;
                } else {
                    let body = m.payload.as_deref().ok_or("missing core custody record")?;
                    if kind == EntityType::ControlRecord as u32 {
                        Self::accept_control(
                            &tx,
                            self.node,
                            &ControlRecord::decode(body)
                                .map_err(|_| "invalid redacted control record")?,
                        )?;
                    }
                    tx.execute(
                        "INSERT OR REPLACE INTO custody_records VALUES (?,?,?,?)",
                        params![self.node, kind, m.header.entity_id, body],
                    )?;
                }
            }
            tx.execute(
                "INSERT INTO core_frames VALUES (?,?,?)",
                params![self.node, frame.block_seq, frame.encoded()],
            )?;
        }
        if cursor != through {
            return Err("core frames do not reach the advertised block".into());
        }
        tx.execute(
            "INSERT OR REPLACE INTO core_cursor VALUES (?,?)",
            params![self.node, through],
        )?;
        tx.commit()?;
        Ok(changed)
    }

    pub(crate) fn inputs(&self) -> Result<Value> {
        let mut query = self.db.prepare("SELECT sealed FROM inputs WHERE node=?")?;
        let mut rows = query.query([self.node])?;
        let mut result = vec![];
        while let Some(row) = rows.next()? {
            result.push(serde_json::from_slice(row.get_ref(0)?.as_blob()?)?);
        }
        Ok(Value::Array(result))
    }

    pub(crate) fn save_input(&self, sealed: &Value) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO inputs VALUES(?,?,?,?,?)",
            params![
                self.node,
                sealed["Kind"].as_i64(),
                sealed["RefID"].as_i64(),
                sealed["RefVersion"].as_i64(),
                serde_json::to_vec(sealed)?
            ],
        )?;
        Ok(())
    }

    pub(crate) fn drop_input(&self, [kind, id, version]: [i64; 3]) -> Result<()> {
        self.db.execute(
            "DELETE FROM inputs WHERE node=? AND kind=? AND id=? AND version=?",
            params![self.node, kind, id, version],
        )?;
        Ok(())
    }

    pub(crate) fn evict(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM inputs WHERE node=?", [self.node])?;
        tx.execute("DELETE FROM reports WHERE node=?", [self.node])?;
        tx.execute("DELETE FROM custody_records WHERE node=?", [self.node])?;
        tx.execute("DELETE FROM custody_material WHERE node=?", [self.node])?;
        tx.execute("DELETE FROM control_history WHERE node=?", [self.node])?;
        tx.execute("DELETE FROM core_frames WHERE node=?", [self.node])?;
        tx.execute("DELETE FROM core_cursor WHERE node=?", [self.node])?;
        tx.execute("DELETE FROM snapshot WHERE node=?", [self.node])?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn snapshot(&self, desired: &Value) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO snapshot(node,data,entities) VALUES(?,?,?)",
            params![self.node, serde_json::to_vec(desired)?, self.entities],
        )?;
        Ok(())
    }

    pub(crate) fn stored(&self) -> Result<Option<Value>> {
        // The cached rendering alone has no provenance. Reconstruct it
        // from authenticated history and matching bodies after reconnect.
        if self.authority.is_some() {
            return Ok(None);
        }
        let row: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT data FROM snapshot WHERE node=? AND (entities=1 OR ?=0)",
                params![self.node, self.entities],
                |r| r.get(0),
            )
            .optional()?;
        let Some(row) = row else { return Ok(None) };
        let mut snapshot: Value = serde_json::from_slice(&row)?;
        // A cached snapshot may start existing instances but cannot
        // authorize a volume sweep or start an ACME order.
        snapshot["proxy"] = crate::VERSION.into();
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
    pub(crate) fn resume(&mut self, opening: WriteStreamOpening) -> Result<()> {
        self.heads.clear();
        self.heads.insert(0, opening.node_status_version);
        for w in opening.status_watermarks {
            self.heads.insert(w.instance_id, w.version);
        }
        let tx = self.db.transaction()?;
        for (instance, v) in &self.heads {
            tx.execute(
                "DELETE FROM reports WHERE node=? AND instance=? AND version<?",
                params![self.node, instance, v],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn latest(&self, instance: u64) -> Result<Option<Value>> {
        let row:Option<Vec<u8>>=self.db.query_row("SELECT body FROM reports WHERE node=? AND instance=? ORDER BY version DESC LIMIT 1",
            params![self.node,instance],|r|r.get(0)).optional()?;
        Ok(row.map(|v| serde_json::from_slice(&v)).transpose()?)
    }

    pub(crate) fn record(&self, instance: u64, body: &Value) -> Result<()> {
        let prev:Option<(u32,Vec<u8>)>=self.db.query_row(
            "SELECT version,body FROM reports WHERE node=? AND instance=? ORDER BY version DESC LIMIT 1",
            params![self.node,instance],|row|Ok((row.get(0)?,row.get(1)?))).optional()?;
        let bytes = serde_json::to_vec(body)?;
        let head = self.heads.get(&instance).copied().unwrap_or_default();
        let mut seq = head;
        if let Some((version, data)) = prev {
            if version >= head && data == bytes {
                return Ok(());
            }
            seq = seq.max(version);
        }
        self.db.execute(
            "INSERT INTO reports VALUES(?,?,?,?)",
            params![self.node, instance, seq + 1, bytes],
        )?;
        Ok(())
    }

    pub(crate) fn pending(&self, instance: u64) -> Result<Vec<(u32, Value)>> {
        let held = self.heads.get(&instance).copied().unwrap_or_default();
        let mut query=self.db.prepare("SELECT version,body FROM reports WHERE node=? AND instance=? AND version>? ORDER BY version")?;
        let mut rows = query.query(params![self.node, instance, held])?;
        let mut result = vec![];
        while let Some(row) = rows.next()? {
            result.push((
                row.get(0)?,
                serde_json::from_slice(row.get_ref(1)?.as_blob()?)?,
            ));
        }
        Ok(result)
    }

    pub(crate) fn accepted(&mut self, instance: u64, version: u32) -> Result<()> {
        self.heads.insert(instance, version);
        self.db.execute(
            "DELETE FROM reports WHERE node=? AND instance=? AND version<?",
            params![self.node, instance, version],
        )?;
        Ok(())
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
