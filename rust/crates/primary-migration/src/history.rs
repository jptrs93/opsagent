//! What the new history leaves out: what the source deleted before the cut,
//! and what belonged to a deleted entity alone. An entity that survives
//! keeps every version.
use crate::{
    schema::{self, core_entity::Value},
    source::{Kind, Mutation},
};
use std::collections::{HashMap, HashSet};

/// The tag of the entity in the source and its id.
pub(crate) type Key = (u32, u64);

pub(crate) const DEPLOYMENT: u32 = 1;
pub(crate) const INSTANCE: u32 = 2;
pub(crate) const NODE: u32 = 3;
pub(crate) const USER: u32 = 9;

#[derive(Debug, Default)]
pub(crate) struct History {
    gone: HashSet<Key>,
    owners: HashMap<Key, Vec<Key>>,
    last: HashMap<Key, u32>,
    /// The deployment version of each instance that has not ended.
    running: HashMap<Key, (u64, u32)>,
    pinned: HashSet<(u64, u32)>,
    dropped: HashSet<Key>,
}

impl History {
    pub(crate) fn note(&mut self, m: &Mutation) {
        let key = (m.entity_type, m.entity_id);
        self.last.insert(key, m.version);
        let Some(value) = &m.value else {
            debug_assert!(m.kind == Kind::Delete);
            self.gone.insert(key);
            self.running.remove(&key);
            return;
        };
        let owners = match value {
            Value::Instance(v) => {
                let d = v.deployment.clone().unwrap_or_default();
                // An instance that ended before the ending was recorded holds
                // the finalized target alone.
                if v.ending == schema::InstanceEnding::Unspecified as i32
                    && v.state != schema::InstanceTarget::Finalized as i32
                {
                    self.running.insert(key, (d.deployment_id, d.version));
                } else {
                    self.running.remove(&key);
                }
                vec![(DEPLOYMENT, d.deployment_id)]
            }
            Value::InstanceStatus(v) => vec![(INSTANCE, v.instance_id)],
            Value::InstanceSession(v) => vec![(INSTANCE, v.instance_id)],
            Value::LogChunk(v) => {
                let mut owners = vec![(NODE, v.node_id)];
                if v.deployment_id != 0 {
                    owners.push((DEPLOYMENT, v.deployment_id));
                }
                owners
            }
            Value::DeploymentMetricsChunk(v) => {
                vec![(NODE, v.node_id), (DEPLOYMENT, v.deployment_id)]
            }
            Value::NodeMetricsChunk(v) => vec![(NODE, v.node_id)],
            Value::NodeObservedStatus(v) => vec![(NODE, v.node_id)],
            Value::NodeReportedStatus(v) => vec![(NODE, v.node_id)],
            Value::UserSession(v) => vec![(USER, v.user_id)],
            Value::AgentSession(v) => vec![(USER, v.user_id)],
            Value::AgentSessionInvite(v) => vec![(USER, v.user_id)],
            Value::UserRecovery(v) => vec![(USER, v.user_id)],
            Value::Node(v) => {
                use schema::NodeLifecycleStatus::{EnrollmentCancelled, MemberEvicted};
                if v.status == MemberEvicted as i32 || v.status == EnrollmentCancelled as i32 {
                    self.gone.insert(key);
                } else {
                    self.gone.remove(&key);
                }
                return;
            }
            _ => return,
        };
        self.owners.insert(key, owners);
    }

    /// Fixes what is dropped, once every block up to the cut is noted.
    pub(crate) fn settle(&mut self) {
        let dropped = self
            .last
            .keys()
            .filter(|key| self.lost(**key))
            .copied()
            .collect();
        self.dropped = dropped;
        for (instance, pin) in &self.running {
            if !self.dropped.contains(instance) {
                self.pinned.insert(*pin);
            }
        }
    }

    fn lost(&self, key: Key) -> bool {
        self.gone.contains(&key)
            || self
                .owners
                .get(&key)
                .is_some_and(|owners| owners.iter().any(|owner| self.lost(*owner)))
    }

    pub(crate) fn dropped(&self, key: Key) -> bool {
        self.dropped.contains(&key)
    }

    /// The last version of the entity up to the cut.
    pub(crate) fn last(&self, key: Key) -> Option<u32> {
        self.last.get(&key).copied()
    }

    /// Whether an instance that has not ended runs this deployment version.
    pub(crate) fn pinned(&self, deployment: u64, version: u32) -> bool {
        self.pinned.contains(&(deployment, version))
    }
}
