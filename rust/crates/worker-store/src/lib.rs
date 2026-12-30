//! The worker and its observation writer own disjoint series in one MatDB.
//! Each has one writer. They prepare batches independently and serialize only
//! access to the file and its indexes. All integer keys are big endian.
use matstate::{Changes, Database, PageSize, SeriesSpec};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions, Permissions},
    io,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::{Arc, Mutex},
};

pub mod logs;
pub mod series {
    pub const CORE: u32 = 1;
    pub const CURSOR: u32 = 2;
    pub const CONTROL: u32 = 3;
    pub const CUSTODY: u32 = 4;
    pub const MATERIAL: u32 = 5;
    pub const INPUTS: u32 = 6;
    pub const SNAPSHOT: u32 = 7;
    pub const REPORTS: u32 = 8;
    pub const MEMBERSHIP: u32 = 9;

    pub const INSTANCES: u32 = 20;
    pub const LOG_FILES: u32 = 27;
    pub const LOG_FILE_KEYS: u32 = 28;
    pub const LOG_MARKERS: u32 = 29;
    pub const METRIC_MANIFESTS: u32 = 30;
    pub const LOG_FILE_AGGREGATES: u32 = 31;
}
use series::*;

const SCHEMA: &[(u32, u32)] = &[
    (CORE, 8),
    (CURSOR, 1),
    (CONTROL, 8),
    (CUSTODY, 12),
    (MATERIAL, 8),
    (INPUTS, 24),
    (SNAPSHOT, 1),
    (REPORTS, 12),
    (MEMBERSHIP, 1),
    (INSTANCES, 8),
    (LOG_FILES, 20),
    (LOG_FILE_KEYS, 20),
    (LOG_MARKERS, 8),
    (METRIC_MANIFESTS, 9),
    (LOG_FILE_AGGREGATES, 20),
];

#[derive(Clone, Debug)]
pub struct Shared(Arc<Owner>);

#[derive(Debug)]
struct Owner {
    db: Mutex<Option<Database>>,
    _lock: File,
}

#[derive(Default, Debug)]
pub struct Batch {
    changes: BTreeMap<u32, BTreeMap<Vec<u8>, Option<Vec<u8>>>>,
}

impl Batch {
    pub fn put(&mut self, series: u32, key: impl Into<Vec<u8>>, data: Vec<u8>) {
        self.changes
            .entry(series)
            .or_default()
            .insert(key.into(), Some(data));
    }
    pub fn delete(&mut self, series: u32, key: impl Into<Vec<u8>>) {
        self.changes
            .entry(series)
            .or_default()
            .insert(key.into(), None);
    }
    pub fn get(&self, db: &Shared, series: u32, key: &[u8]) -> io::Result<Option<Vec<u8>>> {
        match self.changes.get(&series).and_then(|m| m.get(key)) {
            Some(value) => Ok(value.clone()),
            None => db.get(series, key),
        }
    }

    fn apply(self, db: &mut Database) -> Result<(), matstate::Error> {
        let mut write = db.begin_write();
        for (series, changes) in self.changes {
            let mut adds = Vec::new();
            let mut patches = Vec::new();
            let mut prunes = Vec::new();
            for (key, value) in &changes {
                let exists = write.indexes[&series].find(key).next().is_some();
                match (exists, value) {
                    (true, Some(data)) => patches.push((key.as_slice(), data.as_slice())),
                    (false, Some(data)) => adds.push((key.as_slice(), data.as_slice())),
                    (true, None) => prunes.push(key.as_slice()),
                    (false, None) => (),
                }
            }
            write.apply(
                series,
                Changes {
                    adds: &adds,
                    patches: &patches,
                    prunes: &prunes,
                },
            )?;
        }
        write.commit(Vec::new())?;
        db.sync()
    }
}

impl Shared {
    pub fn open(dir: &Path, node: u64) -> io::Result<Self> {
        for file in ["worker.sqlite", "observations.sqlite"] {
            if dir.join(file).try_exists()? {
                return Err(io::Error::other(format!(
                    "legacy {file} present, use a fresh worker data directory"
                )));
            }
        }
        let path = dir.join(format!("worker-{node}.matdb"));
        // Lock before reading either root. A contender must never observe a
        // stale root and start writing after the previous owner releases it.
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(path.with_extension("matdb.lock"))?;
        lock.try_lock()?;
        let schema = SCHEMA
            .iter()
            .map(|&(id, key_length)| SeriesSpec { id, key_length })
            .collect::<Vec<_>>();
        let page = PageSize::new(4096).unwrap();
        let db = if path.try_exists()? {
            Database::open(&path, page, &schema).map_err(io::Error::other)?
        } else {
            let db = Database::create(&path, page, &schema).map_err(io::Error::other)?;
            db.state
                .file
                .file
                .set_permissions(Permissions::from_mode(0o600))?;
            File::open(dir)?.sync_all()?;
            db
        };
        Ok(Self(Arc::new(Owner {
            db: Mutex::new(Some(db)),
            _lock: lock,
        })))
    }

    fn read<T>(&self, f: impl FnOnce(&Database) -> Result<T, matstate::Error>) -> io::Result<T> {
        let guard = self.0.db.lock().unwrap();
        let db = guard.as_ref().ok_or_else(unavailable)?;
        f(db).map_err(io::Error::other)
    }

    pub fn get(&self, series: u32, key: &[u8]) -> io::Result<Option<Vec<u8>>> {
        self.read(|db| Ok(db.indexes[&series].get(&db.state, key)?.map(|r| r.bytes)))
    }
    pub fn last(&self, series: u32, prefix: &[u8]) -> io::Result<Option<matstate::Record>> {
        self.read(|db| db.indexes[&series].last(&db.state, prefix))
    }
    pub fn keys(&self, series: u32, prefix: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        self.read(|db| {
            Ok(db.indexes[&series]
                .find(prefix)
                .map(|(key, _)| key.to_vec())
                .collect())
        })
    }
    pub fn records(&self, series: u32, prefix: &[u8]) -> io::Result<Vec<matstate::Record>> {
        let mut rows = self.read(|db| db.indexes[&series].prefix(&db.state, prefix))?;
        rows.sort_unstable_by(|a, b| a.key.cmp(&b.key));
        Ok(rows)
    }

    pub fn selected(&self, series: u32, keys: &[Vec<u8>]) -> io::Result<Vec<matstate::Record>> {
        let mut rows = self.read(|db| db.indexes[&series].get_many(&db.state, keys))?;
        if rows.len() != keys.len() {
            return Err(io::Error::other("missing worker record"));
        }
        rows.sort_unstable_by(|a, b| a.key.cmp(&b.key));
        Ok(rows)
    }

    pub fn after(
        &self,
        series: u32,
        prefix: &[u8],
        suffix: &[u8],
    ) -> io::Result<Vec<matstate::Record>> {
        let keys = self.read(|db| {
            Ok(db.indexes[&series]
                .find(prefix)
                .rev()
                .take_while(|(key, _)| &key[prefix.len()..] > suffix)
                .map(|(key, _)| key.to_vec())
                .collect::<Vec<_>>())
        })?;
        self.selected(series, &keys)
    }

    /// Stream immutable history in insertion order without materializing the
    /// entire prefix. The visitor must not re-enter this database.
    pub fn scan<E: From<io::Error>>(
        &self,
        series: u32,
        mut visit: impl FnMut(&[u8], &[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let guard = self.0.db.lock().unwrap();
        let db = guard.as_ref().ok_or_else(unavailable)?;
        for chunk in db.scan(series) {
            for row in chunk.map_err(io::Error::other)? {
                visit(&row.key, &row.bytes)?;
            }
        }
        Ok(())
    }

    pub fn put(&self, series: u32, key: impl Into<Vec<u8>>, data: Vec<u8>) -> io::Result<()> {
        let mut batch = Batch::default();
        batch.put(series, key, data);
        self.commit(batch)
    }

    pub fn commit(&self, batch: Batch) -> io::Result<()> {
        let mut guard = self.0.db.lock().unwrap();
        let db = guard.as_mut().ok_or_else(unavailable)?;
        if !batch.changes.is_empty()
            && let Err(err) = batch.apply(db)
        {
            // An I/O error can leave the published in-memory root ahead
            // of the durable root. Neither writer may continue on it.
            *guard = None;
            return Err(io::Error::other(err));
        }
        Ok(())
    }
}
fn unavailable() -> io::Error {
    io::Error::other("worker database must be reopened after a failed commit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_worker_accepts_the_summary_and_membership_series() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("worker-2.matdb");
        let old = SCHEMA
            .iter()
            .filter(|&&(id, _)| id != LOG_FILE_AGGREGATES && id != MEMBERSHIP)
            .map(|&(id, key_length)| SeriesSpec { id, key_length })
            .collect::<Vec<_>>();
        let mut db = Database::create(&path, PageSize::new(4096).unwrap(), &old)
            .map_err(io::Error::other)?;
        let key = [1; 20];
        let mut tx = Batch::default();
        tx.put(LOG_FILES, key, vec![1]);
        tx.apply(&mut db).map_err(io::Error::other)?;
        drop(db);

        let db = Shared::open(dir.path(), 2)?;
        assert_eq!(db.get(LOG_FILE_AGGREGATES, &key)?, None);
        db.put(LOG_FILE_AGGREGATES, key, vec![2])?;
        assert_eq!(db.get(MEMBERSHIP, &[0])?, None);
        db.put(MEMBERSHIP, [0], vec![3])?;
        drop(db);
        let db = Shared::open(dir.path(), 2)?;
        assert_eq!(db.get(LOG_FILES, &key)?, Some(vec![1]));
        assert_eq!(db.get(LOG_FILE_AGGREGATES, &key)?, Some(vec![2]));
        assert_eq!(db.get(MEMBERSHIP, &[0])?, Some(vec![3]));
        Ok(())
    }

    #[test]
    fn a_copy_before_close_holds_the_complete_synced_batch() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Shared::open(dir.path(), 2)?;
        let mut tx = Batch::default();
        tx.put(CORE, 1u64.to_be_bytes(), vec![7; 65536]);
        tx.put(CURSOR, [0], vec![1]);
        db.commit(tx)?;
        let snap = tempfile::tempdir()?;
        let name = "worker-2.matdb";
        std::fs::copy(dir.path().join(name), snap.path().join(name))?;
        let copy = Shared::open(snap.path(), 2)?;
        assert_eq!(copy.get(CURSOR, &[0])?, Some(vec![1]));
        assert_eq!(copy.get(CORE, &1u64.to_be_bytes())?, Some(vec![7; 65536]));
        Ok(())
    }

    #[test]
    fn a_failed_write_invalidates_both_owners_until_reopen() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let worker = Shared::open(dir.path(), 2)?;
        worker.put(CURSOR, [0], vec![1])?;
        let observations = worker.clone();
        let read_only = File::open(dir.path().join("worker-2.matdb"))?;
        worker
            .0
            .db
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .state
            .file
            .file = Arc::new(read_only);
        assert!(observations.put(LOG_MARKERS, [1; 8], vec![5]).is_err());
        assert!(worker.get(CURSOR, &[0]).is_err());
        assert!(worker.put(CURSOR, [0], vec![2]).is_err());
        drop(observations);
        drop(worker);
        let reopened = Shared::open(dir.path(), 2)?;
        assert_eq!(reopened.get(CURSOR, &[0])?, Some(vec![1]));
        assert_eq!(reopened.get(LOG_MARKERS, &[1; 8])?, None);
        Ok(())
    }

    #[test]
    fn preexisting_sqlite_state_is_never_silently_ignored() -> io::Result<()> {
        for old in ["worker.sqlite", "observations.sqlite"] {
            let dir = tempfile::tempdir()?;
            std::fs::write(dir.path().join(old), b"existing")?;
            assert!(Shared::open(dir.path(), 1).is_err());
            assert!(!dir.path().join("worker-1.matdb").exists());
        }
        Ok(())
    }
}
