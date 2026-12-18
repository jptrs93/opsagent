//! One local index per immutable archive or uncommitted WAL bucket.
//! Positions are Parquet row numbers or WAL byte offsets, with exclusive ends.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range};

pub(super) const MINUTE: i64 = 60_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Summary {
    pub levels: Vec<String>,
    pub minutes: BTreeMap<i64, Minute>,
    pub overflow: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Minute {
    pub span: Range<u64>,
    pub counts: Vec<u64>,
    // Only live buckets retain individual frame addresses for rare levels.
    #[serde(skip)]
    frames: Vec<Vec<Range<u64>>>,
}

impl Minute {
    pub(super) fn spans(self, accepted: &[bool], matched: u64) -> Vec<Range<u64>> {
        let mut spans = Vec::new();
        for (id, frames) in self.frames.into_iter().enumerate() {
            if accepted[id] {
                spans.extend(frames);
            }
        }
        // A frequent level or an archive needs the entire minute.
        if spans.len() as u64 != matched {
            spans.clear();
            spans.push(self.span);
        }
        spans
    }
}

impl Summary {
    pub(super) fn add_row(&mut self, ns: i64, level: &str, row: u64) {
        self.add(ns, level, row..row + 1);
    }

    pub(super) fn add_frame(&mut self, ns: i64, level: &str, span: Range<u64>) {
        // Bound the per-minute index to 512 bytes of offsets per level.
        // Once dense, keep only the minute span and count.
        const LIMIT: u64 = 32;
        let Some((minute, id)) = self.add(ns, level, span.clone()) else {
            return;
        };
        if id >= minute.frames.len() {
            minute.frames.resize_with(id + 1, Vec::new);
        }
        let n = minute.counts[id];
        if n <= LIMIT {
            minute.frames[id].push(span);
        } else if n == LIMIT + 1 {
            minute.frames[id] = Vec::new();
        }
    }

    fn add(&mut self, ns: i64, level: &str, span: Range<u64>) -> Option<(&mut Minute, usize)> {
        if self.overflow {
            return None;
        }
        let id = match self.levels.iter().position(|v| v == level) {
            Some(id) => id,
            None => {
                // As in Go, atypically high level cardinality uses a normal
                // scan. Keep the marker so backfill doesn't retry every tick.
                if self.levels.len() == 64 {
                    self.overflow = true;
                    self.minutes.clear();
                    self.levels.clear();
                    return None;
                }
                self.levels.push(level.to_owned());
                self.levels.len() - 1
            }
        };
        let minute = ns.div_euclid(MINUTE * 1_000_000) * MINUTE;
        let m = self.minutes.entry(minute).or_insert_with(|| Minute {
            span: span.clone(),
            counts: Vec::new(),
            frames: Vec::new(),
        });
        // Frames are visited in byte order but timestamps can move backwards.
        m.span.end = span.end;
        if id >= m.counts.len() {
            m.counts.resize(id + 1, 0);
        }
        m.counts[id] += 1;
        Some((m, id))
    }
}
