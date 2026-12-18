use super::parquet::{Key, Row, Tally};
use super::*;
use crate::disk::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
};
use worker_store::logs::{self as catalog, File as Entry, Marker};

fn bucket(name: &str) -> Option<(u32, u32)> {
    let (date, clock) = name.strip_suffix(".wal")?.split_once('_')?;
    if clock.len() != 4 || !clock.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hour: u32 = clock[..2].parse().ok()?;
    let minutes: u32 = clock[2..].parse().ok()?;
    if hour >= 24 || !matches!(minutes, 0 | 30) {
        return None;
    }
    Some((parse_date(date)?, hour * 2 + minutes / 30))
}

fn number(p: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(p[offset..offset + 4].try_into().unwrap())
}

// The marker points at the start of the last committed frame. A torn
// append can be followed by another producer's frame in the same bucket.
pub(super) fn frames(
    file: &File,
    range: std::ops::Range<u64>,
    skip: Option<u64>,
    mut visit: impl FnMut(Key, i32, &[u8], u64, u64) -> io::Result<()>,
) -> io::Result<()> {
    let capacity = (range.end - range.start).min(128 * 1024) as usize;
    let mut file = BufReader::with_capacity(capacity, file);
    let mut offset = range.start;
    file.seek(SeekFrom::Start(offset))?;
    let mut buf = Vec::new();
    let mut header = [0; 5];
    while offset < range.end {
        match file.read_exact(&mut header) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            result => result?,
        }
        let len = number(&header, 1) as usize;
        let mut consumed = 5;
        if header[0] == 0xfd && (38..=38 + 65536).contains(&len) {
            buf.resize(len + 8, 0);
            match file.read_exact(&mut buf) {
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    // A torn payload may be followed by a shorter intact
                    // frame. Keep looking without advancing the marker.
                    offset += 1;
                    file.seek(SeekFrom::Start(offset))?;
                    continue;
                }
                result => result?,
            }
            consumed += buf.len() as i64;
            let p = &buf[..len];
            if p[0] == 1
                && number(&buf, len + 4) as usize == len
                && checksum(CrcAlgorithm::Crc32Iscsi, p) as u32 == number(&buf, len)
            {
                let size = (len + 13) as u64;
                if Some(offset) != skip {
                    let key = Key {
                        time: i64::from_be_bytes(p[1..9].try_into().unwrap()),
                        node: number(p, 21) as i32,
                        ordinal: number(p, 25) as i32,
                        run: number(p, 13) as i32,
                        stream: p[29].into(),
                        seq: i64::from_be_bytes(p[30..38].try_into().unwrap()),
                    };
                    visit(key, number(p, 9) as i32, &p[38..], offset, size)?;
                }
                offset += size;
                continue;
            }
        }
        offset += 1;
        file.seek_relative(1 - consumed)?;
    }
    Ok(())
}

fn day_dir(store: &Store, dep: u64, day: u32) -> io::Result<PathBuf> {
    Ok(store.archive.join(dep.to_string()).join(date(day)?))
}
pub(crate) fn path(store: &Store, f: &Entry) -> io::Result<PathBuf> {
    Ok(day_dir(store, f.deployment, f.day)?.join(f.name()))
}

pub(super) fn archives(
    store: &Store,
    dep: u64,
    start: i64,
    end: i64,
    filters: &[Filter],
) -> io::Result<Vec<Entry>> {
    let mut files = Vec::new();
    let required: Vec<_> = filters
        .iter()
        .filter(|f| {
            !super::matches_missing(f)
                && !matches!(
                    f.field.as_str(),
                    "" | "msg"
                        | "message"
                        | "level"
                        | "version"
                        | "node"
                        | "run"
                        | "instance_ordinal"
                        | "stream"
                )
        })
        .collect();
    for file in catalog::files(&store.shared, &dep.to_be_bytes())? {
        if file.min_time / 1_000_000 < end && file.max_time / 1_000_000 >= start {
            if !required.is_empty() {
                let keys = file.variants(&store.shared)?;
                if required
                    .iter()
                    .any(|f| !keys.iter().any(|k| k.key == f.field))
                {
                    continue;
                }
            }
            files.push(file);
        }
    }
    Ok(files)
}

pub(super) fn buckets(
    store: &Store,
    dep: u64,
    start: i64,
    end: i64,
) -> io::Result<Vec<spool::Bucket>> {
    let mut buckets = Vec::new();
    let dir = store.logs.join(dep.to_string());
    let marker = Marker::load(&store.shared, dep)?;
    for name in names(&dir)? {
        let Some(pos) = bucket(&name) else { continue };
        let from = i64::from(pos.0) * DAY + i64::from(pos.1) * BUCKET;
        if from >= end
            || from + BUCKET <= start
            || marker.as_ref().is_some_and(|m| pos < (m.day, m.bucket))
        {
            continue;
        }
        let skip = marker
            .as_ref()
            .filter(|m| pos == (m.day, m.bucket))
            .map(|m| m.byte_offset);
        buckets.push(spool::Bucket {
            path: dir.join(name),
            skip,
        });
    }
    Ok(buckets)
}

struct Written {
    file: Entry,
    keys: Vec<catalog::Variant>,
    summary: summary::Summary,
    tmp: PathBuf,
}

impl Written {
    fn publish(&self, dir: &Path, tx: &mut Batch) -> io::Result<()> {
        self.file.insert(tx, &self.keys)?;
        tx.put(
            LOG_FILE_AGGREGATES,
            self.file.key(),
            serde_json::to_vec(&self.summary)?,
        );
        fs::rename(&self.tmp, dir.join(self.file.name()))
    }
}

fn write(
    dir: &Path,
    dep: u64,
    day: u32,
    level: u32,
    now: i64,
    rows: impl Iterator<Item = io::Result<Row>>,
    dense: &parquet::Dense,
) -> io::Result<Written> {
    let seq = (getrandom::u64().map_err(|e| io::Error::other(e.to_string()))? >> 1) as i64;
    let tmp = dir.join(format!("{seq}.parquet.tmp"));
    let out = parquet::write(&tmp, dep, rows, dense)?;
    let file = Entry {
        deployment: dep,
        day,
        level,
        node: out.first.node as u64,
        seq,
        min_time: out.first.time,
        max_time: out.last.time,
        rows: out.count,
        size: out.size,
        created_at: now,
        sha256: String::new(),
    };
    Ok(Written {
        file,
        keys: out.keys,
        summary: out.summary,
        tmp,
    })
}

fn plan(rows: &[Row]) -> parquet::Dense {
    let mut tally = Tally::default();
    for r in rows {
        tally.add(&shred::parse(&r.raw), true)
    }
    tally.plan()
}

fn commit(store: &Store, dep: u64, rows: &mut Vec<Row>, marker: &mut Marker) -> io::Result<()> {
    let dir = day_dir(store, dep, marker.day)?;
    mkdir(&dir)?;
    let dense = plan(rows);
    rows.sort_by_key(|r| r.key);
    let output = write(
        &dir,
        dep,
        marker.day,
        1,
        marker.updated_at,
        rows.drain(..).map(Ok),
        &dense,
    )?;
    marker.file = output.file.name();
    let mut tx = Batch::default();
    output.publish(&dir, &mut tx)?;
    marker.save(&mut tx, dep)?;
    File::open(&dir)?.sync_all()?;
    store.shared.commit(tx)
}

fn collect(store: &Store, dep: u64, now: i64, live: bool) -> io::Result<()> {
    let dir = store.logs.join(dep.to_string());
    let mut marker = Marker::load(&store.shared, dep)?.unwrap_or_default();
    let mut rows = vec![];
    let mut bytes = 0;
    let mut buckets = vec![];
    // The common case for a live producer needs only a size check.
    if live {
        let mut pending = 0;
        for name in names(&dir)? {
            let Some(pos) = bucket(&name) else { continue };
            if pos < (marker.day, marker.bucket)
                || now >= (i64::from(pos.0) + 1) * DAY + 60_000
                || pos == (marker.day, marker.bucket)
                    && !marker.file.is_empty()
                    && now > i64::from(pos.0) * DAY + (i64::from(pos.1) + 1) * BUCKET + 60_000
            {
                pending = 64_000_000;
                break;
            }
            let mut size = dir.join(name).metadata()?.len();
            if pos == (marker.day, marker.bucket) {
                size = size.saturating_sub(marker.byte_offset)
            }
            pending += size;
        }
        if pending < 64_000_000 {
            return Ok(());
        }
    }
    for name in names(&dir)? {
        let Some(pos) = bucket(&name) else { continue };
        let start = i64::from(pos.0) * DAY + i64::from(pos.1) * BUCKET;
        let path = dir.join(name);
        if pos < (marker.day, marker.bucket) || start + BUCKET < (now / DAY - 30) * DAY {
            fs::remove_file(path)?;
            continue;
        }
        let skip = (pos == (marker.day, marker.bucket) && !marker.file.is_empty())
            .then_some(marker.byte_offset);
        if !rows.is_empty() && pos.0 != marker.day {
            if now < (i64::from(marker.day) + 1) * DAY + 60_000 && live {
                break;
            }
            commit(store, dep, &mut rows, &mut marker)?;
            bytes = 0;
        }
        frames(
            &File::open(&path)?,
            skip.unwrap_or(0)..u64::MAX,
            skip,
            |key, version, raw, offset, size| {
                marker = Marker {
                    day: pos.0,
                    bucket: pos.1,
                    byte_offset: offset,
                    record_time: key.time,
                    updated_at: now,
                    file: String::new(),
                };
                rows.push(Row {
                    key,
                    version,
                    raw: raw.to_vec(),
                });
                bytes += size;
                if bytes >= 64_000_000 {
                    commit(store, dep, &mut rows, &mut marker)?;
                    bytes = 0;
                }
                Ok(())
            },
        )?;
        buckets.push((pos, start, path));
    }
    if !rows.is_empty() && (!live || now >= (i64::from(marker.day) + 1) * DAY + 60_000) {
        commit(store, dep, &mut rows, &mut marker)?;
    }
    if let Some(m) = Marker::load(&store.shared, dep)? {
        for (pos, start, path) in buckets {
            if pos < (m.day, m.bucket) {
                fs::remove_file(path)?
            } else if pos == (m.day, m.bucket) && now > start + BUCKET + 60_000 {
                let mut complete = false;
                let size = path.metadata()?.len();
                let rest = size.saturating_sub(m.byte_offset);
                if (1..=65587).contains(&rest) {
                    let mut f = File::open(&path)?;
                    f.seek(SeekFrom::Start(m.byte_offset))?;
                    let mut tail = Vec::new();
                    f.read_to_end(&mut tail)?;
                    complete = tail.len() >= 51
                        && tail[0] == 0xfd
                        && number(&tail, 1) as usize + 13 == tail.len()
                        && tail[5] == 1
                        && number(&tail, tail.len() - 4) == number(&tail, 1)
                        && number(&tail, tail.len() - 8)
                            == checksum(CrcAlgorithm::Crc32Iscsi, &tail[5..tail.len() - 8]) as u32
                        && i64::from_be_bytes(tail[6..14].try_into().unwrap()) == m.record_time;
                }
                if complete {
                    fs::remove_file(path)?
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn recover(store: &Store) -> io::Result<()> {
    for key in store.shared.keys(LOG_MARKERS, &[])? {
        let dep = u64::from_be_bytes(key.try_into().unwrap());
        let m = Marker::load(&store.shared, dep)?.unwrap();
        let dir = day_dir(store, dep, m.day)?;
        if dir.join(&m.file).try_exists()? {
            continue;
        }
        for f in catalog::files(&store.shared, &dep.to_be_bytes())? {
            if f.day == m.day && f.name() == m.file {
                let tmp = dir.join(format!("{}.parquet.tmp", f.seq));
                if tmp.try_exists()? {
                    fs::rename(tmp, dir.join(&m.file))?;
                    File::open(&dir)?.sync_all()?;
                }
            }
        }
    }
    Ok(())
}

const TARGET: u64 = 256 << 20;
fn rollup(store: &Store, dep: u64, day: u32, files: &[Entry], now: i64) -> io::Result<()> {
    let dir = day_dir(store, dep, day)?;
    let total = files.iter().map(|f| f.size).sum::<u64>();
    let info = rustix::fs::statvfs(&dir)?;
    if info.f_bavail * info.f_frsize < 2 * total {
        return Err(io::ErrorKind::StorageFull.into());
    }
    let count = files.iter().map(|f| f.rows).sum::<u64>();
    // The first pass sets a common schema for all output parts. The
    // second keeps one head per sorted input, even for multi-GB days.
    let mut tally = Tally::default();
    for f in files {
        for row in parquet::read(&dir.join(f.name()), None)? {
            tally.add(&shred::parse(&row?.raw), true);
        }
    }
    let dense = tally.plan();
    let mut readers = Vec::new();
    let mut heads = BTreeMap::new();
    for (index, f) in files.iter().enumerate() {
        let mut reader = parquet::read(&dir.join(f.name()), None)?;
        if let Some(row) = reader.next().transpose()? {
            heads.insert((row.key, index), row);
        }
        readers.push(reader);
    }
    let mut merged = std::iter::from_fn(|| {
        let ((_, index), row) = heads.pop_first()?;
        match readers[index].next() {
            Some(Ok(next)) => {
                heads.insert((next.key, index), next);
            }
            Some(Err(e)) => return Some(Err(e)),
            None => {}
        }
        Some(Ok(row))
    })
    .peekable();
    let per_file =
        (u128::from(count) * u128::from(TARGET)).div_ceil(u128::from(total.max(TARGET))) as usize;
    let mut tx = Batch::default();
    let mut written = 0;
    let mut low = i64::MAX;
    let mut high = i64::MIN;
    while merged.peek().is_some() {
        let output = write(
            &dir,
            dep,
            day,
            2,
            now,
            merged.by_ref().take(per_file),
            &dense,
        )?;
        let out = &output.file;
        written += out.rows;
        low = low.min(out.min_time);
        high = high.max(out.max_time);
        output.publish(&dir, &mut tx)?;
    }
    if written != count
        || Some(low) != files.iter().map(|f| f.min_time).min()
        || Some(high) != files.iter().map(|f| f.max_time).max()
    {
        return Err(io::Error::other("log roll-up does not match input catalog"));
    }
    File::open(&dir)?.sync_all()?;
    for f in files {
        f.delete(&mut tx)
    }
    store.shared.commit(tx)?;
    // The next sweep reclaims the superseded inputs after the grace period.
    Ok(())
}

pub(crate) fn reconcile(store: &Store, now: i64) -> io::Result<()> {
    let cutoff = now / DAY - 30;
    let mut keep = BTreeSet::new();
    let mut tx = Batch::default();
    for f in catalog::files(&store.shared, &[])? {
        let p = path(store, &f)?;
        if i64::from(f.day) < cutoff || (now - f.created_at >= 60_000 && !p.try_exists()?) {
            f.delete(&mut tx);
        } else {
            keep.insert(p);
        }
    }
    store.shared.commit(tx)?;
    for name in names(&store.archive)? {
        if name.parse::<u64>().is_err() {
            continue;
        }
        let base = store.archive.join(name);
        for day in names(&base)? {
            let Some(number) = parse_date(&day) else {
                continue;
            };
            let dir = base.join(day);
            if i64::from(number) < cutoff {
                fs::remove_dir_all(dir)?;
                continue;
            }
            for file in names(&dir)? {
                let p = dir.join(&file);
                if !keep.contains(&p)
                    && (file.ends_with(".parquet.tmp")
                        || file.starts_with('L') && file.ends_with(".parquet"))
                    && p.metadata()?
                        .modified()?
                        .elapsed()
                        .is_ok_and(|d| d.as_secs() >= 60)
                    && (file.ends_with(".tmp") || parquet::written_by_rust(&p)?)
                {
                    fs::remove_file(p)?
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn maintain(store: &Store, now: i64) -> io::Result<()> {
    recover(store)?;
    reconcile(store, now)?;
    let live: BTreeSet<_> = store
        .builds
        .lock()
        .unwrap()
        .live
        .values()
        .filter(|v| v.2.producing)
        .map(|v| v.0)
        .collect();
    for name in names(&store.logs)? {
        if let Ok(dep) = name.parse::<u64>() {
            collect(store, dep, now, dep <= 1 || live.contains(&dep))?
        }
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for f in catalog::files(&store.shared, &[])? {
        if f.level == 1 && f.sha256.is_empty() {
            groups.entry((f.deployment, f.day)).or_default().push(f)
        }
    }
    for (&(dep, day), files) in &groups {
        if files.len() > 1
            && (files.iter().map(|f| f.size).sum::<u64>() >= TARGET
                || now >= (i64::from(day) + 1) * DAY + 900_000)
        {
            rollup(store, dep, day, files, now)?;
        }
    }
    for mut f in catalog::files(&store.shared, &[])? {
        if f.deployment == 0 || !f.sha256.is_empty() {
            continue;
        }
        if f.level == 1
            && (now < (i64::from(f.day) + 1) * DAY + BUCKET
                || groups[&(f.deployment, f.day)].len() != 1)
        {
            continue;
        }
        f.sha256 = hex::encode(digest(&mut File::open(path(store, &f)?)?, f.size)?);
        store
            .shared
            .put(LOG_FILES, f.key(), serde_json::to_vec(&f)?)?;
    }
    Ok(())
}
