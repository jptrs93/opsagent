//! Reconstruction for one member or a distributor. The common feed supplies topology.
//! Only local assignments, the member and its profile need full records.
//! The member has the full body of every version of its own node. Only a
//! user's write of entities may change the profile it applies.
//! A malformed input ends this replay session. No partially built frame
//! reaches reconciliation. The caller authenticates core. This layer binds each full body to it.
use super::*;
use datamodel::{
    Record,
    block::MutationKind,
    operation_id::client::ENTITY_WRITES,
    partitions::{redacted, unredacted as public},
    protocols::{EntityFrame, EntityUpdate},
    views::{
        ViewRecord,
        core::{IngressConfigView, IngressView, NodeView},
        unredacted::{self, NodeProfileView, SystemConfigView},
    },
    wire::{CoreStreamFrame, ProjectionFrame},
};
use std::collections::VecDeque;

type Checked<T> = std::result::Result<T, &'static str>;
type Key = (u32, u64, u32);

#[derive(Default)]
pub struct EntityReplay {
    through: u64,
    nodes: BTreeMap<u64, (u32, unredacted::NodeView)>,
    profiles: BTreeMap<u64, u32>,
    deployments: BTreeMap<(u64, u32), public::Deployment>,
    live: BTreeMap<u64, u32>,
    sources: BTreeMap<(u64, u32), datamodel::entities::core::Source>,
    source_pins: BTreeMap<(u64, u32), usize>,
    pins: BTreeMap<(u64, u32), usize>,
    instances: BTreeMap<u64, Instance>,
    ingresses: BTreeMap<u64, (u32, IngressView)>,
    policies: BTreeMap<u64, NetworkPolicy>,
    attempts: BTreeMap<u64, (u32, AcmeIssuanceAttempt)>,
    ula: Option<[u8; 6]>,
    // One derived body commitment per version, for checking full EntityEntry payloads.
    commitments: BTreeMap<Key, [u8; 32]>,
    full: BTreeMap<Key, Vec<u8>>,
    node: u64,
    started: bool,
    distributor: bool,
    changed: bool,
    unproven: BTreeMap<u64, VecDeque<Unproven>>,
    profile: BTreeMap<u64, Option<redacted::NodeProfileChoice>>,
    previous: ProjectionCursor,
}

/// Only the prior leaves are private to each downstream subscription.
#[derive(Default, Debug)]
pub struct ProjectionCursor {
    previous: Leaves,
}

struct Unproven {
    version: u32,
    commitment: [u8; 32],
    user: bool,
}

impl std::fmt::Debug for EntityReplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntityReplay")
            .field("through", &self.through)
            .field("node", &self.node)
            .field("started", &self.started)
            .finish_non_exhaustive()
    }
}

fn read<T: Record>(b: &[u8]) -> Checked<T> {
    T::decode(b).map_err(|_| "invalid replay payload")
}

fn view<T: ViewRecord>(b: &[u8]) -> Checked<T::View> {
    let (view, _) = T::validated(b.to_vec().into()).map_err(|_| "invalid replay payload")?;
    Ok(view)
}

impl EntityReplay {
    pub fn new(node: u64) -> Self {
        Self {
            node,
            ..Default::default()
        }
    }

    pub fn distributor(node: u64) -> Self {
        Self {
            distributor: true,
            ..Self::new(node)
        }
    }

    pub fn member_pins(&self) -> impl Iterator<Item = ([u8; 32], u64)> + '_ {
        self.nodes
            .iter()
            .map(|(&id, (_, n))| (n.reported().tls_key_fingerprint(), id))
    }

    pub fn projection(
        &self,
        node: u64,
        cursor: &mut ProjectionCursor,
        snapshot: bool,
    ) -> Checked<ProjectionFrame> {
        if !self.distributor || !self.started {
            return Err("no verified distribution snapshot");
        }
        if !snapshot && !self.changed {
            return Ok(NodeFrame {
                block_seq: self.through,
                ..Default::default()
            }
            .into());
        }
        Ok(cursor.publish(self.through, self.render(node)?, snapshot))
    }

    pub fn core(&mut self, frame: &CoreStreamFrame) -> Checked<()> {
        if self.started {
            return Err("unpaired core after snapshot");
        }
        // Before the snapshot, replay may omit reported-only blocks.
        if (self.through == 0 && frame.block_seq != 1) || frame.block_seq <= self.through {
            return Err("out-of-order core replay");
        }
        self.advance(frame).map(|_| ())
    }

    fn advance(&mut self, frame: &CoreStreamFrame) -> Checked<bool> {
        let mut changed = false;
        // Recheck only versions whose last reference may have gone.
        // Scanning all instances per historical block makes catch-up quadratic.
        let mut released = BTreeSet::new();
        let mut released_sources = BTreeSet::new();
        let mutations = frame.events.iter().flat_map(|e| {
            let user = e.header.operation_id == ENTITY_WRITES;
            e.mutations.iter().map(move |m| (user, m))
        });
        for (user, m) in mutations {
            let h = &m.header;
            let (id, v) = (h.entity_id, h.version);
            if !matches!(
                h.entity_type,
                NODE | NODE_PROFILE
                    | DEPLOYMENT
                    | SOURCE
                    | INSTANCE
                    | INGRESS
                    | NETWORK_POLICY
                    | ACME_ISSUANCE
                    | SYSTEM_CONFIG
            ) {
                continue;
            }
            changed = true;
            let delete = h.kind == MutationKind::Delete;
            if delete != m.unredacted.is_none() {
                return Err("missing or unexpected core body");
            }
            let bytes = m.unredacted.as_deref().unwrap_or_default();
            match h.entity_type {
                NODE => {
                    if let Some((old, _)) = self.nodes.remove(&id) {
                        self.commitments.remove(&(NODE, id, old));
                    }
                    if (self.distributor || id == self.node) && !delete {
                        self.unproven.entry(id).or_default().push_back(Unproven {
                            version: v,
                            commitment: m.body_commitment(),
                            user,
                        });
                    }
                    if !delete {
                        // The unredacted node omits key inventory and inline
                        // SSH and sudo settings. Use the full local version
                        // when projecting this worker's own node.
                        let n = view::<public::Node>(bytes)?;
                        if n.id() != id {
                            return Err("invalid peer");
                        }
                        if matches!(
                            n.status(),
                            NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                        ) {
                            self.commitments.insert((NODE, id, v), m.body_commitment());
                            self.nodes.insert(id, (v, n));
                        } else if self.distributor
                            && n.status() != NodeLifecycleStatus::EnrollmentRequested
                        {
                            self.unproven.remove(&id);
                            self.profile.remove(&id);
                        }
                    }
                }
                NODE_PROFILE => {
                    if let Some(old) = self.profiles.remove(&id) {
                        self.commitments.remove(&(NODE_PROFILE, id, old));
                    }
                    if !delete {
                        if NodeProfileView::validate(bytes)
                            .map_err(|_| "invalid replay payload")?
                            .id()
                            != id
                        {
                            return Err("invalid profile");
                        }
                        self.commitments
                            .insert((NODE_PROFILE, id, v), m.body_commitment());
                        self.profiles.insert(id, v);
                    }
                }
                SOURCE => {
                    if let Some((&previous, _)) =
                        self.sources.range((id, 0)..=(id, u32::MAX)).next_back()
                    {
                        released_sources.insert(previous);
                    }
                    if delete {
                        self.sources.retain(|&(key, _), _| key != id);
                    } else {
                        let source = read::<datamodel::entities::core::Source>(bytes)?;
                        if source.id != id {
                            return Err("invalid source");
                        }
                        self.sources.insert((id, v), source);
                    }
                }
                DEPLOYMENT => {
                    if let Some(old) = self.live.remove(&id) {
                        released.insert((id, old));
                    }
                    if !delete {
                        let config = read::<public::Deployment>(bytes)?;
                        if config.id != id {
                            return Err("invalid deployment");
                        }
                        self.commitments
                            .insert((DEPLOYMENT, id, v), m.body_commitment());
                        self.live.insert(id, v);
                        let pin = &config.spec.as_container().source_ref;
                        *self
                            .source_pins
                            .entry((pin.source_id, pin.version.0))
                            .or_default() += 1;
                        self.deployments.insert((id, v), config);
                    }
                }
                INSTANCE => {
                    if let Some(old) = self.instances.remove(&id) {
                        let key = (old.deployment.deployment_id, old.deployment.version.0);
                        let count = self.pins.get_mut(&key).unwrap();
                        *count -= 1;
                        if *count == 0 {
                            self.pins.remove(&key);
                            released.insert(key);
                        }
                    }
                    if !delete {
                        let i = read::<Instance>(bytes)?;
                        if i.id != id {
                            return Err("invalid instance");
                        }
                        if i.state != InstanceTarget::Finalized {
                            let key = (i.deployment.deployment_id, i.deployment.version.0);
                            *self.pins.entry(key).or_default() += 1;
                            self.instances.insert(id, i);
                        }
                    }
                }
                INGRESS => {
                    self.ingresses.remove(&id);
                    if !delete {
                        let ingress = view::<Ingress>(bytes)?;
                        let d = ingress.as_ref().deployment_id().ok_or("empty ingress")?;
                        if ingress.id() != id
                            || matches!(ingress.config(),
                            IngressConfigView::HttpsConfig(h) if h.routes().any(|r| r.target().deployment_id() != d))
                        {
                            return Err("invalid ingress");
                        }
                        self.ingresses.insert(id, (v, ingress));
                    }
                }
                NETWORK_POLICY => {
                    self.policies.remove(&id);
                    if !delete {
                        self.policies.insert(id, read(bytes)?);
                    }
                }
                ACME_ISSUANCE => {
                    self.attempts.remove(&id);
                    if !delete {
                        self.attempts.insert(id, (v, read(bytes)?));
                    }
                }
                SYSTEM_CONFIG => {
                    self.ula = if delete {
                        None
                    } else {
                        Some(
                            SystemConfigView::validate(bytes)
                                .map_err(|_| "invalid replay payload")?
                                .network_ula_prefix(),
                        )
                    };
                }
                _ => unreachable!(),
            }
        }
        // The final block state decides. A terminating assignment can
        // outlive its deployment's current version.
        for key in released {
            if self.live.get(&key.0) != Some(&key.1) && !self.pins.contains_key(&key) {
                self.commitments.remove(&(DEPLOYMENT, key.0, key.1));
                let config = self
                    .deployments
                    .remove(&key)
                    .ok_or("missing deployment version")?;
                let pin = &config.spec.as_container().source_ref;
                let source = (pin.source_id, pin.version.0);
                let count = self.source_pins.get_mut(&source).unwrap();
                *count -= 1;
                if *count == 0 {
                    self.source_pins.remove(&source);
                    released_sources.insert(source);
                }
            }
        }
        // Keep the current availability decision plus every definition
        // pinned by a surviving deployment version.
        for key in released_sources {
            if !self.source_pins.contains_key(&key)
                && self
                    .sources
                    .range(key..=(key.0, u32::MAX))
                    .next_back()
                    .is_some_and(|(current, _)| *current != key)
            {
                self.sources.remove(&key);
            }
        }
        self.through = frame.block_seq;
        Ok(changed)
    }

    pub fn snapshot(&mut self, frame: &EntityFrame) -> Checked<ProjectionFrame> {
        if self.started {
            return Err("duplicate entity snapshot");
        }
        self.apply(frame)?;
        let leaves = self.local_view()?;
        self.started = true;
        Ok(self.previous.publish(self.through, leaves, true))
    }

    pub fn update(&mut self, pair: &EntityUpdate) -> Checked<ProjectionFrame> {
        if !self.started
            || self.through.checked_add(1) != Some(pair.core.block_seq)
            || pair.core.block_seq != pair.entities.block_seq
        {
            return Err("unmatched entity update");
        }
        let changed = self.advance(&pair.core)?;
        self.changed = changed || !pair.entities.entries.is_empty();
        self.apply(&pair.entities)?;
        if !self.changed {
            return Ok(NodeFrame {
                block_seq: self.through,
                ..Default::default()
            }
            .into());
        }
        let leaves = self.local_view()?;
        Ok(self.previous.publish(self.through, leaves, false))
    }

    fn local_view(&self) -> Checked<Leaves> {
        if self.distributor && engine::hosting::standalone(self.node) {
            return Ok(Leaves::new());
        }
        self.render(self.node)
    }

    fn prove(&mut self, id: u64, version: u32, value: &[u8]) -> Checked<[u8; 32]> {
        let next = self
            .unproven
            .get_mut(&id)
            .and_then(VecDeque::pop_front)
            .ok_or("unexpected version of member")?;
        if next.version != version
            || datamodel::redacted::projection_hash(NODE, value) != Some(next.commitment)
        {
            return Err("member version differs from core commitment");
        }
        // A historical member version only contributes its profile. The
        // current version becomes an owned node when rendering the leaves.
        let node = NodeView::validate(value).map_err(|_| "invalid replay payload")?;
        let profile = node
            .redacted()
            .profile()
            .map(|p| p.to_owned_record())
            .transpose()
            .map_err(|_| "invalid replay payload")?;
        if !next.user && self.profile.get(&id).is_some_and(|held| *held != profile) {
            return Err("member profile changed outside a user write");
        }
        self.profile.insert(id, profile);
        Ok(next.commitment)
    }

    fn apply(&mut self, frame: &EntityFrame) -> Checked<()> {
        if frame.block_seq != self.through {
            return Err("entity head differs from replay");
        }
        let mut seen = BTreeSet::new();
        for e in &frame.entries {
            let key = (e.entity_type, e.entity_id, e.version);
            if !seen.insert(key) {
                return Err("duplicate entity entry");
            }
            if let Some(value) = &e.payload {
                let hash = if key.0 == NODE
                    && (key.1 == self.node || self.distributor && self.nodes.contains_key(&key.1))
                {
                    let hash = self.prove(key.1, key.2, value)?;
                    if !self.commitments.contains_key(&key) {
                        continue;
                    }
                    hash
                } else {
                    datamodel::redacted::projection_hash(key.0, value)
                        .ok_or("invalid full entity")?
                };
                if self.commitments.get(&key) != Some(&hash) {
                    return Err("full entity differs from core commitment");
                }
                if self.full.insert(key, value.clone()).is_some() {
                    return Err("duplicate full version");
                }
            } else if self.full.remove(&key).is_none() {
                return Err("unknown version removed");
            }
        }
        if self.distributor && (!self.started || !frame.entries.is_empty() || self.changed) {
            let mut required = BTreeSet::new();
            for (&id, (version, node)) in &self.nodes {
                required.insert((NODE, id, *version));
                if let Some(profile) = node.as_ref().profile_reference() {
                    let id = profile.profile_id();
                    let version = self.profiles.get(&id).ok_or("missing member profile")?;
                    required.insert((NODE_PROFILE, id, *version));
                }
            }
            for instance in self.instances.values() {
                if instance.state != InstanceTarget::Pending
                    && self.nodes.contains_key(&instance.node_id)
                {
                    let pin = &instance.deployment;
                    required.insert((DEPLOYMENT, pin.deployment_id, pin.version.0));
                }
            }
            if self.full.keys().ne(required.iter()) {
                return Err("incomplete or unexpected distribution scope");
            }
        }
        self.unproven.retain(|_, q| !q.is_empty());
        if self
            .unproven
            .keys()
            .any(|id| !self.distributor || self.nodes.contains_key(id))
        {
            return Err("missing version of member");
        }
        Ok(())
    }
}

impl ProjectionCursor {
    pub fn from_forest(
        &mut self,
        forest: &NodeForest,
        node: u64,
        seq: u64,
        snapshot: bool,
    ) -> Checked<ProjectionFrame> {
        let view = forest.snapshot(node, seq).ok_or("missing replica member")?;
        let leaves = view
            .entries
            .into_iter()
            .map(|(path, value)| (path, Arc::unwrap_or_clone(value.unwrap())))
            .collect();
        Ok(self.publish(seq, leaves, snapshot))
    }

    fn publish(&mut self, block_seq: u64, next: Leaves, snapshot: bool) -> ProjectionFrame {
        let mut frame = NodeFrame {
            block_seq,
            snapshot,
            ..Default::default()
        };
        for (path, leaf) in &next {
            if self.previous.get(path) != Some(leaf) {
                frame
                    .entries
                    .insert(path.clone(), Some(Arc::new(leaf.clone())));
            }
        }
        for path in self.previous.keys() {
            if !next.contains_key(path) {
                frame.entries.insert(path.clone(), None);
            }
        }
        self.previous = next;
        frame.into()
    }
}

impl EntityReplay {
    fn full<T: Record>(&self, key: Key) -> Checked<T> {
        read(self.full.get(&key).ok_or("missing full version")?)
    }

    fn render(&self, n: u64) -> Checked<Leaves> {
        let (version, public_node) = self.nodes.get(&n).ok_or("missing active member")?;
        let own: Node = self.full((NODE, n, *version))?;
        if own.unredacted.encoded() != public_node.as_bytes() {
            return Err("member differs from replay");
        }
        let mut leaves = Leaves::new();
        let mut required = BTreeSet::from([(NODE, n, *version)]);
        if let Some(p) = own.unredacted.profile_reference().map(|r| r.profile_id) {
            let &v = self.profiles.get(&p).ok_or("missing member profile")?;
            let profile: NodeProfile = self.full((NODE_PROFILE, p, v))?;
            if profile.unredacted.id != p {
                return Err("wrong profile");
            }
            required.insert((NODE_PROFILE, p, v));
            leaves.insert(
                vec![2, n, 6],
                NodeLeaf::Profile(Box::new(NodeProfileLeaf {
                    profile,
                    version: v.into(),
                })),
            );
        }
        if let Some(ula_prefix) = self.ula {
            leaves.insert(vec![1], NodeLeaf::Cluster(ClusterULA { ula_prefix }));
        }
        let mut topology = Topology::default();
        let mut publishers: Groups = BTreeMap::new();
        for (&d, &v) in &self.live {
            let config = &self.deployments[&(d, v)];
            if let Some(host) = placed(config)
                && host == n
            {
                topology.parts.entry((host, d)).or_default().volume =
                    Some(config.volume_id.unwrap_or(d));
            }
        }
        for (version, ingress) in self.ingresses.values() {
            let ingress = ingress.as_ref();
            let d = ingress.deployment_id().unwrap();
            let &v = self.live.get(&d).ok_or("missing ingress target")?;
            let config = &self.deployments[&(d, v)];
            for host in publishers_for(config, self.instances.values()) {
                let Some((_, node)) = self.nodes.get(&host) else {
                    continue;
                };
                // Remote publishers contribute peers only. Keep the listener
                // and complete route leaves local to this member.
                if host != n {
                    if engine::publishes(&ingress, &node.as_ref()) {
                        publishers.entry(d).or_default().insert(host);
                    }
                    continue;
                }
                let part = topology.parts.entry((host, d)).or_default();
                let addresses = engine::publish_addresses(&ingress, &node.as_ref());
                let ingress = read(ingress.bytes())?;
                publish_ingress(part, &ingress, *version, addresses, d, config.space_id.0);
                if !part.ingresses.is_empty() {
                    publishers.entry(d).or_default().insert(host);
                }
            }
        }
        let placements = self.instances.values().filter_map(|i| {
            self.nodes.get(&i.node_id)?;
            Some((
                i,
                self.deployments
                    .get(&(i.deployment.deployment_id, i.deployment.version.0))?,
            ))
        });
        let rules = self.policies.iter().filter_map(|(&id, p)| {
            let rule = resolve_rule(p, |d| {
                self.deployments
                    .get(&(d, *self.live.get(&d)?))
                    .map(|v| v.space_id)
            })?;
            add_rule(&mut leaves, id, rule.clone());
            Some((id, rule))
        });
        topology.network =
            network::Network::build(placements, rules, |id| self.live.contains_key(&id));
        let mut services = BTreeMap::new();
        for (&id, i) in &self.instances {
            let host = i.node_id;
            if i.state == InstanceTarget::Pending || !self.nodes.contains_key(&host) {
                continue;
            }
            let (d, v) = (i.deployment.deployment_id, i.deployment.version.0);
            let config = self
                .deployments
                .get(&(d, v))
                .ok_or("missing pinned deployment")?;
            if host == n {
                let key = (DEPLOYMENT, d, v);
                required.insert(key);
                let full: Deployment = self.full(key)?;
                if !full.exact_dependencies() {
                    return Err("invalid deployment dependency declaration");
                }
                if &full.unredacted != config {
                    return Err("deployment differs from replay");
                }
                let pin = &config.spec.as_container().source_ref;
                if let Some(source) = self.sources.get(&(pin.source_id, pin.version.0)) {
                    let (_, current) = self
                        .sources
                        .range((pin.source_id, 0)..=(pin.source_id, u32::MAX))
                        .next_back()
                        .unwrap();
                    add_input(
                        &mut leaves,
                        i,
                        config.space_id,
                        pin.version,
                        source,
                        current,
                    );
                }
                leaves.insert(
                    vec![2, n, 2, id],
                    NodeLeaf::Assignment(Box::new(Assignment {
                        instance_id: id,
                        instance: i.clone(),
                        config: full,
                    })),
                );
            }
            let public::DeploymentSpec::ContainerSpec(spec) = &config.spec;
            if spec.networking.mode != NetworkingMode::Virtual {
                continue;
            }
            let s = config.space_id.0;
            let service = services
                .entry((s, d))
                .or_insert_with(|| (config.name.dns_label(), BTreeSet::new()));
            if i.state == InstanceTarget::Terminate {
                continue;
            }
            let ordinal = i.instance_ordinal;
            if i.state == InstanceTarget::RunServing {
                service.1.insert(ordinal);
                leaves.insert(
                    vec![4, s, d, 3, ordinal.into(), host],
                    NodeLeaf::Serving(ServingNode { node_id: host }),
                );
            }
            let part = topology.parts.entry((host, d)).or_default();
            part.spaces.insert(s);
            let mut placement = topology.network.placement(i);
            topology.network.filter(n, &mut placement);
            leaves.insert(vec![4, s, d, 2, id], NodeLeaf::Placement(placement));
            if let Some(set) = publishers.get_mut(&d) {
                set.insert(host);
                part.prefixes.insert(vec![3, 2, d]);
            }
        }
        if !self.distributor && self.full.keys().ne(required.iter()) {
            return Err("unexpected full version");
        }
        for ((s, d), (name, ordinals)) in services {
            leaves.insert(
                vec![5, s, d],
                NodeLeaf::Dns(DnsService {
                    deployment_id: d,
                    name,
                    ordinals: ordinals.into_iter().collect(),
                }),
            );
        }
        let scope = topology.member(&own, *version, &mut leaves);
        let endpoint = |id| -> Checked<NodeLeaf> {
            let reported = self.nodes[&id].1.reported();
            let address = reported.underlay_address().to_owned_record();
            Ok(NodeLeaf::Peer(Peer {
                node_id: id,
                peer_node: peer(
                    address.map_err(|_| "invalid peer")?,
                    reported.wg_public_key(),
                ),
            }))
        };
        for path in &scope {
            if let [3, 1, _, host] = path.as_slice() {
                leaves.insert(path.clone(), endpoint(*host)?);
            }
        }
        for (d, hosts) in publishers {
            if scope.contains(&vec![3, 2, d]) {
                for host in hosts {
                    leaves.insert(vec![3, 2, d, host], endpoint(host)?);
                }
            }
        }
        for (&id, (version, a)) in &self.attempts {
            let key = hostname_key(&a.hostname.0);
            if scope.contains(&vec![7, key]) {
                leaves.insert(
                    vec![7, key, 2, id],
                    NodeLeaf::Acme(NodeAcmeAttempt {
                        attempt: a.clone(),
                        version: *version,
                    }),
                );
            }
        }
        leaves.retain(|path, _| includes(&scope, path));
        Ok(leaves)
    }
}
