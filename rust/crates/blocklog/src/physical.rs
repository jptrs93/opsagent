//! Physical offsets count outer headers as well as tenant records. A logical
//! byte offset over all chunks makes a missing suffix of a closed chunk visible.
use super::{File, Reader, TenantId, invalid};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::FileExt,
    path::Path,
    sync::{Arc, RwLock},
};
use tokio::sync::Notify;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Span {
    pub chunk: u64,
    pub offset: u64,
    pub start: u64,
    pub end: u64,
}

#[derive(Debug)]
struct Chunk {
    file: Arc<File>,
    start: u64,
    // Absolute exclusive ends of complete synced outer blocks.
    ends: Vec<u64>,
}

#[derive(Debug)]
pub struct Physical {
    pub id: [u8; 16],
    chunks: RwLock<Vec<Chunk>>,
    changed: Notify,
}

impl Physical {
    pub(super) fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("log.id");
        let id = match fs::read(&path) {
            Ok(bytes) => bytes
                .try_into()
                .map_err(|_| invalid("bad physical log ID"))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // Log::open holds writer.lock. A crash can leave a temporary file.
                let mut id = [0; 16];
                getrandom::fill(&mut id).map_err(|_| io::Error::other("generating log ID"))?;
                let tmp = dir.join("log.id.tmp");
                let mut file = File::create(&tmp)?;
                file.write_all(&id)?;
                file.sync_all()?;
                fs::rename(tmp, path)?;
                File::open(dir)?.sync_all()?;
                id
            }
            Err(e) => return Err(e),
        };
        Ok(Self {
            id,
            chunks: RwLock::default(),
            changed: Notify::new(),
        })
    }

    pub(super) fn record(&self, chunk: u64, file: &Arc<File>, end: u64) {
        let mut chunks = self.chunks.write().unwrap();
        if chunks.len() < chunk as usize {
            let start = chunks.last().map_or(0, |c| *c.ends.last().unwrap());
            chunks.push(Chunk {
                file: file.clone(),
                start,
                ends: vec![],
            });
        }
        let current = chunks.last_mut().unwrap();
        current.ends.push(current.start + end);
    }

    pub(super) fn notify(&self) {
        self.changed.notify_one();
    }

    /// One consumer per physical log. The durable position survives coalesced notifications.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    pub fn durable(&self) -> u64 {
        self.chunks
            .read()
            .unwrap()
            .last()
            .map_or(0, |c| *c.ends.last().unwrap())
    }

    /// Translate a backup high-water mark into the number of complete syncs.
    pub fn blocks_through(&self, end: u64) -> u64 {
        let chunks = self.chunks.read().unwrap();
        chunks
            .iter()
            .take_while(|c| c.start < end)
            .map(|c| c.ends.partition_point(|&pos| pos <= end) as u64)
            .sum()
    }

    /// Keep an oversized group whole. Never cross a chunk boundary.
    pub fn range(&self, start: u64, budget: u64) -> io::Result<Span> {
        let chunks = self.chunks.read().unwrap();
        let index = chunks.partition_point(|c| *c.ends.last().unwrap() <= start);
        let c = chunks
            .get(index)
            .ok_or_else(|| invalid("outside durable log"))?;
        let first = if start == c.start {
            0
        } else {
            c.ends
                .binary_search(&start)
                .map_err(|_| invalid("unaligned group start"))?
                + 1
        };
        let count = c
            .ends
            .partition_point(|&end| end <= start.saturating_add(budget));
        Ok(Span {
            chunk: index as u64 + 1,
            offset: start - c.start,
            start,
            end: c.ends[first.max(count.saturating_sub(1))],
        })
    }

    pub fn read(&self, span: Span) -> io::Result<Vec<u8>> {
        if span.start >= span.end || self.range(span.start, span.end - span.start)? != span {
            return Err(invalid("range does not match durable log"));
        }
        let file = self.chunks.read().unwrap()[span.chunk as usize - 1]
            .file
            .clone();
        let mut bytes = vec![0; (span.end - span.start) as usize];
        file.read_exact_at(&mut bytes, span.offset)?;
        Ok(bytes)
    }
}

impl Reader {
    pub fn tenants(&self) -> Vec<TenantId> {
        self.index.read().unwrap().keys().copied().collect()
    }
}
