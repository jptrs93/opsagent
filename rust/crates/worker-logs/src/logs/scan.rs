//! Count every match but keep only the ordered sample. An archive candidate
//! carries a row address until the global sample is known.
use super::parquet::{Key, Row};
use super::*;
mod columns;
mod selection;
use ::parquet::{
    data_type::{ByteArrayType, Int32Type, Int64Type},
    file::reader::{FileReader, RowGroupReader},
};
use columns::{Column, Text, open_group};
use rayon::prelude::*;
use selection::Input;
use std::sync::LazyLock;

const BATCH: usize = 4096;

struct Plan<'a> {
    query: &'a LogQuery,
    start: i64,
    end: i64,
    instance: Option<(u32, u32)>,
    level: bool,
    message: bool,
    fields: bool,
}

impl Plan<'_> {
    fn in_scope(&self, key: Key, version: i32) -> bool {
        let scope = &self.query.scope;
        scope.version.is_none_or(|v| version as u32 == v)
            && scope.run.is_none_or(|v| key.run as u32 == v)
            && self
                .instance
                .is_none_or(|(v, o)| version as u32 == v && key.ordinal as u32 == o)
    }

    fn matches(
        &self,
        key: Key,
        version: i32,
        level: &str,
        message: &str,
        line: Option<&shred::Line>,
    ) -> bool {
        use shred::{INT, STR};
        self.query.filters.iter().all(|f| {
            let integer = |n: u64| accepts(f, Some((INT, &n.to_string())));
            match f.field.as_str() {
                "" | "msg" | "message" => accepts(f, Some((STR, message))),
                "level" => accepts(f, (!level.is_empty()).then_some((STR, level))),
                "stream" => accepts(f, Some((STR, &stream_name(key.stream)))),
                "version" => integer(version as u32 as u64),
                "node" => integer(key.node as u64),
                "run" => integer(key.run as u32 as u64),
                "instance_ordinal" => integer(key.ordinal as u32 as u64),
                name => accepts(
                    f,
                    line.and_then(|l| l.fields.get(name))
                        .map(|(k, v)| (*k, v.as_str())),
                ),
            }
        })
    }
}

// The address breaks exact key ties in catalog, row group and WAL scan order,
// independent of the order in which file workers finish.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Position {
    Archive(usize, usize, usize),
    Live(u64),
}

struct Hit {
    row: Row,
    position: Position,
}
impl Hit {
    fn order(&self) -> (Key, Position) {
        (self.row.key, self.position)
    }
}

struct Matches {
    scanned: u64,
    matched: u64,
    histogram: Option<Histogram>,
    buckets: usize,
    hits: Vec<Hit>,
    newest: bool,
}

impl Matches {
    fn new(plan: &Plan) -> Self {
        let n = plan.query.histogram_buckets;
        let (histogram, buckets) = if n == 0 {
            (None, 0)
        } else {
            let (h, b) = histogram(plan.start, plan.end, n);
            (Some(h), b)
        };
        Self {
            scanned: 0,
            matched: 0,
            histogram,
            buckets,
            hits: Vec::new(),
            newest: plan.query.newest_first,
        }
    }

    fn count(&mut self, time: i64, level: &str, n: u64) {
        self.matched += n;
        if let Some(hist) = &mut self.histogram {
            let level = match level {
                "" | "INFO" | "DEBUG" | "ERROR" | "WARN" => level,
                _ => "OTHER",
            };
            let bucket = (time.abs_diff(hist.start) / hist.bucket_ms) as usize;
            let series = &mut hist.counts_by_level;
            let counts = match series.get_mut(level) {
                Some(counts) => counts,
                None => series
                    .entry(level.to_owned())
                    .or_insert_with(|| vec![0; self.buckets]),
            };
            counts[bucket] += n;
        }
    }

    fn keep(&mut self, row: Row, position: Position) {
        self.hits.push(Hit { row, position });
        if self.hits.len() == 2 * SAMPLE {
            self.trim();
        }
    }

    // Partition in batches instead of updating an ordered tree for each
    // match. A row outside a group's best SAMPLE cannot enter the global sample.
    fn trim(&mut self) {
        if self.hits.len() > SAMPLE {
            self.hits.select_nth_unstable_by(SAMPLE, |a, b| {
                if self.newest {
                    b.order().cmp(&a.order())
                } else {
                    a.order().cmp(&b.order())
                }
            });
            self.hits.truncate(SAMPLE);
        }
    }

    fn merge(mut self, other: Self) -> Self {
        self.scanned += other.scanned;
        self.matched += other.matched;
        if let (Some(total), Some(part)) = (&mut self.histogram, other.histogram) {
            for (level, counts) in part.counts_by_level {
                let values = total
                    .counts_by_level
                    .entry(level)
                    .or_insert_with(|| vec![0; self.buckets]);
                for (sum, n) in values.iter_mut().zip(counts) {
                    *sum += n;
                }
            }
        }
        self.hits.extend(other.hits);
        self.trim();
        self
    }
}

// Limit concurrent decompression across all requests on this worker.
static READERS: LazyLock<Result<rayon::ThreadPool, rayon::ThreadPoolBuildError>> =
    LazyLock::new(|| {
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        rayon::ThreadPoolBuilder::new()
            .num_threads(cpus.min(8))
            .build()
    });

fn archive(plan: &Plan, file: usize, input: &Input) -> io::Result<Matches> {
    if input.spans.is_empty() {
        return Ok(Matches::new(plan));
    }
    let reader = crate::column::reader(&input.path, input.window(plan), 1_000_000)?;
    let mut base = 0;
    let mut groups = Vec::new();
    for (g, meta) in reader.metadata().row_groups().iter().enumerate() {
        let end = base + u64::try_from(meta.num_rows()).map_err(error)?;
        let spans: Vec<_> = input
            .spans
            .iter()
            .filter(|r| r.end > base && r.start < end)
            .map(|r| (r.start.max(base) - base) as usize..(r.end.min(end) - base) as usize)
            .collect();
        if !spans.is_empty() {
            groups.push((g, spans));
        }
        base = end;
    }
    groups
        .into_par_iter()
        .map(|(g, spans)| {
            let group = open_group(&input.path, reader.metadata(), g)?;
            scan_group(plan, file, g, &group, &input.counted, spans)
        })
        .try_reduce(|| Matches::new(plan), |a, b| Ok(a.merge(b)))
}

fn scan_group(
    plan: &Plan,
    file: usize,
    g: usize,
    group: &dyn RowGroupReader,
    counted: &std::ops::Range<i64>,
    spans: Vec<std::ops::Range<usize>>,
) -> io::Result<Matches> {
    let mut found = Matches::new(plan);
    let mut times = Column::<Int64Type>::open(group, "time")?;
    let mut nodes = Column::<Int32Type>::open(group, "node")?;
    let mut ordinals = Column::<Int32Type>::open(group, "instance_ordinal")?;
    let mut runs = Column::<Int32Type>::open(group, "run")?;
    let mut streams = Column::<Int32Type>::open(group, "stream")?;
    let mut seqs = Column::<Int64Type>::open(group, "seq")?;
    let mut versions = Column::<Int32Type>::open(group, "version")?;
    let mut levels = Text::open(group, "level", plan.level)?;
    let mut messages = Text::open(group, "msg", plan.message)?;
    let mut raw = plan
        .fields
        .then(|| Column::<ByteArrayType>::open(group, "raw_message"))
        .transpose()?;

    let mut next = 0;
    for span in spans {
        let gap = span.start - next;
        if gap > 0 {
            times.skip(gap)?;
            nodes.skip(gap)?;
            ordinals.skip(gap)?;
            runs.skip(gap)?;
            streams.skip(gap)?;
            seqs.skip(gap)?;
            versions.skip(gap)?;
            levels.skip(gap)?;
        }
        next = span.end;
        for start in span.step_by(BATCH) {
            let n = BATCH.min(next - start);
            let times = times.read(n)?;
            let nodes = nodes.read(n)?;
            let ordinals = ordinals.read(n)?;
            let runs = runs.read(n)?;
            let streams = streams.read(n)?;
            let seqs = seqs.read(n)?;
            let versions = versions.read(n)?;
            levels.read(n)?;
            messages.read(n)?;
            let raw = raw.as_mut().map(|c| c.read(n)).transpose()?;
            for i in 0..n {
                let level = levels.next(i)?;
                let message = messages.next(i)?;
                let time = times[i];
                let ms = time.div_euclid(1_000_000);
                if !(plan.start..plan.end).contains(&ms) {
                    continue;
                }
                let count = !counted.contains(&ms);
                if count {
                    found.scanned += 1;
                }
                let key = Key {
                    time,
                    node: nodes[i],
                    ordinal: ordinals[i],
                    run: runs[i],
                    stream: streams[i],
                    seq: seqs[i],
                };
                if !plan.in_scope(key, versions[i]) {
                    continue;
                }
                let line = raw.map(|values| shred::parse(values[i].data()));
                if plan.matches(key, versions[i], level, message, line.as_ref()) {
                    let row = Row {
                        key,
                        version: versions[i],
                        raw: Vec::new(),
                    };
                    if count {
                        found.count(ms, level, 1);
                    }
                    found.keep(row, Position::Archive(file, g, start + i));
                }
            }
        }
    }
    found.trim();
    Ok(found)
}

// Reopen only files that contributed to the final sample. Use the same
// time window so pruned group indices agree with the first pass.
fn fetch(plan: &Plan, inputs: &[Input], hits: &mut [Hit]) -> io::Result<()> {
    let mut files = BTreeMap::new();
    for hit in hits {
        if let Position::Archive(file, group, index) = hit.position {
            files
                .entry(file)
                .or_insert_with(BTreeMap::new)
                .entry(group)
                .or_insert_with(Vec::new)
                .push((index, &mut hit.row.raw));
        }
    }
    files.into_par_iter().try_for_each(|(file, groups)| {
        let path = &inputs[file].path;
        let reader = crate::column::reader(path, inputs[file].window(plan), 1_000_000)?;
        groups.into_par_iter().try_for_each(|(g, mut rows)| {
            let group = open_group(path, reader.metadata(), g)?;
            let mut raw = Column::<ByteArrayType>::open(&group, "raw_message")?;
            let mut next = 0;
            rows.sort_unstable_by_key(|(i, _)| *i);
            for (i, target) in rows {
                raw.skip(i - next)?;
                *target = raw.read(1)?[0].data().to_vec();
                next = i + 1;
            }
            Ok(())
        })
    })
}

pub(super) fn run(
    store: &Store,
    dep: u64,
    query: &LogQuery,
    instance: Option<(u32, u32)>,
    out: &mut LogResults,
) -> io::Result<Vec<Row>> {
    let mut plan = Plan {
        query,
        start: out.stats.start,
        end: out.stats.end,
        instance,
        level: query.histogram_buckets > 0,
        message: false,
        fields: false,
    };
    for f in &query.filters {
        match f.field.as_str() {
            "" | "msg" | "message" => plan.message = true,
            "level" => plan.level = true,
            "stream" | "node" | "instance_ordinal" | "version" | "run" => {}
            _ => plan.fields = true,
        }
    }
    let mut found = Matches::new(&plan);
    let (archives, live) = selection::inputs(store, dep, &plan, &mut found)?;
    let readers = READERS
        .as_ref()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let scanned = readers.install(|| {
        archives
            .par_iter()
            .enumerate()
            .map(|(file, path)| archive(&plan, file, path))
            .try_reduce(|| Matches::new(&plan), |a, b| Ok(a.merge(b)))
    })?;
    found = found.merge(scanned);
    let mut live_order = 0;
    for input in live {
        if input.spans.is_empty() {
            continue;
        }
        let file = fs::File::open(&input.path)?;
        for span in input.spans {
            collector::frames(&file, span, input.skip, |key, version, raw, _, _| {
                let ms = key.time.div_euclid(1_000_000);
                if !(plan.start..plan.end).contains(&ms) {
                    return Ok(());
                }
                live_order += 1;
                let count = !input.counted.contains(&ms);
                if count {
                    found.scanned += 1;
                }
                if !plan.in_scope(key, version) {
                    return Ok(());
                }
                let line = if plan.fields {
                    shred::parse(raw)
                } else if plan.level || plan.message {
                    shred::summary(raw, plan.message)
                } else {
                    shred::Line::default()
                };
                if plan.matches(key, version, &line.level, &line.message, Some(&line)) {
                    let row = Row {
                        key,
                        version,
                        raw: raw.to_vec(),
                    };
                    if count {
                        found.count(ms, &line.level, 1);
                    }
                    found.keep(row, Position::Live(live_order));
                }
                Ok(())
            })?;
        }
    }
    found.trim();
    readers.install(|| fetch(&plan, &archives, &mut found.hits))?;
    found.hits.sort_unstable_by_key(Hit::order);
    if query.newest_first {
        found.hits.reverse();
    }
    out.stats.scanned = found.scanned;
    out.stats.matched = found.matched;
    out.histogram = found.histogram;
    Ok(found.hits.into_iter().map(|h| h.row).collect())
}

// Build one missing local index per maintenance tick. Keep the file in
// the catalog while we read it, but allow concurrent queries throughout.
pub(crate) fn backfill(store: &Store) -> io::Result<()> {
    let _guard = store.log_gate.read().unwrap();
    let existing = store
        .shared
        .keys(LOG_FILE_AGGREGATES, &[])?
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
    let Some(key) = store
        .shared
        .keys(LOG_FILES, &[])?
        .into_iter()
        .find(|k| !existing.contains(k))
    else {
        return Ok(());
    };
    let bytes = store
        .shared
        .get(LOG_FILES, &key)?
        .ok_or(io::ErrorKind::NotFound)?;
    let file: worker_store::logs::File = serde_json::from_slice(&bytes)?;
    let reader = crate::column::reader(&collector::path(store, &file)?, None, 1_000_000)?;
    let mut summary = summary::Summary::default();
    let mut row = 0;
    for g in 0..reader.num_row_groups() {
        let group = reader.get_row_group(g).map_err(error)?;
        let mut times = Column::<Int64Type>::open(group.as_ref(), "time")?;
        let mut levels = Text::open(group.as_ref(), "level", true)?;
        let rows = usize::try_from(group.metadata().num_rows()).map_err(error)?;
        for start in (0..rows).step_by(BATCH) {
            let n = BATCH.min(rows - start);
            levels.read(n)?;
            for (i, &time) in times.read(n)?.iter().enumerate() {
                summary.add_row(time, levels.next(i)?, row);
                row += 1;
            }
        }
    }
    store
        .shared
        .put(LOG_FILE_AGGREGATES, key, serde_json::to_vec(&summary)?)
}
