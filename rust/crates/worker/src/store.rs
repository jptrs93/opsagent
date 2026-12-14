//! One database per node. The full desired snapshot is replaced atomically
//! before its sequence can be acknowledged to the primary.
use crate::{Config, Result};
use datamodel::wire::WriteStreamOpening;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) struct Store {
    db: Connection,
    pub(crate) node: u64,
    heads: BTreeMap<u64, u32>,
    pub(crate) facts: Option<Value>,
    pub(crate) activated: bool,
}

impl Store {
    pub(crate) fn open(cfg: &Config, node: u64) -> Result<Self> {
        let db = Connection::open(cfg.data.join("worker.sqlite"))?;
        db.execute_batch("
           PRAGMA journal_mode=WAL;
           PRAGMA synchronous=FULL;
           CREATE TABLE IF NOT EXISTS snapshot (node INTEGER PRIMARY KEY, data BLOB NOT NULL);
           CREATE TABLE IF NOT EXISTS inputs (
               node INTEGER NOT NULL, kind INTEGER NOT NULL, id INTEGER NOT NULL, version INTEGER NOT NULL, sealed BLOB NOT NULL,
               PRIMARY KEY(node,kind,id,version));
           CREATE TABLE IF NOT EXISTS reports (
               node INTEGER NOT NULL, instance INTEGER NOT NULL, version INTEGER NOT NULL, body BLOB NOT NULL,
               PRIMARY KEY(node,instance,version));
        ")?;
        Ok(Self {
            db,
            node,
            heads: BTreeMap::new(),
            facts: None,
            activated: false,
        })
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
        tx.execute("DELETE FROM snapshot WHERE node=?", [self.node])?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn snapshot(&self, desired: &Value) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO snapshot VALUES(?,?)",
            params![self.node, serde_json::to_vec(desired)?],
        )?;
        Ok(())
    }

    pub(crate) fn stored(&self) -> Result<Option<Value>> {
        let row: Option<Vec<u8>> = self
            .db
            .query_row("SELECT data FROM snapshot WHERE node=?", [self.node], |r| {
                r.get(0)
            })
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
