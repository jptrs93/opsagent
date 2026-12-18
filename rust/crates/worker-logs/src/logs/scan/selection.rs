//! A summary answers counts for complete UTC minutes. We still need the
//! rows in partial minutes and the best SAMPLE matches across all sources.
use super::*;
use std::ops::Range;
use summary::{MINUTE, Summary};

pub(super) struct Input {
    pub path: PathBuf,
    pub skip: Option<u64>,
    pub counted: Range<i64>,
    pub spans: Vec<Range<u64>>,
}

struct Candidate {
    input: usize,
    spans: Vec<Range<u64>>,
    matched: u64,
}

impl Input {
    fn new(path: PathBuf, skip: Option<u64>) -> Self {
        Self {
            path,
            skip,
            counted: 0..0,
            spans: std::iter::once(skip.unwrap_or(0)..u64::MAX).collect(),
        }
    }

    // Summary positions refer to the original file, before row group pruning.
    pub(super) fn window(&self, plan: &Plan) -> Option<(i64, i64)> {
        self.counted.is_empty().then_some((plan.start, plan.end))
    }

    fn select(
        &mut self,
        summary: Summary,
        plan: &Plan,
        found: &mut Matches,
        whole: Range<i64>,
        candidates: &mut BTreeMap<i64, Vec<Candidate>>,
        index: usize,
    ) {
        if summary.overflow {
            return;
        }
        self.counted = whole;
        self.spans.clear();
        let accepted: Vec<_> = summary
            .levels
            .iter()
            .map(|level| {
                plan.query.filters.iter().all(|f| {
                    accepts(
                        f,
                        (!level.is_empty()).then_some((shred::STR, level.as_str())),
                    )
                })
            })
            .collect();
        for (time, minute) in summary.minutes {
            if time >= plan.end || time + MINUTE <= plan.start {
                continue;
            }
            if !self.counted.contains(&time) {
                self.spans.push(minute.span);
                continue;
            }
            let mut matched = 0;
            for (id, &n) in minute.counts.iter().enumerate() {
                found.scanned += n;
                if n > 0 && accepted[id] {
                    found.count(time, &summary.levels[id], n);
                    matched += n;
                }
            }
            if matched > 0 {
                candidates.entry(time).or_default().push(Candidate {
                    input: index,
                    spans: minute.spans(&accepted, matched),
                    matched,
                });
            }
        }
    }

    fn coalesce(&mut self) {
        // Out-of-order WAL timestamps can make two minute ranges overlap.
        // Always visit each frame at most once, in original byte order.
        self.spans.sort_unstable_by_key(|r| r.start);
        let mut spans: Vec<Range<u64>> = Vec::new();
        for span in self.spans.drain(..) {
            if let Some(last) = spans.last_mut()
                && last.end >= span.start
            {
                last.end = last.end.max(span.end);
            } else {
                spans.push(span);
            }
        }
        self.spans = spans;
    }
}

pub(super) fn inputs(
    store: &Store,
    dep: u64,
    plan: &Plan,
    found: &mut Matches,
) -> io::Result<(Vec<Input>, Vec<Input>)> {
    let q = plan.query;
    let whole =
        (plan.start + MINUTE - 1).div_euclid(MINUTE) * MINUTE..plan.end.div_euclid(MINUTE) * MINUTE;
    let use_counts = !whole.is_empty()
        && q.scope.version.is_none()
        && q.scope.run.is_none()
        && plan.instance.is_none()
        && q.filters.iter().all(|f| f.field == "level")
        && found
            .histogram
            .as_ref()
            .is_none_or(|h| h.bucket_ms.is_multiple_of(MINUTE as u64));

    let mut inputs = Vec::new();
    let mut candidates = BTreeMap::new();
    let files = collector::archives(store, dep, plan.start, plan.end, &q.filters)?;
    let archives = files.len();
    for file in files {
        let mut input = Input::new(collector::path(store, &file)?, None);
        if use_counts && let Some(bytes) = store.shared.get(LOG_FILE_AGGREGATES, &file.key())? {
            input.select(
                serde_json::from_slice(&bytes)?,
                plan,
                found,
                whole.clone(),
                &mut candidates,
                inputs.len(),
            );
        }
        inputs.push(input);
    }
    for bucket in collector::buckets(store, dep, plan.start, plan.end)? {
        let summary = use_counts
            .then(|| store.spools.snapshot(&bucket))
            .transpose()?;
        let mut input = Input::new(bucket.path, bucket.skip);
        if let Some(summary) = summary {
            input.select(
                summary,
                plan,
                found,
                whole.clone(),
                &mut candidates,
                inputs.len(),
            );
        }
        inputs.push(input);
    }
    // Include every source at the cutoff minute. The ordinary key ordering
    // resolves ties, including records from overlapping files and the WAL.
    let mut retained = 0;
    while retained < SAMPLE as u64 {
        let next = if q.newest_first {
            candidates.pop_last()
        } else {
            candidates.pop_first()
        };
        let Some((_, parts)) = next else { break };
        for part in parts {
            inputs[part.input].spans.extend(part.spans);
            retained += part.matched;
        }
    }
    for input in &mut inputs {
        input.coalesce();
    }
    let live = inputs.split_off(archives);
    Ok((inputs, live))
}
