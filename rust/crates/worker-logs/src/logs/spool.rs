//! Incrementally index complete WAL frames. The collector owns the commit
//! marker. The spool only tracks the suffix after that marker.
use super::*;
use std::os::unix::fs::MetadataExt;
use summary::Summary;

pub(super) struct Bucket {
    pub path: PathBuf,
    pub skip: Option<u64>,
}

#[derive(Debug, Default)]
pub(crate) struct Spools {
    buckets: Mutex<BTreeMap<PathBuf, Arc<Mutex<Spool>>>>,
}

#[derive(Debug, Default)]
struct Spool {
    identity: (u64, u64),
    skip: Option<u64>,
    next: u64,
    summary: Summary,
}

impl Spools {
    pub(super) fn snapshot(&self, bucket: &Bucket) -> io::Result<Summary> {
        let entry = self
            .buckets
            .lock()
            .unwrap()
            .entry(bucket.path.clone())
            .or_default()
            .clone();
        let mut spool = entry.lock().unwrap();
        let file = fs::File::open(&bucket.path)?;
        let meta = file.metadata()?;
        let identity = (meta.dev(), meta.ino());
        if spool.identity != identity || spool.skip != bucket.skip || meta.len() < spool.next {
            *spool = Spool {
                identity,
                skip: bucket.skip,
                next: bucket.skip.unwrap_or(0),
                summary: Summary::default(),
            };
        }
        if spool.next < meta.len() && !spool.summary.overflow {
            collector::frames(
                &file,
                spool.next..meta.len(),
                bucket.skip,
                |key, _, raw, offset, size| {
                    let end = offset + size;
                    let level = shred::summary(raw, false).level;
                    spool.summary.add_frame(key.time, &level, offset..end);
                    // A short tail is retried on the next refresh, including
                    // after an I/O error following a successfully read frame.
                    spool.next = end;
                    Ok(())
                },
            )?;
        }
        Ok(spool.summary.clone())
    }
}

// Maintenance warms active buckets. A query also catches up to the current
// length, so it doesn't depend on the maintenance interval for freshness.
pub(crate) fn refresh(store: &Store) -> io::Result<()> {
    let _guard = store.log_gate.read().unwrap();
    let mut active = std::collections::BTreeSet::new();
    for name in crate::disk::names(&store.logs)? {
        if let Ok(dep) = name.parse() {
            for bucket in collector::buckets(store, dep, i64::MIN, i64::MAX)? {
                store.spools.snapshot(&bucket)?;
                active.insert(bucket.path);
            }
        }
    }
    store
        .spools
        .buckets
        .lock()
        .unwrap()
        .retain(|path, _| active.contains(path));
    Ok(())
}
