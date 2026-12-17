//! Converts what a Go worker left in a data directory into the state of the
//! Rust worker, so that the node keeps its identity and its running
//! containers. docs/engineering/go-worker-migration.md states the form.
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};
use serde_json::{Map, Value};
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use worker_store::{
    Batch, Shared,
    logs::{self, Marker, Variant},
    series::REPORTS,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const SOURCE: &str = "secondary.db";
const FORMAT: &[u8] = b"5";
const STAGING: &str = ".go-worker-migration";

// The index of the log files of a Go worker, in the log archive beside the
// data directory.
const ARCHIVE: &str = "-log-archive";
const INDEX: &str = "log.db";
const FILES: &str = "SELECT id, deployment_id, day, seq, level, node, min_time, max_time, row_count, \
    byte_size, created_at, sha256 FROM log_files ORDER BY id";
const KEYS: &str = "SELECT file_id, key, type, placement, row_count FROM log_file_keys \
    ORDER BY file_id, key, type";
const MARKERS: &str = "SELECT deployment_id, day, bucket, record_time, byte_offset, updated_at, file \
    FROM log_stream_commit_marker ORDER BY deployment_id";

// The path of an instance a node holds in the projection the Go worker
// stored: [BranchNodeExclusive, node, NodeAssigned, instance], each element
// as eight bytes.
const BRANCH_NODE_EXCLUSIVE: u64 = 3;
const NODE_ASSIGNED: u64 = 4;

const LATEST: &str = "SELECT version, updated_at, preparer_artifact, preparer_inputs_status, \
    preparer_image_status, runner_pid, runner_artifact, runner_status, runner_num_restarts, \
    runner_last_restart_at, runner_extra_blob, runner_exit_code, runner_crash_reason, \
    runner_devices FROM scheduled_instance_status WHERE scheduled_instance_id = ?1 \
    ORDER BY version DESC LIMIT 1";

/// The last status a Go worker held of one instance, as the reconciler
/// reports a status to the Rust worker.
#[derive(Debug, PartialEq)]
pub struct Status {
    pub instance: u64,
    pub version: u32,
    pub body: Value,
}

fn open(data: &Path) -> Result<Option<Connection>> {
    let path = data.join(SOURCE);
    if !path.try_exists()? {
        return Ok(None);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if kv(&db, "format_version")?.as_deref() != Some(FORMAT) {
        return Err("the store of the Go worker is not in format 5".into());
    }
    Ok(Some(db))
}

fn kv(db: &Connection, key: &str) -> Result<Option<Vec<u8>>> {
    Ok(db
        .query_row("SELECT value FROM local_kv WHERE key = ?1", [key], |row| {
            Ok(row.get_ref(0)?.as_bytes()?.to_vec())
        })
        .optional()?)
}

// A Go worker states the id it enrolled as. The node of a Go primary states
// none: the primary knows its own node.
fn stated_node(db: &Connection) -> Result<Option<u64>> {
    kv(db, "node_id")?
        .map(|id| Ok(std::str::from_utf8(&id)?.parse()?))
        .transpose()
}

fn assigned(db: &Connection, node: u64) -> Result<Vec<u64>> {
    let mut rows = db.prepare("SELECT path FROM projection_tree WHERE length(path) = 32")?;
    let mut instances = vec![];
    for path in rows.query_map([], |row| row.get::<_, [u8; 32]>(0))? {
        let path = path?;
        let part = |n: usize| u64::from_be_bytes(path[8 * n..8 * n + 8].try_into().unwrap());
        if (part(0), part(1), part(2)) == (BRANCH_NODE_EXCLUSIVE, node, NODE_ASSIGNED) {
            instances.push(part(3));
        }
    }
    Ok(instances)
}

fn timestamp(nanos: i128) -> Result<Value> {
    Ok(OffsetDateTime::from_unix_timestamp_nanos(nanos)?
        .format(&Rfc3339)?
        .into())
}

fn strings(json: &[u8]) -> Result<Vec<String>> {
    if json.is_empty() {
        return Ok(vec![]);
    }
    Ok(serde_json::from_slice(json)?)
}

// The columns of a status row are those of the Go store, and the body is the
// JSON of the status of the reconciler: an absent half, an absent optional
// and an empty list are left out, and an enum is its number.
fn status(instance: u64, row: &Row<'_>) -> Result<Status> {
    let mut body = Map::new();
    body.insert("instance_id".into(), instance.into());
    let updated_at: i64 = row.get(1)?;
    if updated_at != 0 {
        body.insert("updated_at".into(), timestamp(updated_at.into())?);
    }
    if let Some(artifact) = row.get::<_, Option<String>>(2)? {
        let mut preparer = Map::new();
        if !artifact.is_empty() {
            preparer.insert("artifact".into(), artifact.into());
        }
        preparer.insert("inputs".into(), row.get::<_, i64>(3)?.into());
        let image: i64 = row.get(4)?;
        if image != 0 {
            preparer.insert("image".into(), image.into());
        }
        body.insert("preparer".into(), preparer.into());
    }
    if let Some(state) = row.get::<_, Option<i64>>(7)? {
        let mut runner = Map::new();
        if let Some(pid) = row.get::<_, Option<i64>>(5)? {
            runner.insert("running_pid".into(), pid.into());
        }
        let artifact = row.get::<_, Option<String>>(6)?.unwrap_or_default();
        if !artifact.is_empty() {
            runner.insert("running_artifact".into(), artifact.into());
        }
        runner.insert("status".into(), state.into());
        let restarts = row.get::<_, Option<i64>>(8)?.unwrap_or_default();
        runner.insert("number_of_restarts".into(), restarts.into());
        if let Some(millis) = row.get::<_, Option<i64>>(9)? {
            let at = timestamp(i128::from(millis) * 1_000_000)?;
            runner.insert("last_restart_at".into(), at);
        }
        let diagnostics = strings(&row.get::<_, Vec<u8>>(10)?)?;
        if !diagnostics.is_empty() {
            runner.insert("network_diagnostics".into(), diagnostics.into());
        }
        if let Some(code) = row.get::<_, Option<i64>>(11)? {
            runner.insert("exit_code".into(), code.into());
        }
        runner.insert("crash_reason".into(), row.get::<_, i64>(12)?.into());
        let devices = strings(row.get::<_, String>(13)?.as_bytes())?;
        if !devices.is_empty() {
            runner.insert("devices".into(), devices.into());
        }
        body.insert("runner".into(), runner.into());
    }
    Ok(Status {
        instance,
        version: row.get::<_, i64>(0)?.try_into()?,
        body: body.into(),
    })
}

/// The last status of each instance the Go worker of `data` held for
/// `node`, or nothing when the directory holds no store of a Go worker of
/// that node.
pub fn statuses(data: &Path, node: u64) -> Result<Vec<Status>> {
    let Some(db) = open(data)? else {
        return Ok(vec![]);
    };
    if stated_node(&db)?.is_some_and(|stated| stated != node) {
        return Ok(vec![]);
    }
    let mut latest = db.prepare(LATEST)?;
    let mut statuses = vec![];
    for instance in assigned(&db, node)? {
        let mut rows = latest.query([i64::try_from(instance)?])?;
        if let Some(row) = rows.next()? {
            statuses.push(status(instance, row)?);
        }
    }
    Ok(statuses)
}

// SQLite holds a count or an id as a signed integer.
fn unsigned(row: &Row<'_>, column: usize) -> Result<u64> {
    Ok(row.get::<_, i64>(column)?.try_into()?)
}

/// The index a Go worker kept of its log files: each file with the keys of
/// its rows, and the commit marker of each deployment.
#[derive(Debug, Default, PartialEq)]
pub struct LogIndex {
    pub files: Vec<(logs::File, Vec<Variant>)>,
    pub markers: Vec<(u64, Marker)>,
}

/// The log index of the Go worker of `data`, empty when the archive holds
/// none. The files it names stay where they are: both workers keep them in
/// the same place and form.
pub fn log_index(data: &Path) -> Result<LogIndex> {
    let mut archive = data.as_os_str().to_owned();
    archive.push(ARCHIVE);
    let path = PathBuf::from(archive).join(INDEX);
    if !path.try_exists()? {
        return Ok(LogIndex::default());
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut keys = std::collections::BTreeMap::<i64, Vec<Variant>>::new();
    let mut rows = db.prepare(KEYS)?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        keys.entry(row.get(0)?).or_default().push(Variant {
            key: row.get(1)?,
            kind: row.get(2)?,
            placement: row.get(3)?,
            rows: unsigned(row, 4)?,
        });
    }
    let mut index = LogIndex::default();
    let mut rows = db.prepare(FILES)?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let file = logs::File {
            deployment: unsigned(row, 1)?,
            day: row.get(2)?,
            seq: row.get(3)?,
            level: row.get(4)?,
            node: unsigned(row, 5)?,
            min_time: row.get(6)?,
            max_time: row.get(7)?,
            rows: unsigned(row, 8)?,
            size: unsigned(row, 9)?,
            created_at: row.get(10)?,
            sha256: row.get(11)?,
        };
        let keys = keys.remove(&row.get(0)?).unwrap_or_default();
        index.files.push((file, keys));
    }
    let mut rows = db.prepare(MARKERS)?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let marker = Marker {
            day: row.get(1)?,
            bucket: row.get(2)?,
            record_time: row.get(3)?,
            byte_offset: unsigned(row, 4)?,
            updated_at: row.get(5)?,
            file: row.get(6)?,
        };
        index.markers.push((unsigned(row, 0)?, marker));
    }
    Ok(index)
}

/// What an import gave the store of the Rust worker.
#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    pub statuses: usize,
    pub log_files: usize,
    pub log_markers: usize,
}

fn persist(path: &Path, bytes: &[u8]) -> Result<()> {
    let staged = path.with_extension("migrating");
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&staged)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(staged, path)?;
    Ok(())
}

/// Gives the Rust worker the identity of the Go worker of `data`: its
/// transport key, its certificate, the cluster CA and its node id. It
/// answers the node id, or nothing when the directory already holds a
/// member, holds an invite for a new one, or holds no Go worker.
pub fn adopt_identity(data: &Path) -> Result<Option<u64>> {
    let member = data.join("member");
    if member.join("node.id").try_exists()? || member.join("invite").try_exists()? {
        return Ok(None);
    }
    let Some(db) = open(data)? else {
        return Ok(None);
    };
    let Some(node) = stated_node(&db)? else {
        return Ok(None);
    };
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&member)?;
    let tls = data.join("tls");
    persist(&member.join("key.pem"), &fs::read(tls.join("node.key"))?)?;
    persist(&member.join("ca.pem"), &fs::read(tls.join("ca.crt"))?)?;
    persist(&member.join("cert.pem"), &fs::read(tls.join("node.crt"))?)?;
    // The node id makes the member. It is written last.
    persist(&member.join("node.id"), node.to_string().as_bytes())?;
    File::open(&member)?.sync_all()?;
    Ok(Some(node))
}

/// Starts the store of the Rust worker of `node` with the statuses and the
/// log index the Go worker held, and answers how much of each. It does
/// nothing once the store exists, or when the Go worker left neither.
pub fn import(data: &Path, node: u64) -> Result<Imported> {
    let name = format!("worker-{node}.matdb");
    if data.join(&name).try_exists()? {
        return Ok(Imported::default());
    }
    // The directory of another node holds nothing of this one.
    if let Some(db) = open(data)?
        && stated_node(&db)?.is_some_and(|stated| stated != node)
    {
        return Ok(Imported::default());
    }
    let statuses = statuses(data, node)?;
    let index = log_index(data)?;
    let imported = Imported {
        statuses: statuses.len(),
        log_files: index.files.len(),
        log_markers: index.markers.len(),
    };
    if imported == Imported::default() {
        return Ok(imported);
    }
    // The store is made beside its place and moved there whole, so a stop
    // part way leaves no store and the next start imports again.
    let staging = data.join(STAGING);
    if staging.try_exists()? {
        fs::remove_dir_all(&staging)?;
    }
    DirBuilder::new().mode(0o700).create(&staging)?;
    let store = Shared::open(&staging, node)?;
    let mut batch = Batch::default();
    for status in &statuses {
        let key = [
            status.instance.to_be_bytes().as_slice(),
            &status.version.to_be_bytes(),
        ]
        .concat();
        batch.put(REPORTS, key, serde_json::to_vec(&status.body)?);
    }
    for (file, keys) in &index.files {
        file.insert(&mut batch, keys)?;
    }
    for (deployment, marker) in &index.markers {
        marker.save(&mut batch, *deployment)?;
    }
    store.commit(batch)?;
    drop(store);
    fs::rename(staging.join(&name), data.join(&name))?;
    File::open(data)?.sync_all()?;
    fs::remove_dir_all(&staging)?;
    Ok(imported)
}

#[cfg(test)]
mod tests;
