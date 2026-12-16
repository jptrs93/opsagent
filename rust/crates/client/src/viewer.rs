//! Volatile state for one viewer. Only the subscription advances the shared
//! view. Receipts can inform a subsequent edit before its update arrives.
use datamodel::{
    codec::Malformed,
    entities::core::{Deployment, Ingress, Instance},
    materialised::BlockMeta,
    operations::EntityType as Type,
    protocols as p,
    wire::{
        self, BlockFrame, CoreStateLeafValue as Core, ReportedStateLeafValue as Reported,
        ViewerMessage,
    },
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
type Path = Vec<u64>;
type Subject = (Type, u64);
type Leaves<T> = BTreeMap<Path, Box<T>>;

#[derive(Debug, Default, PartialEq)]
struct Indexes {
    versions: BTreeMap<Subject, BTreeMap<u32, Path>>,
    deployments: BTreeSet<(u64, u64)>,
    instances: BTreeSet<(u64, u64)>,
    ingresses: BTreeSet<(u64, u64)>,
    vault: BTreeMap<(Option<u64>, Option<u64>, String), Subject>,
}

#[derive(Debug, Default)]
pub struct Viewer {
    pub head: Option<BlockMeta>,
    pub log_size_bytes: u64,
    pub node_access: Option<wire::NodeAccessList>,
    pub backup_status: Option<wire::BackupStatus>,
    pub ingress_diagnostics: Option<wire::IngressDiagnosticList>,
    pub secrets_status: Option<wire::SecretsStatus>,
    core: Leaves<Core>,
    reported: Leaves<Reported>,
    indexes: Indexes,
    receipts: BTreeMap<u64, Vec<wire::CoreStateChange>>,
}

fn subject(path: &[u64], leaf: &Core) -> Option<(Subject, u32)> {
    use Core::*;
    macro_rules! entity {
        ($v:ident, $kind:ident $(, $part:ident)?) => {
            ((Type::$kind, $v.value.$($part.)?id), $v.metadata.authorship.version.0)
        };
    }
    Some(match leaf {
        SystemConfigWrapper(v) => (
            (Type::SystemConfig, v.value.unredacted.id.0.into()),
            v.metadata.authorship.version.0,
        ),
        SpaceWrapper(v) => ((Type::Space, v.value.id.0), v.metadata.authorship.version.0),
        OptionalDeploymentWrapper(v) => {
            let [2, _, 2, id, 2, _] = path else {
                return None;
            };
            ((Type::Deployment, *id), v.metadata.authorship.version.0)
        }
        NodeWrapper(v) => entity!(v, Node, unredacted),
        NetworkPolicyWrapper(v) => entity!(v, NetworkPolicy),
        SpaceDomainPolicyWrapper(v) => entity!(v, SpaceDomainPolicy),
        NodeAccessPolicyWrapper(v) => entity!(v, NodeAccessPolicy),
        AuthzGrantTemplateWrapper(v) => entity!(v, AuthzGrantTemplate),
        AuthzGrantWrapper(v) => entity!(v, AuthzGrant),
        NixStoreGenerationWrapper(v) => entity!(v, NixStoreGeneration),
        AcmeIssuanceAttemptWrapper(v) => entity!(v, AcmeIssuanceAttempt),
        InstanceWrapper(v) => entity!(v, Instance),
        IngressWrapper(v) => entity!(v, Ingress),
        SecretWrapper(v) => entity!(v, Secret, unredacted),
        PlainValueWrapper(v) => entity!(v, PlainValue, unredacted),
        VaultDirectoryWrapper(v) => entity!(v, VaultDirectory, unredacted),
        AssetViewWrapper(v) => (
            (Type::Asset, v.value.asset.unredacted.id),
            v.metadata.authorship.version.0,
        ),
        AssetDirectoryWrapper(v) => entity!(v, AssetDirectory, unredacted),
        UserWrapper(v) => entity!(v, User, unredacted),
        AgentSessionWrapper(v) => entity!(v, AgentSession, unredacted),
        UserSessionWrapper(v) => entity!(v, UserSession, unredacted),
        UserInviteWrapper(v) => entity!(v, UserInvite, unredacted),
        UserRecoveryWrapper(v) => entity!(v, UserRecovery, unredacted),
        NodeInviteWrapper(v) => entity!(v, NodeInvite, unredacted),
        NodeProfileWrapper(v) => entity!(v, NodeProfile, unredacted),
        ServiceAccountWrapper(v) => entity!(v, ServiceAccount),
        AgentSessionInviteWrapper(v) => entity!(v, AgentSessionInvite, unredacted),
        _ => return None,
    })
}

impl Indexes {
    fn latest<'a>(&self, leaves: &'a Leaves<Core>, key: Subject) -> Option<&'a Core> {
        let (_, path) = self.versions.get(&key)?.last_key_value()?;
        Some(&leaves[path])
    }

    // Remove old claims before inserting new ones. A frame can swap two names.
    fn index(&mut self, key: Subject, leaf: &Core, add: bool) {
        let vault = match leaf {
            Core::OptionalDeploymentWrapper(v) => {
                if let Some(d) = &v.value {
                    let entry = (d.unredacted.space_id.0, d.unredacted.id);
                    if add {
                        self.deployments.insert(entry);
                    } else {
                        self.deployments.remove(&entry);
                    }
                }
                return;
            }
            Core::InstanceWrapper(v) => {
                let entry = (v.value.deployment.deployment_id, v.value.id);
                if add {
                    self.instances.insert(entry);
                } else {
                    self.instances.remove(&entry);
                }
                return;
            }
            Core::IngressWrapper(v) => {
                if let Some(d) = v.value.deployment_id() {
                    let entry = (d, v.value.id);
                    if add {
                        self.ingresses.insert(entry);
                    } else {
                        self.ingresses.remove(&entry);
                    }
                }
                return;
            }
            Core::SecretWrapper(v) => (
                v.value.unredacted.space_id.map(|s| s.0),
                v.value.unredacted.directory_id,
                v.value.unredacted.key.0.clone(),
            ),
            Core::PlainValueWrapper(v) => (
                Some(v.value.unredacted.space_id.0),
                v.value.unredacted.directory_id,
                v.value.redacted.key.0.clone(),
            ),
            Core::VaultDirectoryWrapper(v) => (
                Some(v.value.unredacted.space_id.0),
                v.value.unredacted.parent_id,
                v.value.redacted.key.0.clone(),
            ),
            _ => return,
        };
        if add {
            self.vault.insert(vault, key);
        } else {
            self.vault.remove(&vault);
        }
    }

    fn touch(&mut self, leaves: &Leaves<Core>, touched: &mut BTreeSet<Subject>, key: Subject) {
        if touched.insert(key)
            && let Some(previous) = self.latest(leaves, key)
        {
            self.index(key, previous, false);
        }
    }

    fn remove(&mut self, leaves: &mut Leaves<Core>, touched: &mut BTreeSet<Subject>, path: &Path) {
        if let Some(old) = leaves.get(path)
            && let Some((key, version)) = subject(path, old)
        {
            self.touch(leaves, touched, key);
            let held = self.versions.get_mut(&key).unwrap();
            held.remove(&version);
            if held.is_empty() {
                self.versions.remove(&key);
            }
        }
        leaves.remove(path);
    }

    fn apply(&mut self, leaves: &mut Leaves<Core>, changes: Vec<wire::CoreStateChange>) {
        let mut touched = BTreeSet::new();
        for change in changes {
            let path = change.path;
            if let Some(leaf) = change.leaf {
                self.remove(leaves, &mut touched, &path);
                if let Some((key, version)) = subject(&path, &leaf.value) {
                    self.touch(leaves, &mut touched, key);
                    self.versions
                        .entry(key)
                        .or_default()
                        .insert(version, path.clone());
                }
                leaves.insert(path, Box::new(leaf.value));
            } else {
                for previous in paths_under(leaves, &path) {
                    self.remove(leaves, &mut touched, &previous);
                }
            }
        }
        for key in touched {
            if let Some(v) = self.latest(leaves, key) {
                self.index(key, v, true);
            }
        }
    }
}

pub(crate) fn paths_under<T>(leaves: &BTreeMap<Path, T>, prefix: &Path) -> Vec<Path> {
    leaves
        .range::<Path, _>(prefix..)
        .take_while(|(p, _)| p.starts_with(prefix))
        .map(|(p, _)| p.clone())
        .collect()
}

fn validate(frame: &BlockFrame) -> Result<(), Malformed> {
    if frame
        .core
        .iter()
        .flat_map(|f| &f.changes)
        .any(|c| c.removed == c.leaf.is_some())
        || frame
            .reported
            .iter()
            .flat_map(|f| &f.changes)
            .any(|c| c.removed == c.leaf.is_some())
    {
        return Err(Malformed);
    }
    Ok(())
}

impl Viewer {
    /// Reconstruct every query index from the visible leaves alone.
    pub fn rebuild_indexes(&mut self) {
        let mut indexes = Indexes::default();
        for (path, leaf) in &self.core {
            if let Some((key, version)) = subject(path, leaf) {
                indexes
                    .versions
                    .entry(key)
                    .or_default()
                    .insert(version, path.clone());
            }
        }
        for (path, leaf) in &self.core {
            if let Some((key, version)) = subject(path, leaf)
                && indexes.versions[&key].last_key_value().unwrap().0 == &version
            {
                indexes.index(key, leaf, true);
            }
        }
        self.indexes = indexes;
    }

    pub fn snapshot(message: ViewerMessage) -> Result<Self, Malformed> {
        let mut state = Self::default();
        state.apply(message)?;
        Ok(state)
    }

    pub fn apply(&mut self, message: ViewerMessage) -> Result<(), Malformed> {
        if let Some(frame) = message.block {
            self.apply_block(frame)?;
        }
        if let Some(v) = message.node_access {
            self.node_access = Some(v);
        }
        if let Some(v) = message.backup_status {
            self.backup_status = Some(v);
        }
        if let Some(v) = message.ingress_diagnostics {
            self.ingress_diagnostics = Some(v);
        }
        if let Some(v) = message.secrets_status {
            self.secrets_status = Some(v);
        }
        Ok(())
    }

    pub fn apply_block(&mut self, frame: BlockFrame) -> Result<(), Malformed> {
        validate(&frame)?;
        let seq = frame.block.block_seq.0;
        if self.head.as_ref().is_some_and(|h| h.block_seq.0 >= seq) {
            return Err(Malformed);
        }
        if let Some(core) = frame.core {
            // Cluster counts are always present while cluster.view is held.
            if core
                .changes
                .iter()
                .any(|c| c.leaf.is_none() && c.path.starts_with(&[5]))
            {
                self.secrets_status = None;
                self.backup_status = None;
            }
            self.indexes.apply(&mut self.core, core.changes);
        }
        if let Some(reported) = frame.reported {
            for c in reported.changes {
                if let Some(v) = c.leaf {
                    self.reported.insert(c.path, Box::new(v.value));
                } else {
                    for p in paths_under(&self.reported, &c.path) {
                        self.reported.remove(&p);
                    }
                }
            }
        }
        self.head = Some(frame.block);
        self.log_size_bytes = frame.log_size_bytes;
        self.receipts.retain(|n, _| *n > seq);
        Ok(())
    }

    pub fn receipt(&mut self, frame: BlockFrame) -> Result<(), Malformed> {
        let seq = frame.block.block_seq.0;
        if self.head.as_ref().is_some_and(|h| h.block_seq.0 >= seq) {
            return Ok(());
        }
        validate(&frame)?;
        if let Some(core) = frame.core {
            self.receipts.entry(seq).or_default().extend(core.changes);
        }
        Ok(())
    }

    /// Iterate the committed leaves under a path, or the full view for [].
    pub fn core_leaves<'a>(
        &'a self,
        prefix: &'a [u64],
    ) -> impl Iterator<Item = (&'a [u64], &'a Core)> {
        self.core
            .range(prefix.to_vec()..)
            .take_while(move |(path, _)| path.starts_with(prefix))
            .map(|(path, value)| (path.as_slice(), value.as_ref()))
    }

    pub fn reported_leaves<'a>(
        &'a self,
        prefix: &'a [u64],
    ) -> impl Iterator<Item = (&'a [u64], &'a Reported)> {
        self.reported
            .range(prefix.to_vec()..)
            .take_while(move |(path, _)| path.starts_with(prefix))
            .map(|(path, value)| (path.as_slice(), value.as_ref()))
    }

    pub fn core(&self, path: &[u64]) -> Option<&Core> {
        self.core.get(path).map(Box::as_ref)
    }
    pub fn reported(&self, path: &[u64]) -> Option<&Reported> {
        self.reported.get(path).map(Box::as_ref)
    }

    pub fn latest(&self, kind: Type, id: u64) -> Option<&Core> {
        self.indexes.latest(&self.core, (kind, id))
    }
    pub fn version(&self, kind: Type, id: u64, version: u32) -> Option<&Core> {
        self.core(self.indexes.versions.get(&(kind, id))?.get(&version)?)
    }

    /// The latest visible value for preparing another edit, including receipts
    /// ahead of the stream. A deletion removes the previous edit base.
    pub fn edit_base(&self, kind: Type, id: u64) -> Option<(u32, &Core)> {
        self.edit_leaf(kind, id)
            .map(|(version, _, value)| (version, value))
    }

    /// Value pins use the version in the path, which can differ from
    /// the write version when an edit only changes placement.
    pub fn edit_leaf(&self, kind: Type, id: u64) -> Option<(u32, &[u64], &Core)> {
        let key = (kind, id);
        let mut held = BTreeMap::new();
        if let Some(versions) = self.indexes.versions.get(&key) {
            for (&n, path) in versions {
                held.insert(n, (path, &*self.core[path]));
            }
        }
        for changes in self.receipts.values() {
            for c in changes {
                if let Some(v) = &c.leaf {
                    if let Some((k, n)) = subject(&c.path, &v.value)
                        && k == key
                    {
                        held.insert(n, (&c.path, &v.value));
                    }
                } else {
                    held.retain(|_, (p, _)| !p.starts_with(&c.path));
                }
            }
        }
        let (n, (path, value)) = held.pop_last()?;
        if matches!(value,Core::OptionalDeploymentWrapper(d) if d.value.is_none()) {
            return None;
        }
        Some((n, path, value))
    }

    pub fn deployments_in_space(&self, space: u64) -> impl Iterator<Item = &Deployment> {
        self.indexes
            .deployments
            .range((space, 0)..=(space, u64::MAX))
            .map(|&(_, id)| {
                let Core::OptionalDeploymentWrapper(v) = self.latest(Type::Deployment, id).unwrap()
                else {
                    unreachable!()
                };
                v.value.as_ref().unwrap()
            })
    }

    pub fn instances_for_deployment(&self, id: u64) -> impl Iterator<Item = &Instance> {
        self.indexes
            .instances
            .range((id, 0)..=(id, u64::MAX))
            .map(|&(_, i)| {
                let Core::InstanceWrapper(v) = self.latest(Type::Instance, i).unwrap() else {
                    unreachable!()
                };
                &v.value
            })
    }

    pub fn ingresses_for_deployment(&self, id: u64) -> impl Iterator<Item = &Ingress> {
        self.indexes
            .ingresses
            .range((id, 0)..=(id, u64::MAX))
            .map(|&(_, i)| {
                let Core::IngressWrapper(v) = self.latest(Type::Ingress, i).unwrap() else {
                    unreachable!()
                };
                &v.value
            })
    }

    /// No space: a system secret.
    pub fn vault_entry(&self, space: Option<u64>, dir: Option<u64>, name: &str) -> Option<&Core> {
        let key = self.indexes.vault.get(&(space, dir, name.into()))?;
        self.indexes.latest(&self.core, *key)
    }

    pub fn placement_nodes(&self, space: u64) -> impl Iterator<Item = u64> + '_ {
        self.node_access
            .iter()
            .flat_map(|a| &a.items)
            .filter(move |n| n.run_deployment_spaces.iter().any(|s| s.0 == space))
            .map(|n| n.node_id)
    }

    /// Snapshot the visible targets before awaiting replies. Subscription
    /// updates can keep modifying the viewer during the query.
    pub fn metric_targets(&self) -> Vec<p::WorkloadFilter> {
        use datamodel::entities::core::NodeLifecycleStatus::*;
        let mut targets = Vec::new();
        for &(_, id) in &self.indexes.deployments {
            targets.push(p::WorkloadFilter {
                deployment_id: Some(id),
                node_id: None,
                component: None,
                version: None,
                instance_id: None,
                run: None,
            });
        }
        for (&(kind, id), _) in self
            .indexes
            .versions
            .range((Type::Node, 0)..=(Type::Node, u64::MAX))
        {
            let Some(Core::NodeWrapper(node)) = self.latest(kind, id) else {
                unreachable!()
            };
            if matches!(node.value.unredacted.status, MemberActive | MemberDraining) {
                targets.push(p::WorkloadFilter {
                    node_id: Some(id),
                    component: Some(p::NodeComponent::Net),
                    deployment_id: None,
                    version: None,
                    instance_id: None,
                    run: None,
                });
            }
        }
        targets
    }
}

use crate::{Client, Error, Exchange, msg::SubscribeState as State, payload::Empty};

/// A new subscription always starts with an empty view, even on reconnection.
#[derive(Debug)]
pub struct Following {
    pub viewer: Viewer,
    stream: Exchange<State>,
}

impl From<Malformed> for Error {
    fn from(_: Malformed) -> Error {
        Error::Protocol(protocol::Error::Malformed)
    }
}

impl Client {
    /// Each target goes through its own ViewLogs authorization. A user
    /// who can see a deployment may still lack permission to read it.
    pub async fn overview_metrics(
        &self,
        targets: Vec<p::WorkloadFilter>,
    ) -> Result<p::MetricResults, Error> {
        use futures_util::{StreamExt, stream};
        let mut requests = stream::iter(targets)
            .map(|target| {
                self.metrics(p::MetricsQuery {
                    scope: p::MetricsQueryScope::WorkloadFilter(target),
                    mode: p::MetricsQueryMode::Latest(p::MetricsQueryLatest {}),
                    fields: Vec::new(),
                })
            })
            .buffered(8);
        let mut latest = p::MetricResultsLatest::default();
        let mut warnings = Vec::new();
        while let Some(result) = requests.next().await {
            let result = match result {
                Err(Error::Refused(reason))
                    if matches!(
                        reason.reason,
                        p::Reason::Denied | p::Reason::Missing | p::Reason::Unavailable
                    ) =>
                {
                    warnings.push(if reason.detail.is_empty() {
                        format!("Metrics unavailable ({:?})", reason.reason)
                    } else {
                        reason.detail
                    });
                    continue;
                }
                other => other?,
            };
            let p::MetricResultsData::Latest(rows) = result.data else {
                return Err(Error::Protocol(protocol::Error::Malformed));
            };
            latest
                .samples
                .extend(rows.samples.into_iter().filter(|s| !s.terminal));
            latest.volumes.extend(rows.volumes);
            warnings.extend(result.warnings);
        }
        Ok(p::MetricResults {
            data: p::MetricResultsData::Latest(latest),
            warnings,
        })
    }

    pub async fn follow_state(&self) -> Result<Following, Error> {
        let mut stream = self.subscribe_state()?;
        let mut viewer = Viewer::default();
        loop {
            match stream.next().await? {
                State::Sidecars(v) => viewer.apply(Arc::unwrap_or_clone(v))?,
                State::Snapshot(frame) => {
                    viewer.apply_block(Arc::unwrap_or_clone(frame))?;
                    return Ok(Following { viewer, stream });
                }
                State::Refused(e) => return Err(e.into()),
                _ => unreachable!("the opening ends with a snapshot or a refusal"),
            }
        }
    }
}

impl Following {
    /// Apply a complete update before returning control to the consumer.
    /// False indicates that the peer ended the subscription.
    pub async fn advance(&mut self) -> Result<bool, Error> {
        match self.stream.next().await? {
            State::Update(v) => {
                self.viewer.apply(Arc::unwrap_or_clone(v))?;
                Ok(true)
            }
            State::Stopped(_) => Ok(false),
            _ => unreachable!("only updates and a stop can follow the snapshot"),
        }
    }

    pub async fn stop(mut self) -> Result<Viewer, Error> {
        if self.stream.ended {
            return Ok(self.viewer);
        }
        match self.stream.send(State::Stop(Empty {})) {
            Ok(()) | Err(Error::Ended) => {}
            Err(e) => return Err(e),
        }
        while self.advance().await? {}
        Ok(self.viewer)
    }
}
