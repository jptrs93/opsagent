//! Compact completed half-hours into gzip chunks. Each row carries its
//! millisecond timestamp and payload length. The log payload is a Go WAL
//! record body, the metric payload a normalized JSON sample.
use super::*;
use datamodel::entities::{core::PositiveU32, reported::*};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use rusqlite::params;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

const DAY: i64 = 86_400_000;
const WINDOW: i64 = 1_800_000;

pub(super) fn scan(
    db: &Connection,
    kind: i32,
    deployment: u64,
    start: i64,
    end: i64,
    mut visit: impl FnMut(i64, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let args = params![kind, deployment, start, end];
    let mut chunks=db.prepare("SELECT data FROM chunks WHERE kind=?1 AND deployment=?2 AND end>=?3 AND start<=?4 ORDER BY start,seq").map_err(error)?;
    let mut rows = chunks.query(args).map_err(error)?;
    while let Some(row) = rows.next().map_err(error)? {
        let blob = row.get_ref(0).map_err(error)?.as_blob().map_err(error)?;
        let mut decoder = GzDecoder::new(blob);
        let mut data = Vec::new();
        decoder.read_to_end(&mut data)?;
        let mut bytes = data.as_slice();
        while !bytes.is_empty() {
            let mut time = [0; 8];
            let mut len = [0; 4];
            bytes.read_exact(&mut time)?;
            bytes.read_exact(&mut len)?;
            let t = i64::from_le_bytes(time);
            let (row, rest) = bytes
                .split_at_checked(u32::from_le_bytes(len) as usize)
                .ok_or(io::ErrorKind::InvalidData)?;
            if (start..=end).contains(&t) {
                visit(t, row)?;
            }
            bytes = rest;
        }
    }
    let mut recent=db.prepare("SELECT time,data FROM observations WHERE kind=?1 AND deployment=?2 AND time BETWEEN ?3 AND ?4 ORDER BY time,rowid").map_err(error)?;
    let mut rows = recent.query(args).map_err(error)?;
    while let Some(row) = rows.next().map_err(error)? {
        visit(
            row.get(0).map_err(error)?,
            row.get_ref(1).map_err(error)?.as_blob().map_err(error)?,
        )?;
    }
    Ok(())
}

pub(super) fn compact(db: &mut Connection, now: i64) -> io::Result<()> {
    let cutoff = now.div_euclid(WINDOW) * WINDOW;
    loop {
        let tx = db.transaction().map_err(error)?;
        let mut input=tx.prepare("SELECT rowid,kind,deployment,time,data FROM observations WHERE time<?1 ORDER BY kind,deployment,time,rowid").map_err(error)?;
        let mut rows = input.query([cutoff]).map_err(error)?;
        let mut out = GzEncoder::new(Vec::new(), Compression::fast());
        let mut ids = vec![];
        let mut first = None;
        let mut end = 0;
        let mut bytes = 0;
        while let Some(row) = rows.next().map_err(error)? {
            let kind: i32 = row.get(1).map_err(error)?;
            let dep: u64 = row.get(2).map_err(error)?;
            let t: i64 = row.get(3).map_err(error)?;
            let &mut (k, d, begin) = first.get_or_insert((kind, dep, t));
            if (k, d, begin / DAY) != (kind, dep, t / DAY) || bytes >= 4 << 20 {
                break;
            }
            let data = row.get_ref(4).map_err(error)?.as_blob().map_err(error)?;
            out.write_all(&t.to_le_bytes())?;
            out.write_all(&(data.len() as u32).to_le_bytes())?;
            out.write_all(data)?;
            bytes += 12 + data.len();
            ids.push(row.get::<_, i64>(0).map_err(error)?);
            end = t;
        }
        drop(rows);
        drop(input);
        let Some((kind, dep, start)) = first else {
            return Ok(());
        };
        let data = out.finish()?;
        let sha: [u8; 32] = Sha256::digest(&data).into();
        tx.execute("INSERT INTO chunks(kind,deployment,day,start,end,rows,sha,data) VALUES(?,?,?,?,?,?,?,?)",
            params![kind,dep,start/DAY,start,end,ids.len(),sha,data]).map_err(error)?;
        {
            let mut remove = tx
                .prepare("DELETE FROM observations WHERE rowid=?")
                .map_err(error)?;
            for id in ids {
                remove.execute([id]).map_err(error)?;
            }
        }
        tx.commit().map_err(error)?;
    }
}

pub(super) fn inventory(
    db: &Connection,
    node_id: u64,
    after: u32,
) -> io::Result<(u32, Vec<ChunkInventory>)> {
    // Sync is a replacement for the entire day. Sending only the newest
    // chunks would incorrectly remove earlier local copies on that day.
    let mut q = db
        .prepare(
            "SELECT seq,kind,deployment,day,start,end,rows,sha,length(data)
         FROM chunks WHERE day IN (SELECT day FROM chunks WHERE seq > ?)
         ORDER BY day,seq",
        )
        .map_err(error)?;
    let mut rows = q.query([after]).map_err(error)?;
    let mut latest = after;
    let mut result: Vec<ChunkInventory> = vec![];
    while let Some(row) = rows.next().map_err(error)? {
        let seq: u32 = row.get(0).map_err(error)?;
        latest = latest.max(seq);
        let kind: i32 = row.get(1).map_err(error)?;
        let deployment_id = row.get(2).map_err(error)?;
        let day = row.get(3).map_err(error)?;
        let min_time = row.get(4).map_err(error)?;
        let max_time = row.get(5).map_err(error)?;
        let row_count = ChunkRows(row.get(6).map_err(error)?);
        let sha256 = row.get(7).map_err(error)?;
        let size_bytes = ChunkBytes(row.get(8).map_err(error)?);
        let location = ChunkLocation {
            local: true,
            archive: None,
        };
        if result.last().is_none_or(|i| i.to_day != day) {
            result.push(ChunkInventory {
                from_day: day,
                to_day: day,
                logs: Some(vec![]),
                deployment_metrics: Some(vec![]),
                node_metrics: Some(vec![]),
            });
        }
        let inv = result.last_mut().unwrap();
        match kind {
            1 => inv.logs.as_mut().unwrap().push(LogChunk::from(
                datamodel::entities::reported::LogicalLogChunk {
                    id: 0,
                    deployment_id,
                    node_id,
                    day,
                    level: 1,
                    seq: seq.into(),
                    min_time,
                    max_time,
                    row_count,
                    size_bytes,
                    sha256,
                    location,
                },
            )),
            2 => inv
                .deployment_metrics
                .as_mut()
                .unwrap()
                .push(DeploymentMetricsChunk::from(
                    datamodel::entities::reported::LogicalDeploymentMetricsChunk {
                        id: 0,
                        deployment_id,
                        node_id,
                        day,
                        seq: PositiveU32(seq),
                        min_time,
                        max_time,
                        row_count,
                        size_bytes,
                        sha256,
                        location,
                    },
                )),
            3 => inv
                .node_metrics
                .as_mut()
                .unwrap()
                .push(NodeMetricsChunk::from(
                    datamodel::entities::reported::LogicalNodeMetricsChunk {
                        id: 0,
                        node_id,
                        day,
                        seq: PositiveU32(seq),
                        min_time,
                        max_time,
                        row_count,
                        size_bytes,
                        sha256,
                        location,
                    },
                )),
            _ => unreachable!(),
        }
    }
    Ok((latest, result))
}

pub(super) async fn sync(
    store: &Store,
    client: &ClusterClient,
    through: &mut u32,
) -> io::Result<()> {
    let after = *through;
    let (latest, days) = store
        .run(move |db, s| {
            logs::import(db, &s.logs)?;
            compact(db, now_ms())?;
            inventory(db, s.node, after)
        })
        .await?;
    if latest == 0 {
        return Ok(());
    }
    for day in days {
        let result = client.chunks_sync(day).await.map_err(error)?;
        if result.conflicts != 0 {
            return Err(io::Error::other("archive conflicts with local history"));
        }
    }
    *through = latest;
    let work = client
        .chunks_upload_work(WorkRequest {
            limit: 16,
            exclude: vec![],
        })
        .await
        .map_err(error)?;
    if work.uploads.is_empty() {
        return Ok(());
    }
    let mut complete = Vec::new();
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .map_err(error)?;
    for upload in work.uploads {
        let (kind, id, sha) = match upload.chunk {
            UploadChunk::LogChunk(c) => (ChunkRefKind::Log, c.unredacted.id, c.unredacted.sha256),
            UploadChunk::DeploymentMetricsChunk(c) => (
                ChunkRefKind::DeploymentMetrics,
                c.unredacted.id,
                c.unredacted.sha256,
            ),
            UploadChunk::NodeMetricsChunk(c) => (
                ChunkRefKind::NodeMetrics,
                c.unredacted.id,
                c.unredacted.sha256,
            ),
        };
        let data: Vec<u8> = store
            .run(move |db, _| {
                db.query_row("SELECT data FROM chunks WHERE sha=?", [sha], |row| {
                    row.get(0)
                })
                .map_err(error)
            })
            .await?;
        let mut request = http.put(upload.url);
        for (name, value) in upload.headers {
            request = request.header(name, value);
        }
        let response = request
            .body(data)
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
        complete.push(ChunkRef { kind, id });
    }
    if !complete.is_empty() {
        client.chunks_uploaded(complete).await.map_err(error)?;
    }
    Ok(())
}
