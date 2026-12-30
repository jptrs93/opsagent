//! Resolve the declaration on each pinned source against live destination
//! policies. A worker sees the routes at either end of its own edges only.
use super::*;
use datamodel::partitions::unredacted::Deployment as PublicDeployment;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Network {
    scopes: BTreeMap<u64, BTreeSet<Path>>,
    local: Groups,
    destinations: BTreeMap<u64, Vec<PermittedDestination>>,
}

impl Network {
    pub(super) fn build<'a>(
        placements: impl Iterator<Item = (&'a Instance, &'a PublicDeployment)>,
        rules: impl Iterator<Item = (u64, Rule)>,
        live: impl Fn(u64) -> bool,
    ) -> Self {
        let mut net = Self::default();
        let mut in_space = Groups::new();
        let mut hosts = Groups::new();
        let mut spaces = BTreeMap::new();
        let mut by_destination = BTreeMap::<_, Vec<_>>::new();
        for (id, rule) in rules {
            by_destination
                .entry(rule.destination.space_id)
                .or_default()
                .push((id, rule));
        }
        let placements: Vec<_> = placements
            .filter(|(i, d)| {
                matches!(
                    i.state,
                    InstanceTarget::RunServing
                        | InstanceTarget::RunStandby
                        | InstanceTarget::RunDraining
                ) && d.spec.as_container().networking.mode == NetworkingMode::Virtual
            })
            .collect();
        for &(i, d) in &placements {
            net.local.entry(i.node_id).or_default().insert(d.id);
            hosts.entry(d.id).or_default().insert(i.node_id);
            spaces.insert(d.id, d.space_id);
            in_space.entry(d.space_id.0).or_default().insert(d.id);
        }
        for (i, d) in placements {
            let host = i.node_id;
            let space = d.space_id;
            let mut targets = BTreeSet::from([d.id]);
            for target in &d.spec.as_container().networking.connects_to {
                match target {
                    NetworkingConfigConnectsTo::DeploymentTarget(t) => {
                        targets.insert(t.deployment_id);
                    }
                    NetworkingConfigConnectsTo::OwnSpace(_) => targets.extend(&in_space[&space.0]),
                }
            }
            for target in targets {
                let Some(&other) = spaces.get(&target) else {
                    continue;
                };
                if target != d.id && !live(target) {
                    continue;
                }
                let mut ports = vec![];
                if other != space {
                    let mut matched = false;
                    let mut all = false;
                    for (id, rule) in by_destination.get(&other).into_iter().flatten() {
                        if rule.source.space_id != space
                            || rule.source.deployment_id.is_some_and(|s| s != d.id)
                            || rule.destination.deployment_id.is_some_and(|t| t != target)
                        {
                            continue;
                        }
                        matched = true;
                        all |= rule.ports.is_empty();
                        ports.extend_from_slice(&rule.ports);
                        net.add(
                            host,
                            vec![6, 1, space.0, rule.source.deployment_id.unwrap_or(0), *id],
                        );
                        for &node in &hosts[&target] {
                            net.add(
                                node,
                                vec![
                                    6,
                                    2,
                                    other.0,
                                    rule.destination.deployment_id.unwrap_or(0),
                                    *id,
                                ],
                            );
                        }
                    }
                    if !matched {
                        continue;
                    }
                    if all {
                        ports.clear();
                    }
                }
                net.destinations
                    .entry(i.id)
                    .or_default()
                    .push(PermittedDestination {
                        space_id: other,
                        deployment_id: target,
                        ports,
                    });
                net.add(host, vec![5, other.0, target]);
                net.add(host, vec![4, other.0, target]);
                for &node in &hosts[&target] {
                    net.add(host, vec![3, 1, other.0, node]);
                    net.add(node, vec![3, 1, space.0, host]);
                    net.add(node, vec![4, space.0, d.id, 2, i.id]);
                }
            }
        }
        net
    }

    fn add(&mut self, node: u64, path: Path) {
        self.scopes.entry(node).or_default().insert(path);
    }

    pub(super) fn extend(&self, node: u64, scope: &mut BTreeSet<Path>) {
        scope.extend(self.scopes.get(&node).into_iter().flatten().cloned());
    }

    pub(super) fn placement(&self, instance: &Instance) -> Placement {
        Placement {
            instance_id: instance.id,
            hosting_node_id: instance.node_id,
            ordinal: instance.instance_ordinal,
            deployment_version: instance.deployment.version,
            state: instance.state,
            destinations: self
                .destinations
                .get(&instance.id)
                .cloned()
                .unwrap_or_default(),
        }
    }

    pub(super) fn filter(&self, node: u64, placement: &mut Placement) {
        if node != placement.hosting_node_id {
            retain_local(placement, self.local.get(&node));
        }
    }
}

fn retain_local(placement: &mut Placement, local: Option<&BTreeSet<u64>>) {
    placement
        .destinations
        .retain(|d| local.is_some_and(|s| s.contains(&d.deployment_id)));
}

impl Topology {
    pub(in crate::node) fn projected_before(
        &self,
        node: u64,
        leaf: &Arc<NodeLeaf>,
        changes: &Changes,
    ) -> Arc<NodeLeaf> {
        if let Some(local) = changes.local.get(&node)
            && let NodeLeaf::Placement(p) = leaf.as_ref()
            && p.hosting_node_id != node
        {
            let mut p = p.clone();
            retain_local(&mut p, Some(local));
            return Arc::new(NodeLeaf::Placement(p));
        }
        self.projected(node, leaf)
    }

    pub(in crate::node) fn projected(&self, node: u64, leaf: &Arc<NodeLeaf>) -> Arc<NodeLeaf> {
        match leaf.as_ref() {
            NodeLeaf::Placement(p) if p.hosting_node_id != node => {
                let mut p = p.clone();
                self.network.filter(node, &mut p);
                Arc::new(NodeLeaf::Placement(p))
            }
            _ => leaf.clone(),
        }
    }

    pub(super) fn refresh_network(
        &mut self,
        forest: &Forest,
        dirty: &mut Dirty,
        changes: &mut Changes,
    ) {
        let placements = self.instances.iter().flat_map(|(&d, ids)| {
            ids.iter().filter_map(move |&id| {
                let C::InstanceWrapper(w) = sole(&forest.branches[&(INSTANCE, id)])? else {
                    return None;
                };
                let i = &w.value;
                member(forest, i.node_id)?;
                let config = forest
                    .branches
                    .get(&(DEPLOYMENT, d))?
                    .core
                    .values()
                    .find_map(|c| match c.as_ref() {
                        C::OptionalDeploymentWrapper(w)
                            if w.metadata.authorship.version == i.deployment.version =>
                        {
                            w.value.as_ref()
                        }
                        _ => None,
                    })?;
                Some((i, &config.unredacted))
            })
        });
        let policies = forest
            .branches
            .range((NETWORK_POLICY, 0)..=(NETWORK_POLICY, u64::MAX))
            .filter_map(|(&(_, id), branch)| Some((id, resolve(forest, sole(branch)?)?)));
        let next = Network::build(placements, policies, |d| {
            forest.live_deployment(d).is_some()
        });
        for node in self.network.scopes.keys().chain(next.scopes.keys()) {
            if self.network.local.get(node) != next.local.get(node) {
                changes
                    .local
                    .entry(*node)
                    .or_insert_with(|| self.network.local.get(node).cloned().unwrap_or_default());
                dirty.members.insert(*node);
            } else if self.network.scopes.get(node) != next.scopes.get(node) {
                dirty.members.insert(*node);
            }
        }
        for (&d, ids) in &self.instances {
            if ids
                .iter()
                .any(|id| self.network.destinations.get(id) != next.destinations.get(id))
            {
                dirty.deployments.insert(d);
            }
        }
        self.network = next;
    }
}
