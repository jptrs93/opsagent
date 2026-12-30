//! Per-member supplements to the common core history. A version can enter
//! scope long after its write, and stay pinned through a deployment deletion.
//! A member is sent every version of its own node, oldest first.
use super::*;
use datamodel::{
    Record,
    protocols::{EntityEntry, EntityFrame},
};

type Key = (u32, u64, u32);

#[derive(Default, Debug)]
pub struct EntityScope {
    sent: BTreeSet<Key>,
    versions: BTreeMap<(u64, u32), Vec<u8>>,
    pub distributor: bool,
}

fn assignment(branch: &Branch) -> Option<&Instance> {
    let C::InstanceWrapper(w) = branch.core.values().next()?.as_ref() else {
        return None;
    };
    let i = &w.value;
    (!matches!(i.state, InstanceTarget::Pending | InstanceTarget::Finalized)).then_some(i)
}

impl Forest {
    // Avoid a scan of every deployment and instance for each connected member.
    pub(super) fn reassign(&mut self, id: u64, old: &Branch, new: &Branch) {
        let before = assignment(old).map(|i| i.node_id);
        let after = assignment(new).map(|i| i.node_id);
        if before == after {
            return;
        }
        if let Some(n) = before {
            let set = self.assigned.get_mut(&n).unwrap();
            set.remove(&id);
            if set.is_empty() {
                self.assigned.remove(&n);
            }
        }
        if let Some(n) = after {
            self.assigned.entry(n).or_default().insert(id);
        }
    }

    fn selected(&self, node: u64) -> BTreeMap<Key, &C> {
        let mut out = BTreeMap::new();
        if !self.is_member(node) {
            return out;
        }
        let leaf = self.branches[&(NODE, node)]
            .core
            .values()
            .next()
            .unwrap()
            .as_ref();
        let C::NodeWrapper(w) = leaf else {
            unreachable!()
        };
        out.insert((NODE, node, w.metadata.authorship.version.0), leaf);
        if let Some(id) = w.value.unredacted.profile_reference().map(|r| r.profile_id)
            && let Some(p) = self
                .branches
                .get(&(NODE_PROFILE, id))
                .and_then(|b| b.core.values().next())
            && let C::NodeProfileWrapper(profile) = p.as_ref()
        {
            out.insert((NODE_PROFILE, id, profile.metadata.authorship.version.0), p);
        }
        for &instance in self.assigned.get(&node).into_iter().flatten() {
            let i = assignment(&self.branches[&(INSTANCE, instance)]).unwrap();
            let d = i.deployment.deployment_id;
            let version = i.deployment.version.0;
            out.entry((DEPLOYMENT, d, version)).or_insert_with(|| {
                let branch = &self.branches[&(DEPLOYMENT, d)];
                branch
                    .core
                    .values()
                    .find_map(|leaf| {
                        let C::OptionalDeploymentWrapper(w) = leaf.as_ref() else {
                            return None;
                        };
                        (w.metadata.authorship.version.0 == version && w.value.is_some())
                            .then_some(leaf.as_ref())
                    })
                    .expect("an assignment pins its deployment version")
            });
        }
        out
    }
}

impl EntityScope {
    pub fn record(&mut self, node: u64, version: u32, body: Vec<u8>) {
        self.versions.insert((node, version), body);
    }

    pub fn includes(&self, node: u64) -> bool {
        self.sent
            .range((NODE, node, 0)..=(NODE, node, u32::MAX))
            .next()
            .is_some()
            || self
                .versions
                .range((node, 0)..=(node, u32::MAX))
                .next()
                .is_some()
    }

    pub fn snapshot(&mut self, forest: &Forest, node: u64, seq: u64) -> EntityFrame {
        self.sent.clear();
        self.update(forest, node, seq)
    }

    pub fn update(&mut self, forest: &Forest, node: u64, seq: u64) -> EntityFrame {
        let selected = if self.distributor {
            forest
                .branches
                .range((NODE, 0)..=(NODE, u64::MAX))
                .flat_map(|(&(_, id), _)| forest.selected(id))
                .collect()
        } else {
            forest.selected(node)
        };
        let next: BTreeSet<_> = selected.keys().copied().collect();
        let versions = std::mem::take(&mut self.versions)
            .into_iter()
            .filter(|&((id, version), _)| {
                forest.is_member(id) && !next.contains(&(NODE, id, version))
            })
            .map(|((node, version), body)| EntityEntry {
                entity_type: NODE,
                entity_id: node,
                version,
                payload: Some(body),
            });
        let changed =
            self.sent
                .symmetric_difference(&next)
                .map(|&(entity_type, entity_id, version)| {
                    let payload =
                        selected
                            .get(&(entity_type, entity_id, version))
                            .map(|v| match v {
                                C::NodeWrapper(w) => w.value.encoded(),
                                C::NodeProfileWrapper(w) => w.value.encoded(),
                                C::OptionalDeploymentWrapper(w) => {
                                    w.value.as_ref().unwrap().encoded()
                                }
                                _ => unreachable!(),
                            });
                    EntityEntry {
                        entity_type,
                        entity_id,
                        version,
                        payload,
                    }
                });
        let entries = versions.chain(changed).collect();
        self.sent = next;
        EntityFrame {
            block_seq: seq,
            entries,
        }
    }
}
