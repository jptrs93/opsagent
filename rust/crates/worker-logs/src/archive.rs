//! Inventory is a replacement for the requested days. Include empty
//! ranges on reconnect and after retention so the primary releases files.
use super::*;
use crate::{disk::*, metrics::Table};
use datamodel::entities::{core::PositiveU32, reported::*};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Seek, SeekFrom},
};
use tokio_util::io::ReaderStream;

fn empty(day: u32) -> ChunkInventory {
    ChunkInventory {
        from_day: day,
        to_day: day,
        logs: Some(vec![]),
        deployment_metrics: Some(vec![]),
        node_metrics: Some(vec![]),
    }
}
#[derive(Default)]
pub(super) struct Listing {
    pub(super) days: BTreeMap<u32, ChunkInventory>,
    paths: BTreeMap<[u8; 32], PathBuf>,
}
fn location() -> ChunkLocation {
    ChunkLocation {
        local: true,
        archive: None,
    }
}
fn hash(s: &str) -> io::Result<[u8; 32]> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(s, &mut bytes).map_err(error)?;
    Ok(bytes)
}
pub(super) fn inventory(store: &Store) -> io::Result<Listing> {
    let mut out = Listing::default();
    let node_id = store.node;
    let logs = store.log_gate.read().unwrap();
    for f in worker_store::logs::files(&store.shared, &[])? {
        if f.node != node_id || f.deployment == 0 || f.sha256.is_empty() {
            continue;
        }
        let sha256 = hash(&f.sha256)?;
        out.paths.insert(sha256, logs::collector::path(store, &f)?);
        out.days
            .entry(f.day)
            .or_insert_with(|| empty(f.day))
            .logs
            .as_mut()
            .unwrap()
            .push(
                LogicalLogChunk {
                    id: 0,
                    node_id,
                    deployment_id: f.deployment,
                    day: f.day,
                    level: f.level,
                    seq: f.seq,
                    min_time: f.min_time,
                    max_time: f.max_time,
                    row_count: ChunkRows(f.rows),
                    size_bytes: ChunkBytes(f.size),
                    sha256,
                    location: location(),
                }
                .into(),
            );
    }
    drop(logs);
    let _metrics = store.metric_gate.read().unwrap();
    for table in [Table::Run, Table::Node] {
        for (day, seq, file) in table.sealed(store)? {
            let sha256 = hash(&file.sha256)?;
            out.paths
                .insert(sha256, table.root(store).join(date(day)?).join(file.name));
            let inv = out.days.entry(day).or_insert_with(|| empty(day));
            let seq = PositiveU32(seq);
            let min_time = file.min_time;
            let max_time = file.max_time;
            let row_count = ChunkRows(file.rows);
            let size_bytes = ChunkBytes(file.size_bytes);
            match table {
                Table::Run => inv.deployment_metrics.as_mut().unwrap().push(
                    LogicalDeploymentMetricsChunk {
                        id: 0,
                        node_id,
                        deployment_id: file.deployment_id,
                        day,
                        seq,
                        min_time,
                        max_time,
                        row_count,
                        size_bytes,
                        sha256,
                        location: location(),
                    }
                    .into(),
                ),
                Table::Node => inv.node_metrics.as_mut().unwrap().push(
                    LogicalNodeMetricsChunk {
                        id: 0,
                        node_id,
                        day,
                        seq,
                        min_time,
                        max_time,
                        row_count,
                        size_bytes,
                        sha256,
                        location: location(),
                    }
                    .into(),
                ),
            }
        }
    }
    Ok(out)
}
type Days = BTreeMap<u32, ChunkInventory>;
// How long the node waits before it reports again a day that the primary
// was too busy for.
const BUSY_RETRY: std::time::Duration = std::time::Duration::from_secs(10);
impl Listing {
    pub(super) fn changes(&self, previous: Option<&Days>) -> Vec<ChunkInventory> {
        if let Some(old) = previous {
            let mut changes = vec![];
            for (&day, inv) in &self.days {
                if old.get(&day) != Some(inv) {
                    changes.push(inv.clone())
                }
            }
            for &day in old.keys() {
                if !self.days.contains_key(&day) {
                    changes.push(empty(day))
                }
            }
            return changes;
        }
        let mut from = 0;
        let mut all = vec![];
        for (&day, inv) in &self.days {
            all.push(ChunkInventory {
                from_day: from,
                ..inv.clone()
            });
            from = day.saturating_add(1);
        }
        if let Some(last) = all.last_mut() {
            last.to_day = u32::MAX
        } else {
            all.push(ChunkInventory {
                to_day: u32::MAX,
                ..empty(0)
            })
        }
        all
    }
}
pub(super) fn maintain(store: &Store, now: i64) -> io::Result<()> {
    let logs = {
        let _guard = store.log_gate.write().unwrap();
        logs::collector::maintain(store, now)
    };
    let _guard = store.metric_gate.write().unwrap();
    logs.and(Table::Run.maintain(store, now))
        .and(Table::Node.maintain(store, now))
}

pub(super) async fn send(
    http: &reqwest::Client,
    listing: &Listing,
    upload: Upload,
    sha: [u8; 32],
    size: u64,
) -> io::Result<()> {
    let path = listing
        .paths
        .get(&sha)
        .ok_or(io::ErrorKind::NotFound)?
        .clone();
    let file = tokio::task::spawn_blocking(move || -> io::Result<File> {
        let mut file = File::open(path)?;
        if digest(&mut file, size)? != sha {
            return Err(io::Error::other("archive digest mismatch"));
        }
        file.seek(SeekFrom::Start(0))?;
        Ok(file)
    })
    .await??;
    let mut request = http.put(upload.url);
    for (k, v) in upload.headers {
        // The grant can include a signed length. Send it exactly once.
        if !k.eq_ignore_ascii_case("content-length") {
            request = request.header(k, v)
        }
    }
    let stream = ReaderStream::new(tokio::fs::File::from_std(file));
    let response = request
        .header(reqwest::header::CONTENT_LENGTH, size)
        .body(reqwest::Body::wrap_stream(stream))
        .send()
        .await
        .map_err(|e| error(e.without_url()))?;
    if !response.status().is_success()
        && response.status() != reqwest::StatusCode::PRECONDITION_FAILED
    {
        return Err(io::Error::other(format!(
            "chunk upload returned {}",
            response.status()
        )));
    }
    Ok(())
}

pub(super) async fn sync(
    store: &Store,
    client: &ClusterClient,
    previous: &mut Option<Days>,
) -> io::Result<()> {
    let listing = store.run(inventory).await?;
    for day in listing.changes(previous.as_ref()) {
        let result = loop {
            match client.chunks_sync(day.clone()).await {
                // The primary took nothing of the day and holds the days before it.
                Err(client::Error::Refused(e)) if e.reason == client::payload::Reason::Busy => {
                    tokio::time::sleep(BUSY_RETRY).await
                }
                result => break result.map_err(error)?,
            }
        };
        if result.conflicts != 0 {
            return Err(io::Error::other("archive conflicts with local history"));
        }
    }
    *previous = Some(listing.days.clone());
    if listing.paths.is_empty() {
        return Ok(());
    }
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(3600))
        .build()
        .map_err(error)?;
    let mut exclude = vec![];
    while exclude.len() < 512 {
        let work = client
            .chunks_upload_work(WorkRequest {
                limit: 16,
                exclude: exclude.clone(),
            })
            .await
            .map_err(error)?;
        if work.uploads.is_empty() && work.archived == 0 {
            break;
        }
        let mut complete = Vec::new();
        for upload in work.uploads {
            let (kind, id, sha, size) = match &upload.chunk {
                UploadChunk::LogChunk(c) => (
                    ChunkRefKind::Log,
                    c.unredacted.id,
                    c.unredacted.sha256,
                    c.unredacted.size_bytes.0,
                ),
                UploadChunk::DeploymentMetricsChunk(c) => (
                    ChunkRefKind::DeploymentMetrics,
                    c.unredacted.id,
                    c.unredacted.sha256,
                    c.unredacted.size_bytes.0,
                ),
                UploadChunk::NodeMetricsChunk(c) => (
                    ChunkRefKind::NodeMetrics,
                    c.unredacted.id,
                    c.unredacted.sha256,
                    c.unredacted.size_bytes.0,
                ),
            };
            let reference = ChunkRef { kind, id };
            match send(&http, &listing, upload, sha, size).await {
                Ok(()) => complete.push(reference),
                Err(e) => {
                    log::warn!(target: "opendeploy", "Worker archive upload failed: {e}");
                    exclude.push(reference)
                }
            }
        }
        if !complete.is_empty() {
            let count = client
                .chunks_uploaded(complete.clone())
                .await
                .map_err(error)?;
            if (count as usize) < complete.len() {
                exclude.extend(complete)
            }
        }
    }
    Ok(())
}
