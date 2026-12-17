//! The history a Go primary keeps in `primary.db`, read as it is stored:
//! blocks, the events of each stream and the entity each mutation states.
use crate::{Result, schema};
use prost::Message;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

/// The storage format of the Go primary this crate reads.
pub const FORMAT: i64 = 8;

/// Blocks read in one query.
const PAGE: i64 = 256;

const EVENTS: &str = "SELECT e.block_seq, e.write_seq, e.author_kind, e.author, e.session_kind, \
    e.session_id, e.author_time, e.operation_group, m.entity_type, m.entity_id, m.kind, \
    m.version, m.source_id, m.payload \
    FROM {stream}_write_events e \
    LEFT JOIN {stream}_write_event_mutations m ON m.write_seq = e.write_seq \
    WHERE e.block_seq > ?1 AND e.block_seq <= ?2 ORDER BY e.write_seq, m.idx";

#[derive(Debug)]
pub struct Block {
    pub seq: i64,
    pub time: i64,
    pub core: Vec<Event>,
    pub reported: Vec<Event>,
}

#[derive(Debug)]
pub struct Event {
    pub author_kind: i64,
    pub author: u64,
    pub session: Option<Session>,
    pub author_time: i64,
    pub group: i64,
    pub mutations: Vec<Mutation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    User(u64),
    Agent(u64),
    Instance(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Create,
    Update,
    Delete,
    Clone,
}

#[derive(Debug)]
pub struct Mutation {
    /// The tag of the entity in `CoreEntity`.
    pub entity_type: u32,
    pub entity_id: u64,
    pub kind: Kind,
    pub version: u32,
    /// Of a clone alone.
    pub source_id: u64,
    /// None for a delete. The id inside the value is not stored: the id of
    /// the entity is `entity_id`.
    pub value: Option<schema::core_entity::Value>,
}

#[derive(Debug)]
pub struct Source {
    db: Connection,
}

impl Source {
    /// Opens the store read-only. The Go primary can start on it again.
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let format: i64 =
            db.query_row("SELECT version FROM format_version WHERE id = 1", [], |r| {
                r.get(0)
            })?;
        if format != FORMAT {
            return Err(
                format!("the store of the Go primary is in format {format}, not {FORMAT}").into(),
            );
        }
        Ok(Self { db })
    }

    pub fn last_block(&self) -> Result<i64> {
        Ok(self
            .db
            .query_row("SELECT COALESCE(MAX(block_seq), 0) FROM blocks", [], |r| {
                r.get(0)
            })?)
    }

    /// The node that holds the primary role, which the Go primary numbers 0.
    pub fn primary_node(&self) -> Result<u64> {
        let id: i64 = self.db.query_row(
            "SELECT id FROM nodes WHERE EXISTS (SELECT 1 FROM json_each(roles) WHERE value = 0) \
             ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )?;
        Ok(id.try_into()?)
    }

    /// The founding record the Go primary prepared, as it stored it.
    pub(crate) fn founding_record(&self) -> Result<Option<Vec<u8>>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .db
            .query_row(
                "SELECT data_blob FROM migration_founding WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// The wrap and the nonce of the keyslot of one kind that a node holds.
    pub(crate) fn keyslot(&self, kind: i64, node: u64) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .db
            .query_row(
                "SELECT wrapped_smk, nonce FROM secret_keyslots WHERE kind = ? AND node_id = ?",
                (kind, i64::try_from(node)?),
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// The next id the Go primary gives an entity of each type.
    pub(crate) fn next_ids(&self) -> Result<Vec<(u32, u64)>> {
        let mut rows = self
            .db
            .prepare("SELECT entity_type, next FROM entity_ids ORDER BY entity_type")?;
        let ids = rows
            .query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// The signing key each node stated for the new chain.
    pub(crate) fn node_keys(&self) -> Result<std::collections::BTreeMap<u64, [u8; 32]>> {
        let mut rows = self
            .db
            .prepare("SELECT node_id, signing_public_key FROM migration_node_keys")?;
        let mut keys = std::collections::BTreeMap::new();
        for row in rows.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))? {
            let (node, key) = row?;
            let key = key
                .try_into()
                .map_err(|_| format!("node {node} stated an invalid signing key"))?;
            keys.insert(node.try_into()?, key);
        }
        Ok(keys)
    }

    /// The storage keys of the asset contents the archive holds.
    pub fn archived_assets(&self) -> Result<Vec<String>> {
        let mut rows = self
            .db
            .prepare("SELECT id FROM asset_store WHERE remote_status = 1")?;
        let keys = rows
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(keys)
    }

    /// Calls `visit` with each block up to `last`, in order.
    pub fn blocks(&self, last: i64, mut visit: impl FnMut(Block) -> Result<()>) -> Result<()> {
        let mut after = 0;
        while after < last {
            let upto = last.min(after + PAGE);
            for block in self.page(after, upto)? {
                let seq = block.seq;
                visit(block).map_err(|e| format!("source block {seq}: {e}"))?;
            }
            after = upto;
        }
        Ok(())
    }

    fn page(&self, after: i64, upto: i64) -> Result<Vec<Block>> {
        let mut rows = self.db.prepare(
            "SELECT block_seq, time FROM blocks WHERE block_seq > ?1 AND block_seq <= ?2 \
             ORDER BY block_seq",
        )?;
        let mut blocks = rows
            .query_map([after, upto], |r| {
                Ok(Block {
                    seq: r.get(0)?,
                    time: r.get(1)?,
                    core: vec![],
                    reported: vec![],
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for stream in ["core", "reported"] {
            let mut rows = self.db.prepare(&EVENTS.replace("{stream}", stream))?;
            let mut rows = rows.query([after, upto])?;
            let mut held = None;
            while let Some(row) = rows.next()? {
                let (seq, write): (i64, i64) = (row.get(0)?, row.get(1)?);
                let block = blocks
                    .iter_mut()
                    .find(|b| b.seq == seq)
                    .ok_or_else(|| format!("{stream} event {write}: block {seq} is missing"))?;
                let events = if stream == "core" {
                    &mut block.core
                } else {
                    &mut block.reported
                };
                if held != Some(write) {
                    held = Some(write);
                    let id = unsigned(row, 5)?;
                    events.push(Event {
                        author_kind: row.get(2)?,
                        author: unsigned(row, 3)?,
                        session: match row.get::<_, i64>(4)? {
                            1 => Some(Session::User(id)),
                            2 => Some(Session::Agent(id)),
                            3 => Some(Session::Instance(id)),
                            _ => None,
                        },
                        author_time: row.get(6)?,
                        group: row.get(7)?,
                        mutations: vec![],
                    });
                }
                let Some(entity_type) = row.get::<_, Option<u32>>(8)? else {
                    continue;
                };
                let mutation = mutation(entity_type, row)
                    .map_err(|e| format!("{stream} event {write}: {e}"))?;
                events.last_mut().unwrap().mutations.push(mutation);
            }
        }
        Ok(blocks)
    }
}

// SQLite holds an id as a signed integer.
fn unsigned(row: &rusqlite::Row<'_>, column: usize) -> Result<u64> {
    Ok(row.get::<_, i64>(column)?.try_into()?)
}

fn mutation(entity_type: u32, row: &rusqlite::Row<'_>) -> Result<Mutation> {
    let entity_id = unsigned(row, 9)?;
    let kind = match row.get::<_, i64>(10)? {
        1 => Kind::Create,
        2 => Kind::Update,
        3 => Kind::Delete,
        5 => Kind::Clone,
        kind => {
            return Err(format!("type {entity_type} id {entity_id}: unknown kind {kind}").into());
        }
    };
    let source_id = unsigned(row, 12)?;
    if (source_id != 0) != (kind == Kind::Clone) {
        return Err(
            format!("type {entity_type} id {entity_id}: source {source_id} of {kind:?}").into(),
        );
    }
    let value = match kind {
        Kind::Delete => None,
        _ => {
            let payload: Vec<u8> = row.get(13)?;
            let value = schema::CoreEntity::decode(payload.as_slice())?
                .value
                .ok_or_else(|| format!("type {entity_type} id {entity_id}: empty entity"))?;
            Some(value)
        }
    };
    Ok(Mutation {
        entity_type,
        entity_id,
        kind,
        version: row.get(11)?,
        source_id,
        value,
    })
}
