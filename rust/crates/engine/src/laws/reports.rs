use super::{Entity, Result, Staged, update};
use datamodel::entities::core::PositiveU32;
use std::collections::HashMap;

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
    staged: Staged<(Sequence, Option<u64>)>,
}

impl Reports {
    pub(super) fn stages(&mut self) -> [&mut dyn super::Staging; 1] {
        [&mut self.staged]
    }

    pub(super) fn stage_mutation(&mut self, v: &Entity, add: bool) {
        let key = match v {
            Entity::LogChunk(c) => Sequence::Log((c.node_id, c.deployment_id, c.day, c.seq)),
            Entity::DeploymentMetricsChunk(c) => {
                Sequence::Deployment((c.node_id, c.deployment_id, c.day, c.seq))
            }
            Entity::NodeMetricsChunk(c) => Sequence::Node((c.node_id, c.day, c.seq)),
            _ => return,
        };
        self.staged.entries.push((key, add.then(|| v.id())));
    }

    pub(crate) fn check_sequences(&self) -> Result<()> {
        self.staged.check_unique(|k| match k {
            Sequence::Log(k) => self.logs.contains_key(k),
            Sequence::Deployment(k) => self.deployment_metrics.contains_key(k),
            Sequence::Node(k) => self.node_metrics.contains_key(k),
        })
    }
    pub(super) fn apply(&mut self) {
        for (k, v) in self.staged.entries.drain(..) {
            match k {
                Sequence::Log(k) => update(&mut self.logs, k, v),
                Sequence::Deployment(k) => update(&mut self.deployment_metrics, k, v),
                Sequence::Node(k) => update(&mut self.node_metrics, k, v),
            }
        }
    }
}
