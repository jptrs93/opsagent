use crate::{
    Error, Result,
    series::*,
    staging::{Staged, Staging},
};
use datamodel::entities::core::*;
use std::collections::{BTreeSet, HashMap};

pub fn node(d: &Deployment) -> u64 {
    let SchedulingPlacement::DedicatedNodesScheduling(p) = &d.scheduling.placement;
    p.nodes[0]
}

pub(crate) fn runtime(d: &Deployment) -> &ContainerRuntime {
    let DeploymentSpecWorkload::ContainerSpec(c) = &d.spec.workload;
    &c.runtime
}

pub(crate) fn certificate(https: &HttpsConfig) -> HttpsConfigCertSource {
    https
        .cert_source
        .clone()
        .unwrap_or(HttpsConfigCertSource::AcmeCertSource(AcmeCertSource {
            challenge: AcmeChallenge::Http01,
        }))
}

pub fn pins(d: &Deployment, mut add: impl FnMut(u32, u64, PositiveU32)) {
    let c = runtime(d);
    for env in c.env_vars.values() {
        use ContainerRuntimeEnvVars::*;
        match env {
            SecretEnv(s) => add(SECRET, s.secret.secret_id, s.secret.version),
            PlainValueEnv(v) => add(
                PLAIN_VALUE,
                v.plain_value.plain_value_id,
                v.plain_value.version,
            ),
            AssetEnv(a) => add(ASSET, a.asset.asset_id, a.asset.version),
            _ => {}
        }
    }
    for m in &c.asset_mounts {
        add(ASSET, m.asset.asset_id, m.asset.version);
    }
    for route in &d.spec.networking.ingress {
        if let IngressConfig::HttpsConfig(h) = &route.config
            && let Some(HttpsConfigCertSource::SecretCertSource(c)) = &h.cert_source
        {
            add(SECRET, c.secret.secret_id, c.secret.version);
        }
    }
}

type NameKey = (SpaceNumber, NonEmptyString);
type Forward = (u64, PortForwardProtocol, Port);
type HttpsPath = (u64, Hostname, String);
type Passthrough = (u64, Hostname, Port);
type Host = (u64, Hostname);
type Placement = (u64, SpaceNumber, u64);
type IngressOwner = (u64, Port, u64);
type Pin = (u64, PositiveU32, u64);
type Reservation = (u64, u64, PositiveU32, u64); // node, deployment, version, instance
type Pending = (u64, u64, u64); // node, deployment, instance

#[derive(Debug, Default, Eq, PartialEq)]
pub struct DeploymentNames {
    pub committed: HashMap<NameKey, u64>,
    staged: Staged<(NameKey, Option<u64>)>,
}

impl DeploymentNames {
    fn stage_mutation(&mut self, d: &Deployment, add: bool) {
        self.staged
            .entries
            .push(((d.space_id, d.name.clone()), add.then_some(d.id)));
    }

    pub fn owner(&self, space: SpaceNumber, name: &NonEmptyString) -> Option<u64> {
        let key = (space, name.clone());
        self.staged.get(&key, || self.committed.get(&key).copied())
    }

    pub(crate) fn check_unique(&self) -> Result<()> {
        self.staged.check_unique(|k| self.committed.contains_key(k))
    }
    fn apply(&mut self) {
        self.staged.apply_map(&mut self.committed);
    }
}

/// Deployment identity, scheduling, and the listeners a placement claims.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct Deployments {
    pub names: DeploymentNames,
    pub volumes: HashMap<u64, u64>,
    pub placements: BTreeSet<Placement>,
    pub forwards: HashMap<Forward, u64>,
    pub ingress: BTreeSet<IngressOwner>,
    pub https: HashMap<HttpsPath, u64>,
    pub passthrough: HashMap<Passthrough, u64>,
    pub certificates: HashMap<Host, HashMap<u64, HttpsConfigCertSource>>,
    pub acme: HashMap<Hostname, HashMap<u64, AcmeChallenge>>,
    pub serving: HashMap<(u64, u32), u64>,
    pub pins: BTreeSet<Pin>,
    pub placed: BTreeSet<Reservation>,
    pub pending: BTreeSet<Pending>,
    pub draining: BTreeSet<(u64, u64)>,
    placed_changes: Staged<(Reservation, bool)>,
    pending_changes: Staged<(Pending, bool)>,
    draining_changes: Staged<((u64, u64), bool)>,
    volume_changes: Staged<(u64, Option<u64>)>,
    placement_changes: Staged<(Placement, bool)>,
    forward_changes: Staged<(Forward, Option<u64>)>,
    ingress_changes: Staged<(IngressOwner, bool)>,
    https_changes: Staged<(HttpsPath, Option<u64>)>,
    passthrough_changes: Staged<(Passthrough, Option<u64>)>,
    certificate_changes: Staged<(Host, u64, Option<HttpsConfigCertSource>)>,
    acme_changes: Staged<(Hostname, u64, Option<AcmeChallenge>)>,
    serving_changes: Staged<((u64, u32), Option<u64>)>,
    pin_changes: Staged<(Pin, bool)>,
}

impl Deployments {
    pub(crate) fn stages(&mut self) -> [&mut dyn Staging; 14] {
        [
            &mut self.names.staged,
            &mut self.volume_changes,
            &mut self.placement_changes,
            &mut self.forward_changes,
            &mut self.ingress_changes,
            &mut self.https_changes,
            &mut self.passthrough_changes,
            &mut self.certificate_changes,
            &mut self.acme_changes,
            &mut self.serving_changes,
            &mut self.pin_changes,
            &mut self.placed_changes,
            &mut self.pending_changes,
            &mut self.draining_changes,
        ]
    }

    pub fn name_taken(&self, d: &Deployment) -> bool {
        self.names
            .owner(d.space_id, &d.name)
            .is_some_and(|owner| owner != d.id)
    }

    pub fn ingress_owners(&self, node: u64, port: Port) -> impl Iterator<Item = u64> + '_ {
        self.ingress_changes
            .range(&self.ingress, (node, port, 0)..=(node, port, u64::MAX))
            .map(|(_, _, id)| id)
    }
    pub fn placements(&self) -> impl Iterator<Item = Placement> + '_ {
        self.placement_changes.range(&self.placements, ..)
    }
    pub(crate) fn deployments_on(&self, node: u64) -> impl Iterator<Item = u64> + '_ {
        self.placement_changes
            .range(
                &self.placements,
                (node, SpaceNumber(0), 0)..=(node, SpaceNumber(u64::MAX), u64::MAX),
            )
            .map(|(_, _, id)| id)
    }
    pub fn pins(&self) -> impl Iterator<Item = Pin> + '_ {
        self.pin_changes.range(&self.pins, ..)
    }
    pub(crate) fn active_instances(&self, deployment: u64) -> impl Iterator<Item = u64> + '_ {
        self.pin_changes
            .range(
                &self.pins,
                (deployment, PositiveU32(1), 0)..=(deployment, PositiveU32(u32::MAX), u64::MAX),
            )
            .map(|(_, _, instance)| instance)
    }
    pub(crate) fn assigned(&self, node: u64) -> impl Iterator<Item = u64> + '_ {
        self.placed_changes
            .range(
                &self.placed,
                (node, 0, PositiveU32(1), 0)..=(node, u64::MAX, PositiveU32(u32::MAX), u64::MAX),
            )
            .map(|(_, _, _, instance)| instance)
    }
    pub(crate) fn reservations(&self, node: u64) -> impl Iterator<Item = (u64, PositiveU32)> + '_ {
        self.placed_changes
            .range(
                &self.placed,
                (node, 0, PositiveU32(1), 0)..=(node, u64::MAX, PositiveU32(u32::MAX), u64::MAX),
            )
            .map(|(_, deployment, version, _)| (deployment, version))
    }
    pub(crate) fn pending_on(&self, node: u64) -> impl Iterator<Item = u64> + '_ {
        self.pending_changes
            .range(&self.pending, (node, 0, 0)..=(node, u64::MAX, u64::MAX))
            .map(|(_, deployment, _)| deployment)
    }
    pub(crate) fn draining(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.draining_changes.range(&self.draining, ..)
    }
    pub fn forward_owner(&self, key: &Forward) -> Option<u64> {
        self.forward_changes
            .get(key, || self.forwards.get(key).copied())
    }
    pub fn passthrough_owner(&self, key: &Passthrough) -> Option<u64> {
        self.passthrough_changes
            .get(key, || self.passthrough.get(key).copied())
    }
    pub fn has_certificate(&self, key: &Host) -> bool {
        self.certificate_changes
            .sources(&self.certificates, key)
            .next()
            .is_some()
    }

    pub(crate) fn stage_mutation(&mut self, v: &crate::Entity, add: bool) {
        match v {
            crate::Entity::Deployment(d) => self.stage_deployment(d, add),
            crate::Entity::Instance(i) => self.stage_instance(i, add),
            _ => {}
        }
    }

    fn stage_deployment(&mut self, d: &Deployment, add: bool) {
        let n = node(d);
        let id = d.id;
        let owner = add.then_some(id);
        self.names.stage_mutation(d, add);
        self.volume_changes
            .entries
            .push((d.volume_id.unwrap_or(id), owner));
        self.placement_changes
            .entries
            .push(((n, d.space_id, id), add));
        for f in &d.spec.networking.port_forwarding {
            self.forward_changes
                .entries
                .push(((n, f.protocol, f.host_port), owner));
        }
        for route in &d.spec.networking.ingress {
            let host = &route.hostname;
            match &route.config {
                IngressConfig::TlsPassthroughConfig(t) => {
                    let port = t.host_port.unwrap_or(Port(443));
                    self.passthrough_changes
                        .entries
                        .push(((n, host.clone(), port), owner));
                    self.ingress_changes.entries.push(((n, port, id), add));
                }
                IngressConfig::HttpsConfig(h) => {
                    self.https_changes
                        .entries
                        .push(((n, host.clone(), h.path_prefix.clone()), owner));
                    for p in [Port(443), Port(80)] {
                        self.ingress_changes.entries.push(((n, p, id), add));
                    }
                    let cert = certificate(h);
                    if let HttpsConfigCertSource::AcmeCertSource(a) = &cert {
                        self.acme_changes.entries.push((
                            host.clone(),
                            id,
                            add.then_some(a.challenge),
                        ));
                    }
                    self.certificate_changes.entries.push((
                        (n, host.clone()),
                        id,
                        add.then_some(cert),
                    ));
                }
            }
        }
    }
    fn stage_instance(&mut self, i: &Instance, add: bool) {
        let d = &i.deployment;
        if i.state == InstanceTarget::RunServing {
            self.serving_changes
                .entries
                .push(((d.deployment_id, i.instance_ordinal), add.then_some(i.id)));
        }
        if i.state == InstanceTarget::RunDraining {
            self.draining_changes
                .entries
                .push(((d.deployment_id, i.id), add));
        }
        if i.state != InstanceTarget::Finalized {
            if i.state == InstanceTarget::Pending {
                self.pending_changes
                    .entries
                    .push(((i.node_id, d.deployment_id, i.id), add));
            } else {
                self.placed_changes
                    .entries
                    .push(((i.node_id, d.deployment_id, d.version, i.id), add));
            }
            self.pin_changes
                .entries
                .push(((d.deployment_id, d.version, i.id), add));
        }
    }

    pub(crate) fn check_volumes(&self) -> Result<()> {
        self.volume_changes
            .check_unique(|k| self.volumes.contains_key(k))
    }
    pub(crate) fn check_forwards(&self) -> Result<()> {
        self.forward_changes
            .check_unique(|k| self.forwards.contains_key(k))
    }
    pub(crate) fn check_routes(&self) -> Result<()> {
        self.https_changes
            .check_unique(|k| self.https.contains_key(k))?;
        self.passthrough_changes
            .check_unique(|k| self.passthrough.contains_key(k))
    }
    pub(crate) fn check_serving_ordinals(&self) -> Result<()> {
        self.serving_changes
            .check_unique(|k| self.serving.contains_key(k))
    }
    pub(crate) fn check_certificates(&self) -> Result<()> {
        self.certificate_changes.check_sources(&self.certificates)?;
        self.acme_changes.check_sources(&self.acme)
    }
    pub(crate) fn apply(&mut self) {
        self.names.apply();
        self.volume_changes.apply_map(&mut self.volumes);
        self.forward_changes.apply_map(&mut self.forwards);
        self.https_changes.apply_map(&mut self.https);
        self.passthrough_changes.apply_map(&mut self.passthrough);
        self.serving_changes.apply_map(&mut self.serving);
        self.placement_changes.apply_set(&mut self.placements);
        self.ingress_changes.apply_set(&mut self.ingress);
        self.pin_changes.apply_set(&mut self.pins);
        self.placed_changes.apply_set(&mut self.placed);
        self.pending_changes.apply_set(&mut self.pending);
        self.draining_changes.apply_set(&mut self.draining);
        self.certificate_changes
            .apply_sources(&mut self.certificates);
        self.acme_changes.apply_sources(&mut self.acme);
    }
}

// Routes with the same hostname share the certificate configuration.
// All paths of each owner must agree, including paths in the same mutation.
impl<K: Eq + std::hash::Hash, V: Eq> Staged<(K, u64, Option<V>)> {
    fn sources<'a>(
        &'a self,
        committed: &'a HashMap<K, HashMap<u64, V>>,
        key: &'a K,
    ) -> impl Iterator<Item = &'a V> {
        // Walk backwards until each owner's most recent release.
        let mut released = std::collections::HashSet::new();
        let staged = self
            .entries
            .iter()
            .rev()
            .filter(move |(k, _, _)| k == key)
            .map(|(_, id, value)| (*id, value.as_ref()));
        let stored = committed
            .get(key)
            .into_iter()
            .flatten()
            .map(|(&id, value)| (id, Some(value)));
        staged
            .chain(stored)
            .filter_map(move |(id, value)| match value {
                None => {
                    released.insert(id);
                    None
                }
                Some(_) if released.contains(&id) => None,
                Some(v) => Some(v),
            })
    }

    fn check_sources(&self, committed: &HashMap<K, HashMap<u64, V>>) -> Result<()> {
        let mut checked = std::collections::HashSet::new();
        for (key, _, value) in self.operation() {
            if let Some(new) = value
                && checked.insert(key)
                && self.sources(committed, key).any(|v| v != new)
            {
                return Err(Error::Invalid(
                    "inconsistent certificate source or ACME method",
                ));
            }
        }
        Ok(())
    }
    fn apply_sources(&mut self, committed: &mut HashMap<K, HashMap<u64, V>>) {
        for (key, id, value) in self.entries.drain(..) {
            if let Some(v) = value {
                committed.entry(key).or_default().insert(id, v);
            } else if let Some(owners) = committed.get_mut(&key) {
                owners.remove(&id);
                if owners.is_empty() {
                    committed.remove(&key);
                }
            }
        }
    }
}
