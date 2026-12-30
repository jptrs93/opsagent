//! One shared set of typed leaves, with path prefixes for each member.
//! The cluster transport owns encoding and the authenticated node identity.
use super::*;
use datamodel::projections::*;
use std::sync::Arc;

mod topology;
use topology::Topology;
pub use topology::{EntityReplay, ProjectionCursor};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeLeaf {
    Cluster(ClusterULA),
    Entity(Box<NodeEntityLeaf>),
    Profile(Box<NodeProfileLeaf>),
    Ingress(Box<NodeIngress>),
    Local(SelfNode),
    Assignment(Box<Assignment>),
    Input(Box<AssignedSource>),
    Live(Vec<LiveDeployment>),
    Peer(Peer),
    Placement(Placement),
    Serving(ServingNode),
    Dns(DnsService),
    Rule(PolicyRule),
    Acme(NodeAcmeAttempt),
}

#[derive(Debug, PartialEq, Eq)]
pub struct StoreReset {
    pub repo: String,
    pub requested_at: i64,
    pub version: u32,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct NodeFrame {
    pub control: Option<datamodel::wire::ControlSequence>,
    pub block_seq: u64,
    pub snapshot: bool,
    pub entries: BTreeMap<Path, Option<Arc<NodeLeaf>>>,
    /// Subscribe.Resets travels alongside projection frames in memory.
    /// Some replaces the entire set, None leaves it unchanged.
    pub resets: Option<Arc<[StoreReset]>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct NodeForest {
    resets: Arc<[StoreReset]>,
    leaves: BTreeMap<Path, Arc<NodeLeaf>>,
    scopes: BTreeMap<u64, BTreeSet<Path>>,
    topology: Topology,
    paths: BTreeMap<Source, BTreeSet<Path>>,
}

#[derive(Debug, Default)]
pub struct NodePublication {
    pub frames: BTreeMap<u64, NodeFrame>,
    /// Draining instance to subscribers that previously took its routes.
    pub withdrawals: BTreeMap<u64, Vec<u64>>,
}

// Capture target membership before replacing any leaves. Scope loss alone
// can generate the same frame as an actual removal from the shared tree.
struct Target {
    instance: u64,
    serving: Path,
    dns: Path,
    ordinal: u32,
    advertised: bool,
}

impl NodeForest {
    fn advertised(&self, path: &Path, ordinal: u32) -> bool {
        matches!(self.leaves.get(path).map(Arc::as_ref), Some(NodeLeaf::Dns(d)) if d.ordinals.contains(&ordinal))
    }

    fn target(&self, delta: &Delta, id: u64) -> Option<Target> {
        let old = delta.before.get(&(INSTANCE, id))?.core.values().next()?;
        let C::InstanceWrapper(w) = old.as_ref() else {
            unreachable!()
        };
        let i = &w.value;
        if i.state != InstanceTarget::RunServing {
            return None;
        }
        let NodeLeaf::Assignment(a) = self.leaves.get(&[2, i.node_id, 2, id][..])?.as_ref() else {
            unreachable!()
        };
        let space = a.config.unredacted.space_id.0;
        let deployment = a.config.unredacted.id;
        let ordinal = i.instance_ordinal;
        let serving = vec![4, space, deployment, 3, ordinal.into(), i.node_id];
        if !self.leaves.contains_key(&serving) {
            return None;
        }
        let dns = vec![5, space, deployment];
        Some(Target {
            instance: id,
            serving,
            ordinal,
            advertised: self.advertised(&dns, ordinal),
            dns,
        })
    }
}

fn peer(address: NodeReportedUnderlayAddress, wg_public_key: [u8; 32]) -> PeerNode {
    let underlay_address = match address {
        NodeReportedUnderlayAddress::IPv4Address(a) => PeerNodeUnderlayAddress::IPv4Address(a),
        NodeReportedUnderlayAddress::IPv6Address(a) => PeerNodeUnderlayAddress::IPv6Address(a),
    };
    PeerNode {
        underlay_address: Some(underlay_address),
        wg_public_key,
        wg_listen_port: Port(51833),
    }
}

type Leaves = BTreeMap<Path, NodeLeaf>;

/// Each path belongs to one deployment, member, policy or independent source.
/// Keep only the prior scopes that changed, plus the paths touched this block.
#[derive(Default)]
struct Changes {
    paths: BTreeMap<Path, Option<Arc<NodeLeaf>>>,
    local: BTreeMap<u64, BTreeSet<u64>>,
    scopes: BTreeMap<u64, BTreeSet<Path>>,
}

impl Forest {
    pub fn member_resets(&self) -> Vec<datamodel::protocols::StoreReset> {
        store_resets(self)
            .iter()
            .map(|r| datamodel::protocols::StoreReset {
                repo: r.repo.clone(),
                requested_at: r.requested_at,
                version: r.version,
            })
            .collect()
    }
}

fn store_resets(f: &Forest) -> Arc<[StoreReset]> {
    f.branches
        .range((NIX_STORE_GENERATION, 0)..=(NIX_STORE_GENERATION, u64::MAX))
        .map(|(_, branch)| {
            let C::NixStoreGenerationWrapper(w) = branch.core.values().next().unwrap().as_ref()
            else {
                unreachable!()
            };
            StoreReset {
                repo: w.value.repo.0.clone(),
                requested_at: w.metadata.acceptance.time,
                version: w.metadata.authorship.version.0,
            }
        })
        .collect()
}

impl NodeForest {
    /// Seed every dependency and render every branch from committed facts.
    pub fn build(f: &Forest) -> Self {
        let mut out = Self {
            resets: store_resets(f),
            ..Self::default()
        };
        let empty = Branch::default();
        let sources = [
            NODE,
            DEPLOYMENT,
            INSTANCE,
            NETWORK_POLICY,
            INGRESS,
            ACME_ISSUANCE,
            SYSTEM_CONFIG,
        ]
        .into_iter()
        .flat_map(|s| {
            f.branches
                .range((s, 0)..=(s, u64::MAX))
                .map(|(&key, _)| (key, &empty))
        });
        out.refresh(f, sources);
        out
    }

    fn replace(&mut self, source: Source, leaves: Leaves, changes: &mut Changes) {
        let mut paths = self.paths.remove(&source).unwrap_or_default();
        if !leaves.is_empty() {
            self.paths.insert(source, leaves.keys().cloned().collect());
        }
        for (path, leaf) in leaves {
            paths.remove(&path);
            if self.leaves.get(&path).is_some_and(|old| **old == leaf) {
                continue;
            }
            let previous = self.leaves.insert(path.clone(), Arc::new(leaf));
            changes.paths.insert(path, previous);
        }
        for removed in paths {
            let previous = self.leaves.remove(&removed);
            changes.paths.insert(removed, previous);
        }
    }

    pub fn snapshot(&self, node: u64, block_seq: u64) -> Option<NodeFrame> {
        let mut frame = NodeFrame {
            block_seq,
            snapshot: true,
            resets: Some(self.resets.clone()),
            ..Default::default()
        };
        for prefix in self.scopes.get(&node)? {
            for (path, value) in self.under(prefix) {
                frame
                    .entries
                    .insert(path.clone(), Some(self.topology.projected(node, value)));
            }
        }
        Some(frame)
    }

    /// Compute changed paths once per tenant. A scope change also includes
    /// unchanged leaves under the prefixes the node gained or lost.
    pub fn apply(
        &mut self,
        f: &Forest,
        delta: &Delta,
        nodes: impl Iterator<Item = u64>,
        seq: u64,
    ) -> BTreeMap<u64, NodeFrame> {
        self.publish(f, delta, nodes, seq, std::iter::empty())
            .frames
    }

    /// Compare only new drains with the routes before and after the block.
    pub fn publish(
        &mut self,
        f: &Forest,
        delta: &Delta,
        nodes: impl Iterator<Item = u64>,
        seq: u64,
        drains: impl Iterator<Item = u64>,
    ) -> NodePublication {
        let mut targets: Vec<_> = drains.filter_map(|id| self.target(delta, id)).collect();
        let changes = self.refresh(f, delta.before.iter().map(|(&key, b)| (key, b)));
        let resets_changed = delta
            .before
            .range((NIX_STORE_GENERATION, 0)..=(NIX_STORE_GENERATION, u64::MAX))
            .next()
            .is_some();
        if resets_changed {
            self.resets = store_resets(f);
        }
        targets.retain(|t| {
            !self.leaves.contains_key(&t.serving)
                || (t.advertised && !self.advertised(&t.dns, t.ordinal))
        });
        let mut publication = NodePublication::default();
        for target in &targets {
            publication.withdrawals.insert(target.instance, Vec::new());
        }
        for node in nodes {
            let Some(scope) = self.scopes.get(&node) else {
                continue;
            };
            let old = changes.scopes.get(&node).unwrap_or(scope);
            for target in &targets {
                if includes(old, &target.serving) {
                    publication
                        .withdrawals
                        .get_mut(&target.instance)
                        .unwrap()
                        .push(node);
                }
            }
            let mut frame = NodeFrame {
                block_seq: seq,
                resets: resets_changed.then(|| self.resets.clone()),
                ..Default::default()
            };
            for (path, previous) in &changes.paths {
                if includes(scope, path)
                    && let Some(value) = self.leaves.get(path)
                {
                    let next = self.topology.projected(node, value);
                    if matches!(value.as_ref(), NodeLeaf::Placement(_))
                        && let Some(previous) = previous
                        && includes(old, path)
                        && self.topology.projected_before(node, previous, &changes) == next
                    {
                        continue;
                    }
                    frame.entries.insert(path.clone(), Some(next));
                } else if previous.is_some() && includes(old, path) {
                    frame.entries.insert(path.clone(), None);
                }
            }
            // Changed leaves were handled above, including any that no longer
            // exist. The current forest supplies all unchanged leaves.
            if changes.scopes.contains_key(&node) {
                for prefix in scope.difference(old) {
                    for (path, value) in self.under(prefix) {
                        if !includes(old, path) {
                            frame
                                .entries
                                .insert(path.clone(), Some(self.topology.projected(node, value)));
                        }
                    }
                }
                for prefix in old.difference(scope) {
                    for (path, _) in self.under(prefix) {
                        if !includes(scope, path) && !changes.paths.contains_key(path) {
                            frame.entries.insert(path.clone(), None);
                        }
                    }
                }
            }
            publication.frames.insert(node, frame);
        }
        publication
    }

    fn under<'a>(
        &'a self,
        prefix: &'a Path,
    ) -> impl Iterator<Item = (&'a Path, &'a Arc<NodeLeaf>)> {
        self.leaves
            .range(prefix.clone()..)
            .take_while(move |(p, _)| p.starts_with(prefix))
    }
}

fn includes(scope: &BTreeSet<Path>, path: &[u64]) -> bool {
    (1..=path.len()).any(|len| scope.contains(&path[..len]))
}

fn independent(leaf: &C) -> (Path, NodeLeaf) {
    match leaf {
        C::SystemConfigWrapper(c) => (
            vec![1],
            NodeLeaf::Cluster(ClusterULA {
                ula_prefix: c.value.unredacted.network_ula_prefix,
            }),
        ),
        C::AcmeIssuanceAttemptWrapper(w) => (
            vec![7, hostname_key(&w.value.hostname.0), 2, w.value.id],
            NodeLeaf::Acme(NodeAcmeAttempt {
                attempt: w.value.clone(),
                version: w.metadata.authorship.version.0,
            }),
        ),
        _ => unreachable!(),
    }
}

impl From<NodeFrame> for datamodel::wire::ProjectionFrame {
    fn from(frame: NodeFrame) -> Self {
        use datamodel::{Record, wire::*};
        let entries = frame
            .entries
            .into_iter()
            .map(|(elements, value)| {
                let node = value.map(|leaf| ProjectionNode {
                    key: *elements.last().unwrap(),
                    kind: ProjectionNodeKind::Leaf,
                    children: Vec::new(),
                    leaf: match leaf.as_ref() {
                        NodeLeaf::Cluster(v) => v.encoded(),
                        NodeLeaf::Entity(v) => v.encoded(),
                        NodeLeaf::Profile(v) => v.encoded(),
                        NodeLeaf::Ingress(v) => v.encoded(),
                        NodeLeaf::Local(v) => v.encoded(),
                        NodeLeaf::Assignment(v) => v.encode_leaf(),
                        NodeLeaf::Input(v) => v.encode_leaf(),
                        NodeLeaf::Live(v) => v.encoded(),
                        NodeLeaf::Peer(v) => v.encode_leaf(),
                        NodeLeaf::Placement(v) => v.encode_leaf(),
                        NodeLeaf::Serving(_) => Vec::new(),
                        NodeLeaf::Dns(v) => v.encode_leaf(),
                        NodeLeaf::Rule(v) => v.encode_leaf(),
                        NodeLeaf::Acme(v) => v.encoded(),
                    },
                });
                ProjectionEntry {
                    path: ProjectionPath { elements },
                    removed: node.is_none(),
                    node,
                }
            })
            .collect();
        Self {
            block_seq: frame.block_seq,
            control: frame.control,
            snapshot: frame.snapshot,
            entries,
        }
    }
}
