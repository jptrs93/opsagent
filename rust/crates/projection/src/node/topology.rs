//! Reverse dependencies for the shared node forest. Process the final facts of
//! a block in dependency order so moves and simultaneous edits settle once.
use super::*;
use std::net::IpAddr;
mod local;
mod network;
pub use local::{EntityReplay, ProjectionCursor};

type Groups = BTreeMap<u64, BTreeSet<u64>>;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Topology {
    instances: Groups,
    ingresses: Groups,
    profiles: Groups,
    policies: Groups,
    // Index both directions, including placements on absent or evicted nodes.
    nodes_by_deployment: Groups,
    parts: BTreeMap<(u64, u64), Part>,
    network: network::Network,
}

/// One deployment's contribution to the node's shared leaves and scope.
#[derive(Debug, Default, PartialEq, Eq)]
struct Part {
    volume: Option<u64>,
    listeners: BTreeSet<(Port, Option<IpAddr>)>,
    ingresses: Vec<NodeIngress>,
    prefixes: BTreeSet<Path>,
    spaces: BTreeSet<u64>,
}

#[derive(Default)]
struct Dirty {
    deployments: BTreeSet<u64>,
    members: BTreeSet<u64>,
    policies: BTreeSet<u64>,
}

fn unlink<T: Ord>(index: &mut BTreeMap<u64, BTreeSet<T>>, key: u64, value: T) {
    let set = index.get_mut(&key).unwrap();
    set.remove(&value);
    if set.is_empty() {
        index.remove(&key);
    }
}

fn sole(b: &Branch) -> Option<&C> {
    b.core.values().next().map(Box::as_ref)
}

impl Forest {
    pub fn is_member(&self, id: u64) -> bool {
        member(self, id).is_some()
    }
}

fn member(f: &Forest, id: u64) -> Option<&Wrapper<Node>> {
    let C::NodeWrapper(w) = sole(f.branches.get(&(NODE, id))?)? else {
        unreachable!()
    };
    use NodeLifecycleStatus::*;
    matches!(w.value.unredacted.status, MemberActive | MemberDraining).then_some(w)
}

impl NodeForest {
    pub(super) fn refresh<'a>(
        &mut self,
        f: &Forest,
        sources: impl Iterator<Item = (Source, &'a Branch)>,
    ) -> Changes {
        let mut dirty = Dirty::default();
        let mut changes = Changes::default();
        for (key, old) in sources {
            let (series, id) = key;
            let new = f.branches.get(&key);
            match series {
                NODE_PROFILE => {
                    dirty
                        .members
                        .extend(self.topology.profiles.get(&id).into_iter().flatten());
                }
                NODE => {
                    if let Some(C::NodeWrapper(w)) = sole(old)
                        && let Some(profile) =
                            w.value.unredacted.profile_reference().map(|r| r.profile_id)
                    {
                        unlink(&mut self.topology.profiles, profile, id);
                    }
                    if let Some(C::NodeWrapper(w)) = new.and_then(sole)
                        && let Some(profile) =
                            w.value.unredacted.profile_reference().map(|r| r.profile_id)
                    {
                        self.topology
                            .profiles
                            .entry(profile)
                            .or_default()
                            .insert(id);
                    }
                    dirty.members.insert(id);
                    dirty.deployments.extend(
                        self.topology
                            .parts
                            .range((id, 0)..=(id, u64::MAX))
                            .map(|(&(_, d), _)| d),
                    );
                }
                INSTANCE | INGRESS | NETWORK_POLICY => {
                    if series == NETWORK_POLICY {
                        dirty.policies.insert(id);
                    }
                    if let Some(v) = sole(old) {
                        self.topology.link(v, false, &mut dirty);
                    }
                    if let Some(v) = new.and_then(sole) {
                        self.topology.link(v, true, &mut dirty);
                    }
                }
                SOURCE => {
                    for (&(_, d), branch) in
                        f.branches.range((DEPLOYMENT, 0)..=(DEPLOYMENT, u64::MAX))
                    {
                        if branch.pins.iter().any(|&(s, p, _)| s == SOURCE && p == id) {
                            dirty.deployments.insert(d);
                        }
                    }
                }
                DEPLOYMENT => {
                    dirty.deployments.insert(id);
                    dirty
                        .policies
                        .extend(self.topology.policies.get(&id).into_iter().flatten());
                }
                ACME_ISSUANCE | SYSTEM_CONFIG => {
                    self.replace(
                        key,
                        new.and_then(sole).map(independent).into_iter().collect(),
                        &mut changes,
                    );
                }
                _ => {}
            }
        }
        if !dirty.deployments.is_empty() || !dirty.policies.is_empty() {
            self.topology.refresh_network(f, &mut dirty, &mut changes);
        }
        for d in std::mem::take(&mut dirty.deployments) {
            let leaves = self.topology.deployment(f, d, &mut dirty);
            self.replace((DEPLOYMENT, d), leaves, &mut changes);
        }
        for p in std::mem::take(&mut dirty.policies) {
            let leaves = self.topology.policy(f, p);
            self.replace((NETWORK_POLICY, p), leaves, &mut changes);
        }
        for n in dirty.members {
            let mut leaves = Leaves::new();
            let next = member(f, n).map(|w| {
                if let Some(profile) = w.value.unredacted.profile_reference().map(|r| r.profile_id)
                    && let Some(C::NodeProfileWrapper(p)) =
                        f.branches.get(&(NODE_PROFILE, profile)).and_then(sole)
                {
                    leaves.insert(
                        vec![2, n, 6],
                        NodeLeaf::Profile(Box::new(NodeProfileLeaf {
                            profile: p.value.clone(),
                            version: p.metadata.authorship.version.0.into(),
                        })),
                    );
                }
                self.topology
                    .member(&w.value, w.metadata.authorship.version.0, &mut leaves)
            });
            // A remote source can keep the same declaration while one of
            // several destinations moves onto or off this worker.
            if changes.local.contains_key(&n)
                && let Some(prior) = self.scopes.get(&n)
            {
                for path in prior.iter().chain(next.iter().flatten()) {
                    if matches!(path.as_slice(), [4, _, _, 2, _]) {
                        changes
                            .paths
                            .entry(path.clone())
                            .or_insert_with(|| self.leaves.get(path).cloned());
                    }
                }
            }
            if next.as_ref() != self.scopes.get(&n) {
                if let Some(old) = self.scopes.remove(&n) {
                    changes.scopes.insert(n, old);
                }
                if let Some(scope) = next {
                    self.scopes.insert(n, scope);
                }
            }
            self.replace((NODE, n), leaves, &mut changes);
        }
        changes
    }
}

impl Topology {
    fn link(&mut self, leaf: &C, add: bool, dirty: &mut Dirty) {
        let update = |index: &mut Groups, d, id| {
            if add {
                index.entry(d).or_default().insert(id);
            } else {
                unlink(index, d, id);
            }
        };
        match leaf {
            C::InstanceWrapper(w) => {
                let i = &w.value;
                let d = i.deployment.deployment_id;
                dirty.deployments.insert(d);
                update(&mut self.instances, d, i.id);
            }
            C::IngressWrapper(w) => {
                let d = w.value.deployment_id().unwrap();
                dirty.deployments.insert(d);
                update(&mut self.ingresses, d, w.value.id);
            }
            C::NetworkPolicyWrapper(w) => {
                let p = &w.value;
                let deps: BTreeSet<_> = [&p.source, &p.destination]
                    .into_iter()
                    .filter_map(|peer| match &peer.target {
                        NetworkPolicyPeerTarget::DeploymentPeer(x) => Some(x.deployment_id),
                        _ => None,
                    })
                    .collect();
                for d in deps {
                    update(&mut self.policies, d, p.id);
                }
            }
            _ => unreachable!(),
        }
    }

    fn deployment(&mut self, f: &Forest, d: u64, dirty: &mut Dirty) -> Leaves {
        let mut parts = BTreeMap::new();
        let mut leaves = Leaves::new();
        if let Some(branch) = f.branches.get(&(DEPLOYMENT, d)) {
            render_deployment(self, f, d, branch, &mut parts, &mut leaves);
        }
        let previous = self.nodes_by_deployment.remove(&d).unwrap_or_default();
        let next: BTreeSet<_> = parts.keys().copied().collect();
        for &node in previous.union(&next) {
            let old = self.parts.remove(&(node, d)).unwrap_or_default();
            let new = parts.remove(&node).unwrap_or_default();
            if old != new {
                dirty.members.insert(node);
            }
            if next.contains(&node) {
                self.parts.insert((node, d), new);
            }
        }
        if !next.is_empty() {
            self.nodes_by_deployment.insert(d, next);
        }
        leaves
    }

    fn policy(&mut self, f: &Forest, id: u64) -> Leaves {
        let mut leaves = Leaves::new();
        let rule = f
            .branches
            .get(&(NETWORK_POLICY, id))
            .and_then(sole)
            .and_then(|v| resolve(f, v));
        if let Some(rule) = rule {
            add_rule(&mut leaves, id, rule);
        }
        leaves
    }

    fn member(&self, node: &Node, version: u32, leaves: &mut Leaves) -> BTreeSet<Path> {
        let n = node.unredacted.id;
        let mut scope = BTreeSet::from([vec![1], vec![2, n]]);
        let mut live = Vec::new();
        let mut listeners = BTreeSet::new();
        let mut hosted = BTreeSet::<u64>::new();
        for (&(_, deployment_id), p) in self.parts.range((n, 0)..=(n, u64::MAX)) {
            if let Some(volume_id) = p.volume {
                live.push(LiveDeployment {
                    deployment_id,
                    volume_id,
                });
            }
            // The member owns the path, even when an ingress changes target
            // and the old and new deployments refresh in the same block.
            for ingress in &p.ingresses {
                leaves.insert(
                    vec![2, n, 7, ingress.ingress.id],
                    NodeLeaf::Ingress(Box::new(ingress.clone())),
                );
            }
            listeners.extend(p.listeners.iter().copied());
            hosted.extend(&p.spaces);
            scope.extend(p.prefixes.iter().cloned());
        }
        let ingress_publish = listeners
            .into_iter()
            .map(|(port, address)| IngressPublish {
                address: address.map(|ip| match ip {
                    IpAddr::V4(a) => {
                        IngressPublishAddress::IPv4Address(IPv4Address { octets: a.octets() })
                    }
                    IpAddr::V6(a) => {
                        IngressPublishAddress::IPv6Address(IPv6Address { octets: a.octets() })
                    }
                }),
                port,
            })
            .collect();
        let reported = &node.unredacted.reported;
        let endpoint = peer(reported.underlay_address.clone(), reported.wg_public_key);
        for &s in &hosted {
            if s != 0 {
                leaves.insert(
                    vec![3, 1, s, n],
                    NodeLeaf::Peer(Peer {
                        node_id: n,
                        peer_node: endpoint.clone(),
                    }),
                );
            }
        }
        leaves.insert(vec![2, n, 3], NodeLeaf::Live(live));
        leaves.insert(
            vec![2, n, 4],
            NodeLeaf::Local(SelfNode {
                peer_node: endpoint,
                ingress_publish,
            }),
        );
        leaves.insert(
            vec![2, n, 5],
            NodeLeaf::Entity(Box::new(NodeEntityLeaf {
                node: node.clone(),
                version,
            })),
        );
        self.network.extend(n, &mut scope);
        scope
    }
}

fn resolve(f: &Forest, v: &C) -> Option<Rule> {
    let C::NetworkPolicyWrapper(w) = v else {
        unreachable!()
    };
    resolve_rule(&w.value, |d| {
        f.live_deployment(d).map(|v| v.unredacted.space_id)
    })
}

fn resolve_rule(p: &NetworkPolicy, space: impl Fn(u64) -> Option<SpaceNumber>) -> Option<Rule> {
    let target = |peer: &NetworkPolicyPeer| match &peer.target {
        NetworkPolicyPeerTarget::SpacePeer(x) => Some(RulePeer {
            space_id: x.space_id,
            deployment_id: None,
        }),
        NetworkPolicyPeerTarget::DeploymentPeer(x) => {
            space(x.deployment_id).map(|space_id| RulePeer {
                space_id,
                deployment_id: Some(x.deployment_id),
            })
        }
    };
    Some(Rule {
        source: target(&p.source)?,
        destination: target(&p.destination)?,
        ports: p.ports.clone(),
    })
}

fn render_deployment(
    topology: &Topology,
    f: &Forest,
    d: u64,
    branch: &Branch,
    parts: &mut BTreeMap<u64, Part>,
    leaves: &mut Leaves,
) {
    let instances = topology.instances.get(&d).into_iter().flatten().copied();
    let ingresses = topology.ingresses.get(&d).into_iter().flatten().copied();
    // The current placement publishes the current ingress even while the
    // workload is stopped. Only assignments consult pinned versions below.
    let mut publishers = BTreeSet::new();
    if let Some(config) = f.live_deployment(d) {
        let nodes = publishers_for(
            &config.unredacted,
            instances.clone().filter_map(|id| {
                let C::InstanceWrapper(w) = sole(&f.branches[&(INSTANCE, id)])? else {
                    return None;
                };
                Some(&w.value)
            }),
        );
        for n in nodes {
            let part = parts.entry(n).or_default();
            if placed(&config.unredacted).is_some() {
                part.volume = Some(config.unredacted.volume_id.unwrap_or(d));
            }
            if let Some(host) = member(f, n) {
                let host = datamodel::views::of(&host.value.unredacted);
                for id in ingresses.clone() {
                    let Some(C::IngressWrapper(w)) = sole(&f.branches[&(INGRESS, id)]) else {
                        unreachable!()
                    };
                    let ingress = datamodel::views::of(&w.value);
                    publish_ingress(
                        part,
                        &w.value,
                        w.metadata.authorship.version.0,
                        engine::publish_addresses(&ingress.as_ref(), &host.as_ref()),
                        d,
                        config.unredacted.space_id.0,
                    );
                }
                if !part.ingresses.is_empty() {
                    publishers.insert(n);
                }
            }
        }
    }
    let mut configs = BTreeMap::new();
    for leaf in branch.core.values() {
        let C::OptionalDeploymentWrapper(w) = leaf.as_ref() else {
            continue;
        };
        let Some(config) = &w.value else { continue };
        configs.insert(w.metadata.authorship.version, config);
    }
    let mut services = BTreeMap::new();
    for id in instances {
        let C::InstanceWrapper(w) = sole(&f.branches[&(INSTANCE, id)]).unwrap() else {
            unreachable!()
        };
        let i = &w.value;
        let n = i.node_id;
        if i.state == InstanceTarget::Pending {
            continue;
        }
        let part = parts.entry(n).or_default();
        if member(f, n).is_none() {
            continue;
        }
        let config = configs[&i.deployment.version];
        let pin = &config.unredacted.spec.as_container().source_ref;
        if let Some(source) = f.branches.get(&(SOURCE, pin.source_id)) {
            let mut definitions = source.core.values().filter_map(|v| match v.as_ref() {
                C::SourceWrapper(w) => Some(w),
                _ => None,
            });
            if let Some(held) = definitions
                .clone()
                .find(|w| w.metadata.authorship.version == pin.version)
                && let Some(current) = definitions.next_back()
            {
                add_input(
                    leaves,
                    i,
                    config.unredacted.space_id,
                    pin.version,
                    &held.value,
                    &current.value,
                );
            }
        }
        leaves.insert(
            vec![2, n, 2, id],
            NodeLeaf::Assignment(Box::new(Assignment {
                instance_id: id,
                instance: i.clone(),
                config: config.clone(),
            })),
        );
        if config.unredacted.spec.as_container().networking.mode != NetworkingMode::Virtual {
            continue;
        }
        let s = config.unredacted.space_id.0;
        let (_, states) = services.entry(s).or_insert_with(|| {
            (
                config.unredacted.name.dns_label(),
                BTreeMap::<u32, BTreeSet<u64>>::new(),
            )
        });
        if i.state == InstanceTarget::Terminate {
            continue;
        }
        let ordinal = i.instance_ordinal;
        if i.state == InstanceTarget::RunServing {
            states.entry(ordinal).or_default().insert(n);
        }
        part.spaces.insert(s);
        leaves.insert(
            vec![4, s, d, 2, id],
            NodeLeaf::Placement(topology.network.placement(i)),
        );
        if !publishers.is_empty() {
            publishers.insert(n);
            part.prefixes.insert(vec![3, 2, d]);
        }
    }
    for n in publishers {
        let reported = &member(f, n).unwrap().value.unredacted.reported;
        leaves.insert(
            vec![3, 2, d, n],
            NodeLeaf::Peer(Peer {
                node_id: n,
                peer_node: peer(reported.underlay_address.clone(), reported.wg_public_key),
            }),
        );
    }
    for (s, (name, states)) in services {
        let mut ordinals = Vec::new();
        for (ordinal, serving) in states {
            ordinals.push(ordinal);
            for node_id in serving {
                leaves.insert(
                    vec![4, s, d, 3, ordinal.into(), node_id],
                    NodeLeaf::Serving(ServingNode { node_id }),
                );
            }
        }
        leaves.insert(
            vec![5, s, d],
            NodeLeaf::Dns(DnsService {
                deployment_id: d,
                name,
                ordinals,
            }),
        );
    }
}

fn placed(d: &datamodel::partitions::unredacted::Deployment) -> Option<u64> {
    match &d.scheduling.placement {
        SchedulingPlacement::DedicatedNodesScheduling(p) => p.nodes.first().copied(),
        SchedulingPlacement::DynamicScheduling(_) => None,
    }
}

fn publishers_for<'a>(
    d: &datamodel::partitions::unredacted::Deployment,
    instances: impl Iterator<Item = &'a Instance>,
) -> BTreeSet<u64> {
    match placed(d) {
        Some(node) => BTreeSet::from([node]),
        None => instances
            .filter(|i| i.deployment.deployment_id == d.id && i.state == InstanceTarget::RunServing)
            .map(|i| i.node_id)
            .collect(),
    }
}

fn add_input(
    leaves: &mut Leaves,
    i: &Instance,
    space: SpaceNumber,
    version: PositiveU32,
    source: &datamodel::entities::core::Source,
    current: &datamodel::entities::core::Source,
) {
    let available = engine::sources::available(current, space);
    leaves.insert(
        vec![2, i.node_id, 8, i.id],
        NodeLeaf::Input(Box::new(AssignedSource {
            instance_id: i.id,
            definition: source.clone(),
            version,
            available,
            current_credential: if available {
                current.credential.clone()
            } else {
                None
            },
        })),
    );
}

fn publish_ingress(
    part: &mut Part,
    ingress: &Ingress,
    version: u32,
    addresses: Vec<Option<IpAddr>>,
    d: u64,
    space: u64,
) {
    if addresses.is_empty() {
        return;
    }
    part.ingresses.push(NodeIngress {
        ingress: ingress.clone(),
        version,
    });
    part.prefixes
        .extend([vec![3, 2, d], vec![4, space, d], vec![5, space, d]]);
    if ingress.acme_method().is_some() {
        part.prefixes
            .insert(vec![7, hostname_key(&ingress.hostname.0)]);
    }
    for address in addresses {
        part.listeners
            .extend(ingress.host_ports().map(|p| (p, address)));
    }
}

fn add_rule(leaves: &mut Leaves, id: u64, rule: Rule) {
    for (tag, target) in [(1, &rule.source), (2, &rule.destination)] {
        leaves.insert(
            vec![
                6,
                tag,
                target.space_id.0,
                target.deployment_id.unwrap_or(0),
                id,
            ],
            NodeLeaf::Rule(PolicyRule {
                policy_id: id,
                rule: rule.clone(),
            }),
        );
    }
}
