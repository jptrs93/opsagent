use super::{EntityView, Result, Staged, update};
use crate::{Error, law};
use datamodel::entities::core::PositiveU32;
use std::collections::{BTreeSet, HashMap};
type ByDay = (u64, u32, u32, u64);

type Log = (u64, u64, u32, i64);
type DeploymentMetrics = (u64, u64, u32, PositiveU32);
type NodeMetrics = (u64, u32, PositiveU32);
#[derive(Debug, Hash, PartialEq, Eq)]
enum Sequence {
    Log(Log),
    Deployment(DeploymentMetrics),
    Node(NodeMetrics),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Reports {
    pub logs: HashMap<Log, u64>,
    pub deployment_metrics: HashMap<DeploymentMetrics, u64>,
    pub node_metrics: HashMap<NodeMetrics, u64>,
    by_day: BTreeSet<ByDay>,
    pending: BTreeSet<ByDay>,
    pending_changes: Staged<(ByDay, bool)>,
    days: Staged<(ByDay, bool)>,
    staged: Staged<(Sequence, Option<u64>)>,
}

impl Reports {
    pub(super) fn stages(&mut self) -> [&mut dyn super::Staging; 3] {
        [&mut self.staged, &mut self.days, &mut self.pending_changes]
    }

    pub(super) fn stage_mutation(&mut self, v: &EntityView, add: bool) {
        let (key, location) = match v {
            EntityView::LogChunk(c) => (
                Sequence::Log((
                    c.unredacted().node_id(),
                    c.unredacted().deployment_id(),
                    c.unredacted().day(),
                    c.unredacted().seq(),
                )),
                c.redacted().location(),
            ),
            EntityView::DeploymentMetricsChunk(c) => (
                Sequence::Deployment((
                    c.unredacted().node_id(),
                    c.unredacted().deployment_id(),
                    c.unredacted().day(),
                    c.unredacted().seq(),
                )),
                c.redacted().location(),
            ),
            EntityView::NodeMetricsChunk(c) => (
                Sequence::Node((
                    c.unredacted().node_id(),
                    c.unredacted().day(),
                    c.unredacted().seq(),
                )),
                c.redacted().location(),
            ),
            _ => return,
        };
        let (node, day) = match &key {
            Sequence::Log((n, _, d, _))
            | Sequence::Deployment((n, _, d, _))
            | Sequence::Node((n, d, _)) => (*n, *d),
        };
        let entry = ((node, day, v.series(), v.id()), add);
        self.days.entries.push(entry);
        if location.local() && location.archive().is_none() {
            self.pending_changes.entries.push(entry);
        }
        self.staged.entries.push((key, add.then(|| v.id())));
    }

    // Work assignment reads the committed head and skips already archived days.
    pub(crate) fn pending(&self, node: u64) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.pending
            .range((node, 0, 0, 0)..=(node, u32::MAX, u32::MAX, u64::MAX))
            .map(|&(_, _, s, id)| (s, id))
    }

    /// The chunks of one kind that a node holds without an archive copy,
    /// with the writes of the open block. A stored chunk leaves before it
    /// enters again, so the staged changes add up.
    pub(crate) fn unarchived(&self, node: u64, series: u32) -> usize {
        let committed = self.pending(node).filter(|&(s, _)| s == series).count();
        let staged = self.pending_changes.entries.iter();
        let staged = staged.filter(|((n, _, s, _), _)| (*n, *s) == (node, series));
        staged.fold(
            committed,
            |held, &(_, add)| {
                if add { held + 1 } else { held - 1 }
            },
        )
    }

    pub(crate) fn in_days(
        &self,
        node: u64,
        first: u32,
        last: u32,
    ) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.days
            .range(
                &self.by_day,
                (node, first, 0, 0)..=(node, last, u32::MAX, u64::MAX),
            )
            .map(|(_, _, s, id)| (s, id))
    }

    pub(crate) fn check_sequences(&self) -> Result<()> {
        self.staged.check_unique(
            |k| match k {
                Sequence::Log(k) => self.logs.get(k).copied(),
                Sequence::Deployment(k) => self.deployment_metrics.get(k).copied(),
                Sequence::Node(k) => self.node_metrics.get(k).copied(),
            },
            |k, _, _| {
                Error::Law(match k {
                    Sequence::Log(_) => &law::REPORTED_LOG_CHUNK_LOG_CHUNK_FILE,
                    Sequence::Deployment(_) => {
                        &law::REPORTED_DEPLOYMENT_METRICS_CHUNK_DEPLOYMENT_METRICS_CHUNK_FILE
                    }
                    Sequence::Node(_) => &law::REPORTED_NODE_METRICS_CHUNK_NODE_METRICS_CHUNK_FILE,
                })
            },
        )
    }
    pub(super) fn apply(&mut self) {
        self.days.apply_set(&mut self.by_day);
        self.pending_changes.apply_set(&mut self.pending);
        for (k, v) in self.staged.entries.drain(..) {
            match k {
                Sequence::Log(k) => update(&mut self.logs, k, v),
                Sequence::Deployment(k) => update(&mut self.deployment_metrics, k, v),
                Sequence::Node(k) => update(&mut self.node_metrics, k, v),
            }
        }
    }
}
