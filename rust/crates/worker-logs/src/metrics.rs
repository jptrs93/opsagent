//! The child sends Go sampler records. Convert once on ingestion so a
//! query only needs the sample, its source, and the requested time grid.
use super::*;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Instant};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Debug, Default, Serialize, Deserialize, Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
struct Key {
    id: u64,
    ordinal: u32,
    version: u32,
    run: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Point {
    key: Key,
    terminal: bool,
    counters: BTreeMap<String, i64>,
    gauges: BTreeMap<String, f64>,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn snake(field: &str) -> String {
    let mut out = String::new();
    let mut previous_lower = false;
    let mut chars = field.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_ascii_uppercase()
            && !out.is_empty()
            && (previous_lower || chars.peek().is_some_and(char::is_ascii_lowercase))
        {
            out.push('_');
        }
        previous_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        out.push(ch.to_ascii_lowercase());
    }
    out
}

fn kind(name: &str) -> i32 {
    if name.starts_with("volume_") {
        3
    } else if name.starts_with("load") || name.contains("_avg") {
        2
    } else if name.starts_with("net_")
        || name.starts_with("io_")
        || name.ends_with("_usec")
        || matches!(name, "mem_oom" | "mem_oom_kill" | "cpu_nr_throttled")
    {
        0
    } else {
        1
    }
}

impl Point {
    fn read(v: &Value, node: bool) -> io::Result<Self> {
        let mut p = Self::default();
        let c = if node { v } else { &v["Cgroup"] };
        if !node {
            let key = &v["Key"];
            let id = |name: &str| key[name].as_u64().ok_or_else(invalid);
            p.key = Key {
                id: id("InstanceID")?,
                ordinal: id("Ordinal")? as u32,
                version: id("DeploymentVersion")? as u32,
                run: id("Run")? as u32,
            };
            p.terminal = v["Terminal"].as_bool().unwrap_or(false);
        }
        for (label, data) in [
            ("cpu", &c["CPU"]),
            ("mem", &c["Memory"]),
            ("io", &c["IO"]),
            ("net", &v["Net"]),
            ("tcp", &v["Net"]["TCP"]),
            ("fs_data", &v["DataFS"]),
            ("volume", &v["Volume"]),
            ("", &v["Load"]),
        ] {
            if let Some(fields) = data.as_object() {
                for (k, x) in fields {
                    let suffix = snake(k);
                    let name = if label.is_empty() || suffix.starts_with("swap_") {
                        suffix
                    } else {
                        format!("{label}_{suffix}")
                    };
                    if kind(&name) == 0 {
                        if let Some(i) = x.as_i64() {
                            p.counters.insert(name, i);
                        }
                    } else if let Some(n) = x.as_f64() {
                        p.gauges.insert(name, n);
                    }
                }
            }
        }
        for (prefix, object) in [
            ("cpu", "CPUPressure"),
            ("mem", "MemoryPressure"),
            ("io", "IOPressure"),
        ] {
            for typ in ["Full", "Some"] {
                let line = &c[object][typ];
                let base = format!("psi_{prefix}_{}", typ.to_lowercase());
                for avg in ["Avg10", "Avg60", "Avg300"] {
                    if let Some(n) = line[avg].as_f64() {
                        p.gauges.insert(format!("{base}_{}", avg.to_lowercase()), n);
                    }
                }
                if let Some(n) = line["TotalUsec"].as_i64() {
                    p.counters.insert(format!("{base}_total_usec"), n);
                }
            }
        }
        for (key, val) in [("pids", &c["Pids"]), ("open_fds", &v["OpenFDs"])] {
            if let Some(n) = val.as_f64() {
                p.gauges.insert(key.into(), n);
            }
        }
        for (name, total, free) in [
            ("mem_used", "mem_total", "mem_available"),
            ("swap_used", "swap_total", "swap_free"),
            (
                "fs_data_used_bytes",
                "fs_data_total_bytes",
                "fs_data_free_bytes",
            ),
            (
                "fs_data_inodes_used",
                "fs_data_inodes_total",
                "fs_data_inodes_free",
            ),
        ] {
            if let (Some(a), Some(b)) = (p.gauges.get(total), p.gauges.get(free)) {
                p.gauges.insert(name.into(), (a - b).max(0.));
            }
        }
        Ok(p)
    }
}

pub(super) fn insert(db: &mut Connection, kind: i32, data: Value) -> io::Result<()> {
    let values = if kind == 2 {
        data.as_array().ok_or_else(invalid)?.as_slice()
    } else {
        std::slice::from_ref(&data)
    };
    let tx = db.transaction().map_err(error)?;
    for value in values {
        let dep = if kind == 2 {
            value["Key"]["DeploymentID"].as_u64().ok_or_else(invalid)?
        } else {
            0
        };
        let t = value["Time"].as_str().ok_or_else(invalid)?;
        let time = (OffsetDateTime::parse(t, &Rfc3339)
            .map_err(error)?
            .unix_timestamp_nanos()
            / 1_000_000) as i64;
        let p = Point::read(value, kind == 3)?;
        if kind == 2 {
            tx.execute(
                "INSERT OR IGNORE INTO instances VALUES(?,?,?,?)",
                params![p.key.id, dep, p.key.version, p.key.ordinal],
            )
            .map_err(error)?;
        }
        tx.execute(
            "INSERT INTO observations(kind,deployment,time,data) VALUES(?,?,?,?)",
            params![kind, dep, time, serde_json::to_vec(&p)?],
        )
        .map_err(error)?;
    }
    tx.commit().map_err(error)
}

#[derive(Debug)]
struct Grid {
    start: i64,
    step: i64,
    buckets: usize,
}

impl Grid {
    fn new(r: &MetricsQueryRange) -> io::Result<Self> {
        let end = r.time.end.unwrap_or_else(now_ms);
        let from = r
            .time
            .start
            .unwrap_or_else(|| end.saturating_sub(3_600_000));
        if from < 0 || end <= from {
            return Err(invalid());
        }
        let step = if r.step_ms >= 10_000 {
            i64::try_from(r.step_ms).map_err(error)?
        } else {
            let steps = [
                10, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400,
            ];
            steps
                .into_iter()
                .map(|s| s * 1000)
                .find(|s| (end - from) / s <= 300)
                .unwrap_or(86_400_000)
        };
        let start = from / step * step;
        let buckets = ((end - start) as u64).div_ceil(step as u64) as usize;
        if buckets > 2000 || step > i64::MAX - end {
            return Err(invalid());
        }
        Ok(Self {
            start,
            step,
            buckets,
        })
    }

    fn index(&self, t: i64) -> usize {
        ((t - self.start).max(0) / self.step) as usize
    }
}

type History = BTreeMap<i64, Point>;

fn rates(prev_t: i64, prev: &Point, t: i64, point: &Point) -> BTreeMap<String, f64> {
    let dt = t - prev_t;
    let mut out = BTreeMap::new();
    if !(1..=180000).contains(&dt) {
        return out;
    }
    for (field, val) in &point.counters {
        if let Some(start) = prev.counters.get(field)
            && val >= start
        {
            out.insert(field.clone(), (val - start) as f64 * 1000. / dt as f64);
        }
    }
    out
}

#[derive(Clone, Default)]
struct Average {
    sum: f64,
    weight: f64,
}
impl Average {
    fn add(&mut self, x: f64, weight: f64) {
        self.sum += x * weight;
        self.weight += weight
    }
}

fn rollup(history: &History, source: MetricSource, g: &Grid) -> Vec<Series> {
    let mut by_field: BTreeMap<&str, Vec<Average>> = BTreeMap::new();
    let mut previous = None;
    for (&t, p) in history {
        let i = g.index(t);
        if t >= g.start && i < g.buckets {
            for (name, &v) in &p.gauges {
                let bins = by_field
                    .entry(name)
                    .or_insert_with(|| vec![Average::default(); g.buckets]);
                bins[i].add(v, 1.);
            }
        }
        if let Some((last, prev)) = previous
            && t > g.start
        {
            for (name, rate) in rates(last, prev, t, p) {
                let field = p.counters.get_key_value(&name).unwrap().0;
                let bins = by_field
                    .entry(field)
                    .or_insert_with(|| vec![Average::default(); g.buckets]);
                for (index, avg) in bins.iter_mut().enumerate().take(i + 1).skip(g.index(last)) {
                    let start = g.start + index as i64 * g.step;
                    let overlap = t.min(start + g.step) - start.max(last);
                    if overlap > 0 {
                        avg.add(rate, overlap as f64)
                    }
                }
            }
        }
        previous = Some((t, p));
    }
    by_field
        .into_iter()
        .map(|(field, bins)| {
            let values = bins
                .into_iter()
                .map(|a| (a.weight > 0.).then(|| a.sum / a.weight))
                .collect();
            Series {
                source: source.clone(),
                field: field.to_owned(),
                kind: kind(field),
                values,
            }
        })
        .collect()
}

// Volume sampling runs every 30 minutes and survives container restarts.
// Carry a reading for up to two intervals plus the sampler's walk allowance.
const HOLD: i64 = 75 * 60_000;

#[derive(Default)]
struct Volumes {
    samples: BTreeMap<i64, (u64, u64)>,
    last: i64,
}

impl Volumes {
    fn observe(&mut self, t: i64, p: &mut Point) {
        self.last = self.last.max(t);
        if let (Some(bytes), Some(inodes)) = (
            p.gauges.remove("volume_bytes"),
            p.gauges.remove("volume_inodes"),
        ) {
            self.samples.insert(t, (bytes as u64, inodes as u64));
        }
    }

    fn series(&self, source: MetricSource, g: &Grid, fields: &[String], out: &mut Vec<Series>) {
        for name in ["volume_bytes", "volume_inodes"] {
            if !fields.is_empty() && !fields.iter().any(|f| f == name) {
                continue;
            }
            let values: Vec<_> = (0..g.buckets)
                .map(|index| {
                    let start = g.start + index as i64 * g.step;
                    let (&t, &(bytes, inodes)) =
                        self.samples.range(..start + g.step).next_back()?;
                    let v = if name == "volume_bytes" {
                        bytes
                    } else {
                        inodes
                    };
                    (start <= self.last && start - t < HOLD).then_some(v as f64)
                })
                .collect();
            if values.iter().any(Option::is_some) {
                out.push(Series {
                    source: source.clone(),
                    field: name.into(),
                    kind: 3,
                    values,
                });
            }
        }
    }
}

pub(super) fn query(db: &Connection, node: u64, q: MetricsQuery) -> io::Result<MetricResults> {
    let started = Instant::now();
    let (table, dep, scope) = match &q.scope {
        MetricsQueryScope::Nodes(_) => (3, 0, None),
        MetricsQueryScope::WorkloadFilter(s) => (2, logs::deployment(s)?, Some(s)),
    };
    let grid = match q.mode {
        MetricsQueryMode::Latest(_) => None,
        MetricsQueryMode::Range(r) => Some(Grid::new(&r)?),
    };
    let end = grid
        .as_ref()
        .map_or_else(now_ms, |g| g.start + g.step * g.buckets as i64);
    let from = grid.as_ref().map_or(end, |g| g.start);
    let start = from - 180_000;
    let with_volume =
        scope.is_some() && (q.fields.is_empty() || q.fields.iter().any(|f| kind(f) == 3));
    let scan_start = if with_volume { from - HOLD } else { start };
    let mut volumes = Volumes::default();
    let mut groups: BTreeMap<Key, History> = BTreeMap::new();
    let mut scanned_rows = 0;
    archive::scan(db, table, dep, scan_start, end, |time, bytes| {
        scanned_rows += 1;
        let mut p: Point = serde_json::from_slice(bytes)?;
        if with_volume {
            volumes.observe(time, &mut p);
        }
        if time < start {
            return Ok(());
        }
        if let Some(scope) = scope
            && (scope.instance_id.is_some_and(|id| p.key.id != id)
                || scope.version.is_some_and(|v| p.key.version != v)
                || scope.run.is_some_and(|r| p.key.run != r))
        {
            return Ok(());
        }
        if !q.fields.is_empty() {
            p.counters.retain(|k, _| q.fields.contains(k));
            p.gauges.retain(|k, _| q.fields.contains(k));
        }
        groups.entry(p.key).or_default().insert(time, p);
        Ok(())
    })?;
    let source = |key: Key| MetricSource {
        node_id: node,
        instance: scope.map(|_| MetricSourceInstance {
            deployment: DeploymentVersion {
                deployment_id: dep,
                version: key.version,
            },
            id: key.id,
            ordinal: key.ordinal,
            run: key.run,
        }),
    };
    let data = if let Some(grid) = grid {
        let mut series = vec![];
        for (key, history) in groups {
            series.extend(rollup(&history, source(key), &grid));
        }
        if !volumes.samples.is_empty() {
            volumes.series(source(Key::default()), &grid, &q.fields, &mut series);
        }
        MetricResultsData::Range(MetricResultsRange {
            series,
            start: grid.start,
            step_ms: grid.step as u64,
            buckets: grid.buckets as u32,
            scanned_rows,
            took_ms: started.elapsed().as_millis() as u32,
        })
    } else {
        let mut latest = MetricResultsLatest::default();
        if let Some((&time, &(size_bytes, inodes))) = volumes.samples.last_key_value() {
            latest.volumes.push(Volume {
                deployment_id: dep,
                node_id: node,
                time,
                size_bytes,
                inodes,
                walk_ms: 0,
            });
        }
        for (key, mut history) in groups {
            let (time, p) = history.pop_last().unwrap();
            let rates_per_second = history
                .last_key_value()
                .map(|(&t, prev)| rates(t, prev, time, &p))
                .unwrap_or_default();
            latest.samples.push(Sample {
                source: source(key),
                time,
                terminal: p.terminal,
                counters: p.counters,
                gauges: p.gauges,
                rates_per_second,
            });
        }
        MetricResultsData::Latest(latest)
    };
    Ok(MetricResults {
        data,
        warnings: vec![],
    })
}
