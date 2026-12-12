use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;

use crate::error::Error;
use crate::pages::{series_root::OPEN_DATA_PAGES, write_ordered_data::BLOB};
use crate::query;
use crate::write::{Pending, Write};
use crate::{Database, Indexes, KeyIndexes, MatState};

/// Called for every stored series on each compaction pass. Choose ordered,
/// disjoint runs of adjacent chunks, or return no steps for this series.
/// The writer preserves record numbers and writes the survivors in write order.
pub trait Strategy {
    fn steps(&mut self, series: &SeriesView<'_>) -> Vec<Step>;
}

#[derive(Debug)]
pub struct SeriesView<'a> {
    pub series: u32,
    pub full_chunk_bytes: u64,
    pub state: &'a MatState,
    chunks: OnceCell<Vec<query::ChunkReader>>,
}

impl SeriesView<'_> {
    /// Walk the roots only when requested. A rewrite reuses the same readers.
    pub fn chunks(&self) -> &[query::ChunkReader] {
        self.chunks
            .get_or_init(|| self.state.chunks(self.series).collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub chunks: Range<usize>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Compacted {
    pub steps: u64,
    pub chunks_read: u64,
    pub chunks_written: u64,
    pub bytes_given_back: u64,
}

#[derive(Debug)]
pub struct Compaction<'a, I = KeyIndexes> {
    write: Write<'a, I>,
    pub done: Compacted,
}

/// Reuse one instance for successive passes over the same open database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadShare {
    /// New removals outside the open chunk required after the first assessment.
    /// Zero assesses every series on every pass.
    pub minimum_new_prunes: u64,
    /// Cumulative removals outside the open chunk at each series' last assessment.
    pub last_assessed: HashMap<u32, u64>,
    /// Minimum share of a sealed chunk's bytes that warrants a rewrite.
    pub due_per_cent: u64,
    /// Maximum combined live bytes when joining chunks, as a percentage of a full chunk.
    pub run_per_cent: u64,
    /// Tighter limit for joining neighbours when none is due for a rewrite.
    pub merge_per_cent: u64,
}

impl Default for DeadShare {
    fn default() -> Self {
        Self {
            minimum_new_prunes: 20,
            last_assessed: HashMap::new(),
            due_per_cent: 50,
            run_per_cent: 100,
            merge_per_cent: 75,
        }
    }
}

impl MatState {
    fn series_view(&self, series: u32) -> SeriesView<'_> {
        SeriesView {
            series,
            full_chunk_bytes: ((self.pool.size - BLOB) * OPEN_DATA_PAGES) as u64,
            state: self,
            chunks: OnceCell::new(),
        }
    }
}

impl<I: Indexes> Database<I> {
    pub fn begin_compaction(&mut self) -> Compaction<'_, I> {
        Compaction {
            write: self.begin_write(),
            done: Compacted::default(),
        }
    }

    /// Consider every series and commit the selected runs together.
    pub fn compact(&mut self, strategy: &mut dyn Strategy) -> Result<Compacted, Error> {
        let mut compaction = self.begin_compaction();
        let write = &mut compaction.write;
        for &series in write.state.series.keys() {
            let view = write.state.series_view(series);
            let steps = strategy.steps(&view);
            if !steps.is_empty() {
                let pending = write.pending.entry(series).or_default();
                rewrite(&view, &steps, pending, &mut compaction.done)?;
            }
        }
        if write.pending.is_empty() {
            return Ok(compaction.done);
        }
        compaction.commit()
    }
}

impl<I: Indexes> Compaction<'_, I> {
    pub fn run(&mut self, series: u32, steps: &[Step]) -> Result<(), Error> {
        let view = self.write.state.series_view(series);
        let pending = self.write.pending.entry(series).or_default();
        rewrite(&view, steps, pending, &mut self.done)
    }

    pub fn commit(self) -> Result<Compacted, Error> {
        let facts = self.write.state.facts.clone();
        self.write.commit(facts)?;
        Ok(self.done)
    }
}

fn rewrite(
    view: &SeriesView<'_>,
    steps: &[Step],
    pending: &mut Pending,
    done: &mut Compacted,
) -> Result<(), Error> {
    let apart = |steps: &[Step]| steps[0].chunks.end <= steps[1].chunks.start;
    assert!(steps.windows(2).all(apart), "steps in order and apart");
    let chunks = view.chunks();
    let full = view.full_chunk_bytes as usize;
    for step in steps {
        let first = query::number_range(&chunks[step.chunks.start]).0;
        let mut live = Vec::new();
        let mut bytes = 0;
        for chunk in &chunks[step.chunks.clone()] {
            let start = query::number_range(chunk).0;
            pending.rewrites.insert(start, Vec::new());
            chunk.visit(|body, dead| {
                let len = datamodel::codec::len_prefixed_len(body.len());
                if dead {
                    done.bytes_given_back += len as u64;
                } else {
                    if bytes == 0 || bytes + len > full {
                        done.chunks_written += 1;
                        bytes = 0;
                    }
                    bytes += len;
                    live.push(crate::record::decode(body, chunk.key_length));
                }
            })?;
        }
        pending.rewrites.insert(first, live);
        done.steps += 1;
        done.chunks_read += step.chunks.len() as u64;
    }
    Ok(())
}

impl Strategy for DeadShare {
    fn steps(&mut self, view: &SeriesView<'_>) -> Vec<Step> {
        let head = view.state.head(view.series);
        let live_records = view.state.series[&view.series].records;
        // Numbers start at one. Open removals count once the tail seals or is dropped.
        let prunes = head.next_number() - 1 - live_records - head.open_dead().len() as u64;
        if let Some(&previous) = self.last_assessed.get(&view.series)
            && prunes - previous < self.minimum_new_prunes
        {
            return Vec::new();
        }
        self.last_assessed.insert(view.series, prunes);

        // Leave the append tail open. All sizes come from the cached roots.
        let chunks = view.chunks();
        let sealed = chunks.partition_point(|c| c.offset.is_some());
        let live = |i: usize| chunks[i].byte_length() - chunks[i].dead_bytes();
        let due =
            |i: usize| chunks[i].dead_bytes() * 100 >= chunks[i].byte_length() * self.due_per_cent;
        let target = view.full_chunk_bytes * self.run_per_cent / 100;
        let merge = view.full_chunk_bytes * self.merge_per_cent / 100;
        let mut steps = Vec::new();
        let mut first = 0;
        while first < sealed {
            let mut end = first + 1;
            let mut bytes = live(first);
            let mut reclaim = due(first);
            while end < sealed {
                let next = bytes + live(end);
                let reclaim_next = reclaim || due(end);
                if next > target || (!reclaim_next && next > merge) {
                    break;
                }
                reclaim = reclaim_next;
                bytes = next;
                end += 1;
            }
            if reclaim || end > first + 1 {
                steps.push(Step { chunks: first..end });
            }
            first = end;
        }
        steps
    }
}
