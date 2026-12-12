use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{c_char, c_int};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use datamodel::entities::core::NonEmptyBytes;
use datamodel::storage;
use rusqlite::{Connection, FileControl, MAIN_DB, Row, ToSql, Transaction, params};

use crate::entity::{self, Element, ElementKey};
use crate::log::{Block, Log};
use crate::reads::{self, Answer, Each, Store};
use crate::retention::{Prune, Rule};

const CHECKSUM_BYTES: c_int = 8;
const ROWS_OF_A_READ: usize = 4096;

#[derive(Debug, Default)]
struct Head {
    group_hash: Option<NonEmptyBytes>,
    elements: u64,
    added: u64,
    next_entity_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Table {
    RowId,
    Keyed,
}

impl Table {
    fn written_order(self) -> &'static str {
        match self {
            Table::RowId => "rowid",
            Table::Keyed => "number",
        }
    }
}

#[derive(Debug)]
pub(crate) struct Case {
    pub(crate) synchronous: &'static str,
    pub(crate) full_sync: bool,
    pub(crate) table: Table,
    pub(crate) blocks_a_write: usize,
}

pub(crate) fn replay(
    file: &Path,
    page_bytes: u32,
    case: &Case,
    retention_days: Option<f64>,
    log: &Log,
) -> Result<(Duration, u64), Box<dyn Error>> {
    let Case {
        synchronous,
        full_sync,
        table,
        blocks_a_write,
    } = *case;
    let name = match table {
        Table::RowId => "sqlite",
        Table::Keyed => "sqlite keyed",
    };
    let order = table.written_order();
    register_checksum_vfs();
    if file.exists() {
        return Err(format!("{} exists", file.display()).into());
    }
    let mut db = Connection::open(file)?;
    let mut reserve = CHECKSUM_BYTES;
    db.file_control(Some(MAIN_DB), FileControl::ReserveBytes(&mut reserve))?;
    db.pragma_update(None, "page_size", page_bytes)?;
    db.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    db.pragma_update(None, "synchronous", synchronous)?;
    db.pragma_update(None, "fullfsync", full_sync)?;
    db.pragma_update(None, "checkpoint_fullfsync", full_sync)?;
    db.execute_batch(
        "create table root (
             id integer primary key check (id = 1),
             block_seq integer not null, epoch integer not null, time integer not null,
             core_write_seq integer not null, core_hash blob not null,
             reported_write_seq integer not null, reported_hash blob not null
         );
         create table series_head (
             entity_type integer primary key,
             group_hash blob not null, elements integer not null, next_entity_id integer not null
         );",
    )?;
    let checked: String = db.query_row("pragma checksum_verification", [], |row| row.get(0))?;
    assert_eq!(checked, "1", "the checksum of each page is on");

    let mut heads: BTreeMap<u32, Head> = BTreeMap::new();
    let mut rule = Rule::new(log, retention_days);
    let retains = rule.retains();
    let (mut time, mut pruning) = (Duration::ZERO, Duration::ZERO);
    for repeat in 0..log.repeats {
        for batch in log.batches(repeat, blocks_a_write)? {
            let batch = batch?;
            let writes = batch.chunks(blocks_a_write);
            let writes = writes.map(|blocks| (blocks, rule.due(blocks)));
            let writes: Vec<(&[Block], Vec<Prune>)> = writes.collect();
            let started = Instant::now();
            for (blocks, due) in &writes {
                pruning += write_blocks(&mut db, table, retains, &mut heads, blocks, due)?;
            }
            time += started.elapsed();
        }
    }
    db.query_row("pragma wal_checkpoint(truncate)", [], |_| Ok(()))?;
    if retains {
        println!("{name}: {}", rule.report(pruning));
    }
    let pruned = rule.pruned;

    for entity_type in log.entity_types() {
        let mut rows = db.prepare(&format!(
            "select {COLUMNS} from entity_{entity_type} order by {order}"
        ))?;
        let mut rows = rows.query([])?;
        let mut ahead = log.ahead(entity_type);
        let mut held = pruned.held_from(entity_type, 0);
        while let Some(row) = rows.next()? {
            let read = element(row)?;
            let position = held.next().expect("a row past the last element");
            let expected = ahead.element(position)?;
            assert!(read == expected, "the row of {:?}", expected.key);
        }
        assert!(
            held.next().is_none(),
            "an element of {entity_type} not read"
        );
    }
    let checked: String = db.query_row("pragma checksum_verification", [], |row| row.get(0))?;
    assert_eq!(checked, "1", "the checksum of each page is on");
    let check: String = db.query_row("pragma quick_check", [], |row| row.get(0))?;
    assert_eq!(check, "ok", "the check of every page");
    let pages: u64 = db.query_row("pragma page_count", [], |row| row.get(0))?;

    let (index, columns) = match table {
        Table::RowId => ("key", "entity_id, version"),
        Table::Keyed => ("number", "number"),
    };
    if retains && table == Table::RowId {
        println!(
            "{name}: an index by {index} made with each table, file of {} bytes with it",
            pages * u64::from(page_bytes)
        );
    } else {
        let started = Instant::now();
        for entity_type in log.entity_types() {
            db.execute_batch(&format!(
                "create index entity_{entity_type}_{index} on entity_{entity_type} ({columns})"
            ))?;
        }
        db.query_row("pragma wal_checkpoint(truncate)", [], |_| Ok(()))?;
        let with_indexes: u64 = db.query_row("pragma page_count", [], |row| row.get(0))?;
        println!(
            "{name}: an index by {index} made in {:.2?}, file of {} bytes with it",
            started.elapsed(),
            with_indexes * u64::from(page_bytes)
        );
    }
    let mut store = SqliteStore {
        db: &mut db,
        heads,
        table,
    };
    reads::run(name, &mut store, log, pruned, retains)?;
    let after: u64 = db.query_row("pragma page_count", [], |row| row.get(0))?;
    let free: u64 = db.query_row("pragma freelist_count", [], |row| row.get(0))?;
    println!("{name}: {after} pages after the prunes, {free} free");
    drop(db);
    let mut header = [0; 21];
    File::open(file)?.read_exact(&mut header)?;
    let reserved = header[20];
    assert_eq!(
        c_int::from(reserved),
        CHECKSUM_BYTES,
        "the reserved bytes of a page"
    );
    println!("{name}: {pages} pages of {page_bytes} bytes, each with a checksum");
    Ok((time, pages * u64::from(page_bytes)))
}

fn write_blocks(
    db: &mut Connection,
    table: Table,
    retains: bool,
    heads: &mut BTreeMap<u32, Head>,
    blocks: &[Block],
    due: &[Prune],
) -> rusqlite::Result<Duration> {
    let tx = db.transaction()?;
    let written = blocks.iter().flat_map(|block| &block.elements);
    for (entity_type, elements) in written {
        let entity_type = *entity_type;
        if !heads.contains_key(&entity_type) {
            tx.execute_batch(&match table {
                Table::RowId => format!(
                    "create table entity_{entity_type} (
                                 entity_id integer not null, version integer not null,
                                 metadata blob not null, value blob
                             )"
                ),
                Table::Keyed => format!(
                    "create table entity_{entity_type} (
                                 entity_id integer not null, version integer not null,
                                 number integer not null,
                                 metadata blob not null, value blob,
                                 primary key (entity_id, version, number)
                             ) without rowid"
                ),
            })?;
            if retains && table == Table::RowId {
                tx.execute_batch(&format!(
                    "create index entity_{entity_type}_key on entity_{entity_type} (entity_id, version)"
                ))?;
            }
        }
        let head = heads.entry(entity_type).or_default();
        let mut insert = tx.prepare_cached(&match table {
            Table::RowId if retains => format!(
                "insert into entity_{entity_type} (entity_id, version, rowid, metadata, value)
                 values (?1, ?2, ?3, ?4, ?5)"
            ),
            Table::RowId => {
                format!("insert into entity_{entity_type} values (?1, ?2, ?4, ?5)")
            }
            Table::Keyed => {
                format!("insert into entity_{entity_type} values (?1, ?2, ?3, ?4, ?5)")
            }
        })?;
        for element in elements {
            let value = element.body.value.as_ref().map(|value| &value.0);
            let key = &element.key;
            head.added += 1;
            insert.execute(params![
                key.entity_id,
                key.version,
                head.added,
                element.body.metadata.0,
                value
            ])?;
            head.next_entity_id = head.next_entity_id.max(key.entity_id + 1);
        }
        head.elements += elements.len() as u64;
        let hash = entity::extend_group_hash(head.group_hash.as_ref(), elements);
        tx.prepare_cached("insert or replace into series_head values (?, ?, ?, ?)")?
            .execute(params![
                entity_type,
                hash.0,
                head.elements,
                head.next_entity_id
            ])?;
        head.group_hash = Some(hash);
    }
    let started = Instant::now();
    for prune in due {
        let key: [&dyn ToSql; 2] = [&prune.key.entity_id, &prune.key.version];
        prune_rows(&tx, heads, prune.entity_type, OF_KEY, &key)?;
    }
    let pruning = started.elapsed();
    let meta = &blocks.last().expect("a block").meta;
    let seal = &meta.seal;
    tx.prepare_cached("insert or replace into root values (1, ?, ?, ?, ?, ?, ?, ?)")?
        .execute(params![
            meta.block_seq.0,
            meta.epoch,
            meta.time,
            seal.core.write_seq,
            seal.core.hash,
            seal.reported.write_seq,
            seal.reported.hash
        ])?;
    tx.commit()?;
    Ok(pruning)
}

fn prune_rows(
    tx: &Transaction<'_>,
    heads: &mut BTreeMap<u32, Head>,
    entity_type: u32,
    of: &str,
    params: &[&dyn ToSql],
) -> rusqlite::Result<()> {
    let pruned: Vec<Element> = {
        let select = format!("select {COLUMNS} from entity_{entity_type} where {of}");
        let mut rows = tx.prepare_cached(&select)?;
        let rows = rows.query_map(params, element)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let delete = format!("delete from entity_{entity_type} where {of}");
    let deleted = tx.prepare_cached(&delete)?.execute(params)?;
    assert!(deleted > 0 && deleted == pruned.len(), "a prune of a row");
    let head = heads.get_mut(&entity_type).expect("the head of a series");
    let hash = head.group_hash.as_ref().expect("the hash of an element");
    let hash = entity::reduce_group_hash(hash, &pruned);
    head.elements -= pruned.len() as u64;
    tx.prepare_cached("insert or replace into series_head values (?, ?, ?, ?)")?
        .execute(params![
            entity_type,
            hash.0,
            head.elements,
            head.next_entity_id
        ])?;
    head.group_hash = Some(hash);
    Ok(())
}

const COLUMNS: &str = "entity_id, version, metadata, value";
const OF_KEY: &str = "entity_id = ? and version = ?";

fn element(row: &Row<'_>) -> rusqlite::Result<Element> {
    let value: Option<Vec<u8>> = row.get(3)?;
    Ok(Element {
        key: ElementKey {
            entity_id: row.get(0)?,
            version: row.get(1)?,
        },
        body: storage::Element {
            metadata: NonEmptyBytes(row.get(2)?),
            value: value.map(NonEmptyBytes),
        },
    })
}

#[derive(Debug)]
struct SqliteStore<'a> {
    db: &'a mut Connection,
    heads: BTreeMap<u32, Head>,
    table: Table,
}

impl SqliteStore<'_> {
    fn rows(&self, sql: &str, params: &[&dyn ToSql]) -> Answer<Vec<Element>> {
        let mut rows = self.db.prepare_cached(sql)?;
        let rows = rows.query_map(params, element)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn pruned(&mut self, entity_type: u32, of: &str, params: &[&dyn ToSql]) -> Answer<()> {
        let tx = self.db.transaction()?;
        prune_rows(&tx, &mut self.heads, entity_type, of, params)?;
        tx.commit()?;
        Ok(())
    }
}

impl Store for SqliteStore<'_> {
    fn by_key(&mut self, entity_type: u32, key: &ElementKey) -> Answer<Option<Element>> {
        let sql = format!(
            "select {COLUMNS} from entity_{entity_type}
             where entity_id = ? and version = ? order by {order} desc limit 1",
            order = self.table.written_order()
        );
        Ok(self.rows(&sql, &[&key.entity_id, &key.version])?.pop())
    }

    fn newest(&mut self, entity_type: u32, entity_id: u64) -> Answer<Option<Element>> {
        let sql = format!(
            "select {COLUMNS} from entity_{entity_type}
             where entity_id = ? order by version desc, {order} desc limit 1",
            order = self.table.written_order()
        );
        Ok(self.rows(&sql, &[&entity_id])?.pop())
    }

    fn history(&mut self, entity_type: u32, entity_id: u64) -> Answer<Vec<Element>> {
        let order = match self.table {
            Table::RowId => "rowid",
            Table::Keyed => "version, number",
        };
        let sql = format!(
            "select {COLUMNS} from entity_{entity_type} where entity_id = ? order by {order}"
        );
        self.rows(&sql, &[&entity_id])
    }

    fn numbered_from(&mut self, entity_type: u32, number: u64) -> Answer<Vec<Element>> {
        let order = self.table.written_order();
        let sql = format!(
            "select {COLUMNS} from entity_{entity_type} where {order} >= ? order by {order}"
        );
        self.rows(&sql, &[&number])
    }

    fn every(&mut self, entity_type: u32, each: &mut Each<'_>) -> Answer<()> {
        let order = self.table.written_order();
        let sql = format!("select {COLUMNS} from entity_{entity_type} order by {order}");
        let mut rows = self.db.prepare_cached(&sql)?;
        let mut rows = rows.query([])?;
        let mut some = Vec::with_capacity(ROWS_OF_A_READ);
        while let Some(row) = rows.next()? {
            some.push(element(row)?);
            if some.len() == ROWS_OF_A_READ {
                each(std::mem::replace(
                    &mut some,
                    Vec::with_capacity(ROWS_OF_A_READ),
                ))?;
            }
        }
        each(some)
    }

    fn prune_version(&mut self, entity_type: u32, key: &ElementKey) -> Answer<()> {
        let params: [&dyn ToSql; 2] = [&key.entity_id, &key.version];
        self.pruned(entity_type, OF_KEY, &params)
    }

    fn prune_entity(&mut self, entity_type: u32, entity_id: u64) -> Answer<()> {
        self.pruned(entity_type, "entity_id = ?", &[&entity_id])
    }
}

#[allow(unsafe_code)]
fn register_checksum_vfs() {
    unsafe extern "C" {
        fn sqlite3_register_cksumvfs(not_used: *const c_char) -> c_int;
    }
    // SAFETY: the function takes no pointer it reads, and registers a VFS that
    // lives for the whole program. A second call is a no-op.
    let code = unsafe { sqlite3_register_cksumvfs(std::ptr::null()) };
    assert_eq!(code, 0, "the checksum VFS registered");
}
