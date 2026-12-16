//! One append-only block log shared by independently sequenced tenants.
mod appender;
mod frame;
mod physical;
mod recovery;
#[cfg(test)]
mod tests;

pub use appender::{Appender, Durable, Notices};
pub use frame::Record;
pub use physical::{Physical, Span};
pub use recovery::validate_groups;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{self, IoSlice, Write},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

pub type TenantId = [u8; 32];

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[derive(Clone, Debug)]
struct Location {
    file: Arc<File>,
    offset: u64,
    len: usize,
}

#[derive(Clone, Debug)]
pub struct Reader {
    directory: Arc<PathBuf>,
    pub physical: Arc<Physical>,
    // Entries are appended only after sync. Clone a location under the lock,
    // then perform the read independently of the writer's file cursor.
    index: Arc<RwLock<BTreeMap<TenantId, Vec<Location>>>>,
}

impl Reader {
    fn fence_file(&self, tenant: &TenantId, epoch: u64) -> PathBuf {
        let name: String = tenant.iter().map(|b| format!("{b:02x}")).collect();
        self.directory.join(format!("{name}.{epoch}.retired"))
    }
    pub fn fenced(&self, tenant: &TenantId, epoch: u64) -> io::Result<bool> {
        self.fence_file(tenant, epoch).try_exists()
    }
    /// Host-local planned retirement survives a process restart. A later
    /// epoch can reuse the machine after catching up as a standby.
    pub fn fence(&self, tenant: &TenantId, epoch: u64) -> io::Result<()> {
        File::create(self.fence_file(tenant, epoch))?.sync_all()?;
        File::open(&*self.directory)?.sync_all()
    }

    pub fn head(&self, tenant: &TenantId) -> u64 {
        self.index
            .read()
            .unwrap()
            .get(tenant)
            .map_or(0, |v| v.len() as u64)
    }

    /// Total framed bytes at attachment, without reading any payloads.
    pub fn record_bytes(&self, tenant: &TenantId) -> u64 {
        self.index
            .read()
            .unwrap()
            .get(tenant)
            .into_iter()
            .flatten()
            .map(|r| r.len as u64)
            .sum()
    }

    fn check_sequence(&self, records: &[Record]) -> io::Result<()> {
        let index = self.index.read().unwrap();
        let mut heads = BTreeMap::new();
        for r in records {
            let last = heads
                .entry(r.tenant)
                .or_insert_with(|| index.get(&r.tenant).map_or(0, |v| v.len() as u64));
            if r.seq != *last + 1 {
                return Err(invalid("nonconsecutive tenant blocks"));
            }
            *last = r.seq;
        }
        Ok(())
    }

    pub fn get(&self, tenant: TenantId, seq: u64) -> io::Result<Record> {
        let location = self
            .index
            .read()
            .unwrap()
            .get(&tenant)
            .and_then(|v| v.get(seq.checked_sub(1)? as usize))
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "block outside durable log"))?;
        let mut bytes = vec![0; location.len];
        location.file.read_exact_at(&mut bytes, location.offset)?;
        frame::verify(&bytes)?;
        Ok(Record { tenant, seq, bytes })
    }
}

#[derive(Debug)]
pub struct Log {
    _lock: File,
    directory: PathBuf,
    chunk: u64,
    file: Arc<File>,
    end: u64,
    chunk_bytes: u64,
    reader: Reader,
    failed: bool,
}

fn chunk_path(dir: &Path, chunk: u64) -> PathBuf {
    dir.join(format!("{chunk:020}.log"))
}

fn create_chunk(dir: &Path, chunk: u64) -> io::Result<File> {
    let file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(chunk_path(dir, chunk))?;
    File::open(dir)?.sync_all()?;
    Ok(file)
}

impl Log {
    /// Open an existing directory, creating the first chunk for an empty log.
    pub fn open(directory: impl AsRef<Path>, chunk_bytes: u64) -> io::Result<Self> {
        let directory = directory.as_ref().to_path_buf();
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(directory.join("writer.lock"))?;
        lock.try_lock()?;
        let reader = Reader {
            directory: Arc::new(directory.clone()),
            physical: Arc::new(Physical::open(&directory)?),
            index: Default::default(),
        };
        let (chunk, file, end) = recovery::open(&directory, &reader)?;
        Ok(Self {
            _lock: lock,
            directory,
            chunk,
            file,
            end,
            chunk_bytes,
            reader,
            failed: false,
        })
    }

    pub fn reader(&self) -> Reader {
        self.reader.clone()
    }

    /// One vectored write and one sync. A short write is an uncertain append.
    /// Once any I/O fails the log must be reopened and recovered.
    pub fn append(&mut self, records: &[Record]) -> io::Result<()> {
        if self.failed {
            return Err(io::Error::other("log requires recovery"));
        }
        if records.is_empty() || records.len() > appender::MAX_RECORDS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid number of records in group",
            ));
        }
        self.reader.check_sequence(records)?;
        let header = frame::outer_header(records);
        let bytes = header.len() + records.iter().map(|r| r.bytes.len()).sum::<usize>();
        self.failed = true;
        if self.end != 0 && self.end + bytes as u64 > self.chunk_bytes {
            self.chunk += 1;
            self.file = Arc::new(create_chunk(&self.directory, self.chunk)?);
            self.end = 0;
        }
        let mut slices = Vec::with_capacity(records.len() + 1);
        slices.push(IoSlice::new(&header));
        slices.extend(records.iter().map(|r| IoSlice::new(&r.bytes)));
        if (&*self.file).write_vectored(&slices)? != bytes {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "short block log write",
            ));
        }
        self.file.sync_data()?;
        self.end += header.len() as u64;
        let mut index = self.reader.index.write().unwrap();
        for r in records {
            index.entry(r.tenant).or_default().push(Location {
                file: self.file.clone(),
                offset: self.end,
                len: r.bytes.len(),
            });
            self.end += r.bytes.len() as u64;
        }
        drop(index);
        self.reader
            .physical
            .record(self.chunk, &self.file, self.end);
        self.reader.physical.notify();
        self.failed = false;
        Ok(())
    }
}
