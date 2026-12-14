//! Import the existing Go consumer's CRC32C-framed, half-hour WAL files.
use super::*;
use crc_fast::{CrcAlgorithm, checksum};
use rusqlite::{OptionalExtension, params};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufReader, Read, Seek, SeekFrom},
    time::Instant,
};

fn number(p: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(p[offset..offset + 4].try_into().unwrap())
}

fn import_file(db: &mut Connection, path: &Path) -> io::Result<()> {
    let mut file = BufReader::new(fs::File::open(path)?);
    let name = path.to_string_lossy();
    let mut offset: i64 = db
        .query_row("SELECT offset FROM cursor WHERE path=?", [&*name], |row| {
            row.get(0)
        })
        .optional()
        .map_err(error)?
        .unwrap_or(0);
    if file.get_ref().metadata()?.len() == offset as u64 {
        // The Go appenders rotate every half hour. Retire the spool
        // only after a previous transaction imported the complete file
        // and it has been idle for a full day.
        if file
            .get_ref()
            .metadata()?
            .modified()?
            .elapsed()
            .is_ok_and(|t| t.as_secs() >= 86_400)
        {
            fs::remove_file(path)?;
            db.execute("DELETE FROM cursor WHERE path=?", [&*name])
                .map_err(error)?;
        }
        return Ok(());
    }
    file.seek(SeekFrom::Start(offset as u64))?;
    let tx = db.transaction().map_err(error)?;
    let mut header = [0; 5];
    let mut buf = Vec::new();
    loop {
        match file.read_exact(&mut header) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            result => result?,
        }
        let length = number(&header, 1) as usize;
        let mut valid = false;
        if header[0] == 0xfd && (38..=38 + 65536).contains(&length) {
            buf.resize(length + 8, 0);
            match file.read_exact(&mut buf) {
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
                result => result?,
            }
            let p = &buf[..length];
            valid = p[0] == 1
                && number(&buf, length + 4) as usize == length
                && checksum(CrcAlgorithm::Crc32Iscsi, p) as u32 == number(&buf, length);
            if valid {
                let time = i64::from_be_bytes(p[1..9].try_into().unwrap()) / 1_000_000;
                tx.execute(
                    "INSERT INTO observations(kind,deployment,time,data) VALUES(1,?,?,?)",
                    params![number(p, 17), time, p],
                )
                .map_err(error)?;
                offset += (length + 13) as i64;
            }
        }
        if !valid {
            // A torn writer can leave a partial record before another writer's frame.
            offset += 1;
            file.seek(SeekFrom::Start(offset as u64))?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO cursor VALUES(?,?)",
        params![&*name, offset],
    )
    .map_err(error)?;
    tx.commit().map_err(error)
}

pub(super) fn import(db: &mut Connection, root: &Path) -> io::Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    for dir in fs::read_dir(root)? {
        let dir = dir?;
        if !dir.file_type()?.is_dir() {
            continue;
        }
        for entry in fs::read_dir(dir.path())? {
            let path = entry?.path();
            if path.extension().is_some_and(|v| v == "wal") {
                import_file(db, &path)?;
            }
        }
    }
    Ok(())
}

fn fields(out: &mut BTreeMap<String, String>, name: &str, value: &Value) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let path = if name.is_empty() {
                    k.clone()
                } else {
                    format!("{name}.{k}")
                };
                fields(out, &path, v)
            }
        }
        Value::String(v) => {
            out.insert(name.into(), v.clone());
        }
        _ => {
            out.insert(name.into(), value.to_string());
        }
    }
}

fn record(p: &[u8], node_id: u64, time: i64, raw: bool) -> LogRecord {
    let line = &p[38..];
    let mut out = LogRecord {
        node_id,
        time,
        version: number(p, 9),
        run: number(p, 13),
        ordinal: number(p, 25),
        stream: p[29] as i32,
        seq: u64::from_be_bytes(p[30..38].try_into().unwrap()),
        raw: raw.then(|| line.to_vec()),
        ..Default::default()
    };
    if let Ok(v @ Value::Object(_)) = serde_json::from_slice(line) {
        fields(&mut out.fields, "", &v);
        out.level = out
            .fields
            .remove("level")
            .unwrap_or_default()
            .trim()
            .to_uppercase();
        out.message = out
            .fields
            .remove("msg")
            .or_else(|| out.fields.remove("message"))
            .unwrap_or_default();
    } else {
        out.message = String::from_utf8_lossy(line).trim().to_owned();
    }
    out
}

fn accepts(row: &LogRecord, f: &Filter) -> bool {
    let val = match f.field.as_str() {
        "" | "msg" | "message" => Some(row.message.clone()),
        "level" => Some(row.level.clone()),
        "version" => Some(row.version.to_string()),
        "node" => Some(row.node_id.to_string()),
        "run" => Some(row.run.to_string()),
        "instance_ordinal" => Some(row.ordinal.to_string()),
        "stream" => Some(if row.stream == 0 { "stdout" } else { "stderr" }.into()),
        name => row.fields.get(name).cloned(),
    };
    let value = val.as_deref().unwrap_or_default();
    let numeric = |s: &str| s.parse::<f64>().ok();
    let eq = |v: &String| {
        value == v || !f.text && numeric(v).zip(numeric(value)).is_some_and(|(a, b)| a == b)
    };
    let any = val.is_some() && f.values.iter().any(eq);
    let contains = val.is_some() && f.values.iter().any(|v| value.contains(v));
    match f.operator.as_str() {
        "exists" => val.is_some(),
        "not_exists" => val.is_none(),
        "eq" | "in" => any,
        "neq" => !any,
        "contains" => contains,
        "not_contains" => !contains,
        op => numeric(value)
            .zip(f.values.first().and_then(|v| numeric(v)))
            .is_some_and(|(a, b)| match op {
                "gt" => a > b,
                "gte" => a >= b,
                "lt" => a < b,
                "lte" => a <= b,
                _ => false,
            }),
    }
}

pub(super) fn deployment(scope: &WorkloadFilter) -> io::Result<u64> {
    match scope.component {
        Some(NodeComponent::Agent) => Ok(0),
        Some(NodeComponent::Net) => Ok(1),
        None => scope
            .deployment_id
            .ok_or(io::ErrorKind::InvalidInput.into()),
    }
}

pub(super) fn query(db: &Connection, node: u64, q: LogQuery) -> io::Result<LogResults> {
    let started = Instant::now();
    let deployment = deployment(&q.scope)?;
    let ordinal = if let Some(id) = q.scope.instance_id {
        let mapped = db
            .query_row(
                "SELECT version,ordinal FROM instances WHERE id=? AND deployment=?",
                params![id, deployment],
                |r| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?)),
            )
            .optional()
            .map_err(error)?;
        let Some(pair) = mapped else {
            return Ok(LogResults {
                warnings: vec!["instance metadata unavailable".into()],
                ..Default::default()
            });
        };
        Some(pair)
    } else {
        None
    };
    let limit = if q.limit == 0 {
        200
    } else {
        q.limit.min(10000)
    } as usize;
    let end = q.time.end.unwrap_or_else(now_ms);
    let start = q
        .time
        .start
        .unwrap_or_else(|| end.saturating_sub(86_400_000));
    if start > end || q.histogram_buckets > 4096 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut out = LogResults::default();
    out.stats.start = start;
    out.stats.end = end;
    if q.histogram_buckets > 0 {
        out.histogram = Some(Histogram {
            start,
            bucket_ms: end
                .abs_diff(start)
                .saturating_add(1)
                .div_ceil(q.histogram_buckets as u64),
            counts_by_level: BTreeMap::new(),
        });
    }
    let mut records = BTreeMap::new();
    let mut counts: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut sizes = 0;
    archive::scan(db, 1, deployment, start, end, |time, bytes| {
        out.stats.scanned += 1;
        if q.scope.version.is_some_and(|v| number(bytes, 9) != v)
            || q.scope.run.is_some_and(|v| number(bytes, 13) != v)
            || ordinal.is_some_and(|(v, o)| number(bytes, 9) != v || number(bytes, 25) != o)
        {
            return Ok(());
        }
        let row = record(bytes, node, time, q.include_raw);
        if !q.filters.iter().all(|f| accepts(&row, f)) {
            return Ok(());
        }
        out.stats.matched += 1;
        if let Some(hist) = &mut out.histogram {
            let values = hist
                .counts_by_level
                .entry(row.level.clone())
                .or_insert_with(|| vec![0; q.histogram_buckets as usize]);
            values[(time.abs_diff(start) / hist.bucket_ms) as usize] += 1;
        }
        if out.stats.sampled < 10000 {
            for (key, value) in &row.fields {
                *counts
                    .entry(key.clone())
                    .or_default()
                    .entry(value.clone())
                    .or_default() += 1;
            }
            out.stats.sampled += 1;
        }
        let size = bytes.len() * 2 + 96;
        sizes += size;
        records.insert((time, row.seq, out.stats.scanned), (row, size));
        while records.len() > limit || sizes > 4 << 20 {
            let removed = if q.newest_first {
                records.pop_first()
            } else {
                records.pop_last()
            };
            sizes -= removed.unwrap().1.1;
        }
        Ok(())
    })?;
    out.records = records.into_values().map(|v| v.0).collect();
    if q.newest_first {
        out.records.reverse()
    }
    out.stats.truncated = out.stats.matched > out.records.len() as u64;
    for (name, vals) in counts {
        let total = vals.values().sum::<u64>();
        let distinct = vals.len() as u64;
        let mut sorted: Vec<_> = vals.into_iter().collect();
        sorted.sort_by_key(|v| std::cmp::Reverse(v.1));
        let top = sorted.into_iter().take(10).collect::<BTreeMap<_, _>>();
        out.fields.push(FieldStats {
            name,
            coverage: total as f64 / out.stats.sampled as f64,
            distinct,
            other: total - top.values().sum::<u64>(),
            top,
        });
    }
    out.stats.took_ms = started.elapsed().as_millis() as u32;
    Ok(out)
}
