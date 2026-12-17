use super::{
    format::{Metric, Table},
    *,
};
use crate::disk::*;
use crc_fast::{CrcAlgorithm, checksum};
use parquet::file::reader::FileReader;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Write,
    os::unix::fs::OpenOptionsExt,
};

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    node_id: u64,
    seq: u32,
    #[serde(default)]
    wal_sha256: String,
    files: Vec<Sealed>,
}
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Sealed {
    pub name: String,
    #[serde(default, skip_serializing_if = "zero")]
    pub deployment_id: u64,
    pub rows: u64,
    pub min_time: i64,
    pub max_time: i64,
    pub size_bytes: u64,
    pub sha256: String,
}
fn zero(n: &u64) -> bool {
    *n == 0
}

fn crc(bytes: &[u8]) -> u32 {
    checksum(CrcAlgorithm::Crc32Iscsi, bytes) as u32
}

fn walk<'a>(
    mut bytes: &'a [u8],
    mut visit: impl FnMut(&'a [u8]) -> io::Result<()>,
) -> io::Result<bool> {
    while bytes.len() >= 8 {
        let n = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
        if n > 1 << 20 || n + 8 > bytes.len() {
            break;
        }
        let body = &bytes[4..4 + n];
        if crc(body).to_be_bytes() != bytes[n + 4..n + 8] {
            break;
        }
        visit(body)?;
        bytes = &bytes[n + 8..];
    }
    Ok(bytes.is_empty())
}
// One MatDB record publishes all Parquet files from one daily WAL.
// The prefix separates run and node compactions, even on the same day.
impl Table {
    fn series_tag(self) -> u8 {
        match self {
            Self::Run => 1,
            Self::Node => 2,
        }
    }

    fn prefix(self, day: u32) -> [u8; 5] {
        let mut key = [0; 5];
        key[0] = self.series_tag();
        key[1..].copy_from_slice(&day.to_be_bytes());
        key
    }

    fn key(self, day: u32, seq: u32) -> Vec<u8> {
        [&self.prefix(day)[..], &seq.to_be_bytes()].concat()
    }

    fn manifests(self, store: &Store, day: u32) -> io::Result<Vec<Manifest>> {
        store
            .shared
            .records(METRIC_MANIFESTS, &self.prefix(day))?
            .into_iter()
            .map(|r| serde_json::from_slice(&r.bytes).map_err(error))
            .collect()
    }

    fn local_days(self, store: &Store) -> io::Result<BTreeSet<u32>> {
        let mut days = days(&self.root(store))?;
        for key in store.shared.keys(METRIC_MANIFESTS, &[self.series_tag()])? {
            days.insert(u32::from_be_bytes(key[1..5].try_into().unwrap()));
        }
        Ok(days)
    }

    pub(crate) fn root(self, store: &Store) -> PathBuf {
        match self {
            Self::Run => store.metrics.clone(),
            Self::Node => store.metrics.join("node"),
        }
    }
    fn name(self, dep: u64, node: u64, seq: u32) -> String {
        let prefix = if self == Self::Node {
            String::new()
        } else {
            format!("d{dep}_")
        };
        format!("{prefix}n{node}_{seq}.parquet")
    }
    pub(super) fn append(self, store: &Store, samples: &[Metric]) -> io::Result<()> {
        let dir = self.root(store);
        let mut batches = BTreeMap::<_, Vec<u8>>::new();
        for m in samples {
            let day = u32::try_from(m.time.div_euclid(DAY)).map_err(error)?;
            let buf = batches.entry(day).or_default();
            let bytes = self.encode(m)?;
            if bytes.len() > 1 << 20 {
                return Err(invalid());
            }
            buf.extend((bytes.len() as u32).to_be_bytes());
            buf.extend(&bytes);
            buf.extend(crc(&bytes).to_be_bytes());
        }
        mkdir(&dir)?;
        for (day, buf) in batches {
            let day_dir = dir.join(date(day)?);
            let path = day_dir.with_extension("wal");
            // A crash or failed unlink can leave the previous batch's WAL
            // behind. Never append late samples to a committed input.
            if day_dir.try_exists()? && path.try_exists()? {
                self.resume(store, day)?;
            }
            let new = !path.try_exists()?;
            let mut file = File::options()
                .append(true)
                .create(true)
                .mode(0o640)
                .open(path)?;
            file.write_all(&buf)?;
            file.sync_data()?;
            if new {
                File::open(&dir)?.sync_all()?;
            }
        }
        Ok(())
    }

    pub(crate) fn scan(
        self,
        store: &Store,
        dep: u64,
        start: i64,
        end: i64,
        mut visit: impl FnMut(Metric) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut emit = |m: Metric| -> io::Result<()> {
            if m.deployment as u64 == dep && (start..end).contains(&m.time) {
                visit(m)?
            }
            Ok(())
        };
        let root = self.root(store);
        for day in self.local_days(store)? {
            let from = i64::from(day) * DAY;
            if from >= end || from + DAY <= start {
                continue;
            }
            let dir = root.join(date(day)?);
            let manifests = self.manifests(store, day)?;
            for file in manifests.iter().flat_map(|m| &m.files) {
                if file.deployment_id != dep || file.max_time < start || file.min_time >= end {
                    continue;
                }
                let reader = crate::column::reader(&dir.join(&file.name), Some((start, end)), 1)?;
                for row in reader.get_row_iter(None).map_err(error)? {
                    emit(Metric::from_row(row.map_err(error)?)?)?;
                }
            }
            let wal = dir.with_extension("wal");
            if wal.try_exists()? {
                let bytes = fs::read(wal)?;
                if !manifests.is_empty() {
                    let hash = hex::encode(Sha256::digest(&bytes));
                    if manifests.iter().any(|m| m.wal_sha256 == hash) {
                        continue;
                    }
                }
                let mut selected = vec![];
                walk(&bytes, |p| {
                    let (id, key, t) = self.header(p)?;
                    if id == dep && (start..end).contains(&t) {
                        selected.push((key, t, p))
                    }
                    Ok(())
                })?;
                selected.sort_by_key(|&(key, t, _)| (key, t));
                for (_, _, p) in selected {
                    emit(self.decode(p)?)?
                }
            }
        }
        Ok(())
    }

    // Older workers published a JSON file per compaction. Move its
    // contents into MatDB once, after completing any interrupted renames.
    pub(crate) fn open(self, store: &Store) -> io::Result<()> {
        let root = self.root(store);
        for day in days(&root)? {
            let dir = root.join(date(day)?);
            for name in names(&dir)? {
                let Some(seq) = manifest_seq(&name, store.node) else {
                    continue;
                };
                let path = dir.join(name);
                let bytes = fs::read(&path)?;
                let m: Manifest = serde_json::from_slice(&bytes).map_err(error)?;
                if seq == 0 || m.seq != seq || m.node_id != store.node || m.files.is_empty() {
                    return Err(invalid());
                }
                let key = self.key(day, seq);
                if let Some(previous) = store.shared.get(METRIC_MANIFESTS, &key)?
                    && previous != bytes
                {
                    return Err(invalid());
                }
                for f in &m.files {
                    if f.name != self.name(f.deployment_id, store.node, seq) {
                        return Err(invalid());
                    }
                    let file = dir.join(&f.name);
                    let tmp = file.with_added_extension("tmp");
                    if !file.try_exists()? && tmp.try_exists()? {
                        fs::rename(tmp, file)?;
                    }
                }
                File::open(&dir)?.sync_all()?;
                store.shared.put(METRIC_MANIFESTS, key, bytes)?;
                fs::remove_file(path)?;
                File::open(&dir)?.sync_all()?;
            }
            if dir.with_extension("wal").try_exists()? && dir.try_exists()? {
                self.resume(store, day)?;
            }
        }
        Ok(())
    }

    fn resume(self, store: &Store, day: u32) -> io::Result<()> {
        let manifests = self.manifests(store, day)?;
        if !manifests.is_empty() {
            let wal = self.root(store).join(date(day)?).with_extension("wal");
            let hash = hex::encode(Sha256::digest(fs::read(wal)?));
            self.recover(store, day, &manifests, &hash)?;
        }
        Ok(())
    }

    // A matching WAL left behind after publication is redundant unless
    // an output is missing. In that case withdraw the batch and retry.
    fn recover(
        self,
        store: &Store,
        day: u32,
        manifests: &[Manifest],
        hash: &str,
    ) -> io::Result<bool> {
        let Some(m) = manifests.iter().find(|m| m.wal_sha256 == hash) else {
            return Ok(false);
        };
        let root = self.root(store);
        let dir = root.join(date(day)?);
        for file in &m.files {
            let path = dir.join(&file.name);
            if !path.try_exists()? || path.metadata()?.len() != file.size_bytes {
                let mut tx = Batch::default();
                tx.delete(METRIC_MANIFESTS, self.key(day, m.seq));
                store.shared.commit(tx)?;
                for f in &m.files {
                    let p = dir.join(&f.name);
                    if p.try_exists()? {
                        fs::remove_file(p)?;
                    }
                }
                File::open(&dir)?.sync_all()?;
                return Ok(false);
            }
        }
        fs::remove_file(dir.with_extension("wal"))?;
        File::open(root)?.sync_all()?;
        Ok(true)
    }

    fn compact(self, store: &Store, day: u32) -> io::Result<()> {
        let root = self.root(store);
        let node = store.node;
        let dir = root.join(date(day)?);
        let wal = dir.with_extension("wal");
        mkdir(&dir)?;
        let bytes = fs::read(&wal)?;
        let hash = hex::encode(Sha256::digest(&bytes));
        let old = self.manifests(store, day)?;
        if self.recover(store, day, &old, &hash)? {
            return Ok(());
        }
        let seq = old
            .last()
            .map_or(0, |m| m.seq)
            .checked_add(1)
            .ok_or_else(invalid)?;
        let mut manifest = Manifest {
            node_id: node,
            seq,
            wal_sha256: hash,
            files: vec![],
        };
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        let clean = walk(&bytes, |p| {
            let (dep, key, t) = self.header(p)?;
            groups.entry(dep).or_default().push((key, t, p));
            Ok(())
        })?;
        if !clean {
            log::warn!(target: "opendeploy", "Damaged metrics WAL tail in {}", wal.display())
        }
        for (dep, mut rows) in groups {
            rows.sort_by_key(|&(key, t, _)| (key, t));
            let name = self.name(dep, node, seq);
            let tmp = dir.join(format!("{name}.tmp"));
            // An interrupted attempt can leave a partial temporary file or
            // a final file. Retrying the same sequence replaces both.
            if tmp.try_exists()? {
                fs::remove_file(&tmp)?;
            }
            let size_bytes = self.write(&tmp, &rows)?;
            let sha256 = hex::encode(digest(&mut File::open(tmp)?, size_bytes)?);
            manifest.files.push(Sealed {
                name,
                deployment_id: dep,
                rows: rows.len() as u64,
                min_time: rows.iter().map(|m| m.1).min().unwrap(),
                max_time: rows.iter().map(|m| m.1).max().unwrap(),
                size_bytes,
                sha256,
            });
        }
        if !manifest.files.is_empty() {
            // Readers use only MatDB entries. Publish the whole sequence
            // after the Parquet files and their final names are durable.
            for f in &manifest.files {
                fs::rename(dir.join(format!("{}.tmp", f.name)), dir.join(&f.name))?;
            }
            File::open(&dir)?.sync_all()?;
            store.shared.put(
                METRIC_MANIFESTS,
                self.key(day, seq),
                serde_json::to_vec(&manifest)?,
            )?;
        }
        fs::remove_file(wal)?;
        File::open(root)?.sync_all()
    }

    pub(crate) fn maintain(self, store: &Store, now: i64) -> io::Result<()> {
        let root = self.root(store);
        for day in self.local_days(store)? {
            let dir = root.join(date(day)?);
            let wal = dir.with_extension("wal");
            if i64::from(day) < now / DAY - 90 {
                let mut tx = Batch::default();
                for key in store.shared.keys(METRIC_MANIFESTS, &self.prefix(day))? {
                    tx.delete(METRIC_MANIFESTS, key);
                }
                store.shared.commit(tx)?;
                if dir.try_exists()? {
                    fs::remove_dir_all(dir)?
                }
                if wal.try_exists()? {
                    fs::remove_file(wal)?
                }
            } else if i64::from(day) < (now - 600_000) / DAY && wal.try_exists()? {
                self.compact(store, day)?;
            }
        }
        Ok(())
    }
    pub(crate) fn sealed(self, store: &Store) -> io::Result<Vec<(u32, u32, Sealed)>> {
        let mut out = vec![];
        let root = self.root(store);
        for row in store
            .shared
            .records(METRIC_MANIFESTS, &[self.series_tag()])?
        {
            let day = u32::from_be_bytes(row.key[1..5].try_into().unwrap());
            let m: Manifest = serde_json::from_slice(&row.bytes).map_err(error)?;
            let dir = root.join(date(day)?);
            for f in m.files {
                let path = dir.join(&f.name);
                if path.try_exists()? && path.metadata()?.len() == f.size_bytes {
                    out.push((day, m.seq, f))
                }
            }
        }
        Ok(out)
    }
}

fn manifest_seq(file: &str, node: u64) -> Option<u32> {
    file.strip_prefix(&format!("n{node}_"))?
        .strip_suffix(".manifest")?
        .parse()
        .ok()
}
fn days(dir: &Path) -> io::Result<BTreeSet<u32>> {
    Ok(names(dir)?
        .iter()
        .filter_map(|s| parse_date(s.strip_suffix(".wal").unwrap_or(s)))
        .collect())
}
