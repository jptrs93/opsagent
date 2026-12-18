//! Scan the committed Parquet files and the uncommitted WAL suffix with
//! the same typed predicate and ordering.
use super::*;
use crc_fast::{CrcAlgorithm, checksum};
use std::{collections::BTreeMap, fs, time::Instant};
pub(super) mod collector;
mod parquet;
pub(super) mod scan;
mod shred;
pub(super) mod spool;
mod summary;

fn matches_missing(f: &Filter) -> bool {
    matches!(f.operator.as_str(), "not_exists" | "neq" | "not_contains")
        || f.operator == "in" && f.values.iter().any(String::is_empty)
}

fn stream_name(n: i32) -> String {
    match n {
        0 => "stdout".into(),
        1 => "stderr".into(),
        n => n.to_string(),
    }
}

fn same_text(s: &str, v: &str) -> bool {
    if s.is_ascii() && v.is_ascii() {
        s.eq_ignore_ascii_case(v)
    } else {
        s.to_lowercase() == v.to_lowercase()
    }
}

fn accepts(f: &Filter, val: Option<(usize, &str)>) -> bool {
    use shred::*;
    let op = f.operator.as_str();
    let Some((kind, s)) = val else {
        return matches_missing(f);
    };
    if op == "exists" || op == "not_exists" {
        return op == "exists";
    }
    if matches!(op, "contains" | "not_contains") {
        let lower = s.to_lowercase();
        return f.values.iter().any(|v| lower.contains(v)) != (op == "not_contains");
    }
    let found = f.values.iter().any(|v| {
        if kind == STR {
            return matches!(op, "eq" | "neq" | "in")
                && (same_text(s, v)
                    || s.starts_with('[')
                        && serde_json::from_str::<Vec<Value>>(s).is_ok_and(|a| {
                            a.iter().any(|x| match x.as_str() {
                                Some(text) => same_text(text, v),
                                None => same_text(&x.to_string(), v),
                            })
                        }));
        }
        if f.text {
            return false;
        }
        if kind == BOOL {
            return matches!(op, "eq" | "neq" | "in") && s.eq_ignore_ascii_case(v);
        }
        let cmp = if let (Ok(a), Ok(b)) = (s.parse::<i64>(), v.trim().parse::<i64>()) {
            a.cmp(&b)
        } else if let (Ok(a), Ok(b)) = (s.parse::<f64>(), v.trim().parse::<f64>()) {
            let Some(c) = a.partial_cmp(&b) else {
                return false;
            };
            c
        } else {
            return false;
        };
        match op {
            "gt" => cmp.is_gt(),
            "gte" => cmp.is_ge(),
            "lt" => cmp.is_lt(),
            "lte" => cmp.is_le(),
            _ => cmp.is_eq(),
        }
    });
    found != (op == "neq")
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

const SAMPLE: usize = 5000;

fn histogram(start: i64, end: i64, requested: u32) -> (Histogram, usize) {
    // Align to the same UTC boundaries on every worker as the window slides.
    const STEPS: [u64; 21] = [
        10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 30000, 60000, 120000, 300000, 600000,
        1800000, 3600000, 10800000, 21600000, 43200000, 86400000,
    ];
    let ideal = end.abs_diff(start).div_ceil(requested.min(300) as u64);
    let bucket_ms = STEPS
        .into_iter()
        .find(|&n| n >= ideal)
        .unwrap_or_else(|| ideal.div_ceil(86400000) * 86400000);
    let start = start - start.rem_euclid(bucket_ms as i64);
    let n = end.abs_diff(start).div_ceil(bucket_ms) as usize;
    let counts_by_level = ["ERROR", "WARN", "INFO", "DEBUG"]
        .map(|l| (l.to_owned(), vec![0; n]))
        .into();
    (
        Histogram {
            start,
            bucket_ms,
            counts_by_level,
        },
        n,
    )
}

#[derive(Default)]
struct FieldCounts {
    rows: u64,
    values: BTreeMap<String, u64>,
}
fn sample(counts: &mut BTreeMap<String, FieldCounts>, row: &LogRecord) {
    let mut record = |name: &str, value: &str| {
        if counts.len() >= 200 && !counts.contains_key(name) {
            return;
        }
        let field = counts.entry(name.to_owned()).or_default();
        field.rows += 1;
        if value.starts_with('[')
            && let Ok(arr) = serde_json::from_str::<Vec<Value>>(value)
        {
            for v in arr {
                let v = match v {
                    Value::String(s) => s,
                    v => v.to_string(),
                };
                *field.values.entry(v).or_default() += 1;
            }
        } else {
            *field.values.entry(value.to_owned()).or_default() += 1;
        }
    };
    if !row.level.is_empty() {
        record("level", &row.level)
    }
    record("version", &row.version.to_string());
    record("node", &row.node_id.to_string());
    record("run", &row.run.to_string());
    record("instance_ordinal", &row.ordinal.to_string());
    record("stream", &stream_name(row.stream));
    for (name, value) in &row.fields {
        if !matches!(
            name.as_str(),
            "level" | "version" | "node" | "run" | "instance_ordinal" | "stream"
        ) {
            record(name, value);
        }
    }
}

pub(super) fn query(store: &Store, mut q: LogQuery) -> io::Result<LogResults> {
    let started = Instant::now();
    let deployment = deployment(&q.scope)?;
    let ordinal = if let Some(id) = q.scope.instance_id {
        let mapped = store
            .shared
            .get(INSTANCES, &id.to_be_bytes())?
            .map(|bytes| serde_json::from_slice::<(u64, u32, u32)>(&bytes))
            .transpose()?
            .and_then(|(dep, v, o)| (dep == deployment).then_some((v, o)));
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
        SAMPLE
    } else {
        (q.limit as usize).min(SAMPLE)
    };
    let end = q.time.end.unwrap_or_else(now_ms);
    let start = q
        .time
        .start
        .unwrap_or_else(|| end.saturating_sub(43_200_000));
    if start >= end
        || start.checked_mul(1_000_000).is_none()
        || end.checked_mul(1_000_000).is_none()
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut out = LogResults::default();
    out.stats.start = start;
    out.stats.end = end;
    let mut counts = BTreeMap::new();
    for f in &mut q.filters {
        match f.operator.as_str() {
            "gt" | "gte" | "lt" | "lte"
                if !f.text
                    && f.values
                        .first()
                        .is_some_and(|v| v.trim().parse::<f64>().is_ok_and(f64::is_finite)) => {}
            "contains" | "not_contains" => {
                for v in &mut f.values {
                    *v = v.to_lowercase();
                }
            }
            "eq" | "neq" | "in" | "exists" | "not_exists" => {}
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
    }
    let records = scan::run(store, deployment, &q, ordinal, &mut out)?;
    let mut sizes = 0;
    for r in records {
        let line = shred::parse(&r.raw);
        let size = (r.raw.len() + 38) * 2 + 96;
        let row = LogRecord {
            time: r.key.time.div_euclid(1_000_000),
            node_id: r.key.node as u64,
            version: r.version as u32,
            run: r.key.run as u32,
            stream: r.key.stream,
            ordinal: r.key.ordinal as u32,
            seq: r.key.seq as u64,
            level: line.level,
            message: line.message,
            fields: line
                .fields
                .into_iter()
                .map(|(name, (_, v))| (name, v))
                .collect(),
            raw: q.include_raw.then_some(r.raw),
        };
        sample(&mut counts, &row);
        out.stats.sampled += 1;
        sizes += size;
        if out.records.len() < limit && sizes <= 4 << 20 {
            out.records.push(row)
        }
    }
    out.stats.truncated = out.stats.matched > out.records.len() as u64;
    for (name, field) in counts {
        let vals = field.values;
        let total = vals.values().sum::<u64>();
        let distinct = vals.len() as u64;
        let mut sorted: Vec<_> = vals.into_iter().collect();
        sorted.sort_by_key(|v| std::cmp::Reverse(v.1));
        let top = sorted.into_iter().take(10).collect::<BTreeMap<_, _>>();
        out.fields.push(FieldStats {
            name,
            coverage: field.rows as f64 / out.stats.sampled as f64,
            distinct,
            other: total - top.values().sum::<u64>(),
            top,
        });
    }
    out.stats.took_ms = started.elapsed().as_millis() as u32;
    Ok(out)
}
