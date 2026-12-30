use crate::{Error, Result, View, hold, law, permissions::Spaces};
use datamodel::{
    entities::core::*,
    laws::Law,
    views::{
        core::{
            DomainAllocationView, NetworkPolicyPeerTargetView, NetworkPolicyPeerView,
            NetworkPolicyView, NodeAccessPolicyNodesView, NodeAccessPolicyView,
            NodeAccessSelectorPermissionsView,
        },
        unredacted as visible,
    },
};

/// The laws of a list of a selector: at most 256 values, in ascending order.
type Listed = (&'static Law, &'static Law);

fn listed<T: Ord>(values: impl Iterator<Item = T> + Clone, (max, sorted): Listed) -> Result<()> {
    hold(values.clone().count() <= 256, max)?;
    hold(
        values
            .clone()
            .zip(values.skip(1))
            .all(|(first, second)| first < second),
        sorted,
    )
}

fn exact<T: Ord>(
    values: impl Iterator<Item = T> + Clone,
    not_empty: &'static Law,
    laws: Listed,
) -> Result<()> {
    hold(values.clone().next().is_some(), not_empty)?;
    listed(values, laws)
}

fn common(name: &str, spaces: Spaces<'_>, laws: Listed) -> Result<()> {
    hold(!name.is_empty(), &law::NAME_NOT_EMPTY)?;
    hold(name.trim() == name, &law::NAME_TRIMMED)?;
    hold(name.chars().count() <= 64, &law::NAME_MAX_LENGTH)?;
    match spaces {
        Spaces::Listed(values) => exact(values, &law::AUTHZ_SPACE_VALUES_VALUES_NOT_EMPTY, laws),
        Spaces::All => Ok(()),
    }
}

pub(crate) fn node(p: &NodeAccessPolicyView, before: Option<&NodeAccessPolicyView>) -> Result<()> {
    if let Some(old) = before {
        hold(
            old.builtin() == p.builtin(),
            &law::NODE_ACCESS_POLICY_FIXED_AFTER_CREATION,
        )?;
        hold(
            old.builtin() == NodeAccessBuiltin::None
                || (old.name() == p.name() && old.nodes() == p.nodes() && old.rule() == p.rule()),
            &law::NODE_ACCESS_POLICY_BUILTIN_READ_ONLY,
        )?;
    }
    let s = p.rule().selector();
    common(
        p.name(),
        s.spaces().into(),
        (
            &law::NODE_ACCESS_SELECTOR_SPACES_MAX_256_VALUES,
            &law::NODE_ACCESS_SELECTOR_SPACES_SORTED_UNIQUE,
        ),
    )?;
    match p.nodes() {
        NodeAccessPolicyNodesView::ExactNodes(v) => exact(
            v.nodes(),
            &law::EXACT_NODES_NOT_EMPTY,
            (
                &law::EXACT_NODES_MAX_256_VALUES,
                &law::EXACT_NODES_SORTED_UNIQUE,
            ),
        )?,
        NodeAccessPolicyNodesView::AllNodes(v) => listed(
            v.excluding(),
            (
                &law::ALL_NODES_MAX_256_VALUES,
                &law::ALL_NODES_SORTED_UNIQUE,
            ),
        )?,
    }
    // A list of permissions has no law of its size: one past 256 repeats a value.
    match s.permissions() {
        NodeAccessSelectorPermissionsView::ExactNodePermissions(v) => exact(
            v.permissions(),
            &law::EXACT_NODE_PERMISSIONS_NOT_EMPTY,
            (
                &law::EXACT_NODE_PERMISSIONS_SORTED_UNIQUE,
                &law::EXACT_NODE_PERMISSIONS_SORTED_UNIQUE,
            ),
        ),
        NodeAccessSelectorPermissionsView::AllNodePermissions(v) => listed(
            v.excluding(),
            (
                &law::ALL_NODE_PERMISSIONS_SORTED_UNIQUE,
                &law::ALL_NODE_PERMISSIONS_SORTED_UNIQUE,
            ),
        ),
    }
}

pub(crate) fn domain(
    p: &DomainAllocationView,
    before: Option<&DomainAllocationView>,
) -> Result<()> {
    hold(
        before.is_none_or(|b| p.space_id() == b.space_id()),
        &law::DOMAIN_ALLOCATION_FIXED_SPACE,
    )?;
    hold(
        p.domains().next().is_some(),
        &law::DOMAIN_ALLOCATION_NONEMPTY,
    )?;
    let patterns = p.domains();
    hold(
        patterns.clone().is_sorted_by(|a, b| a < b),
        &law::DOMAIN_ALLOCATION_PATTERNS,
    )?;
    for pattern in patterns {
        let host = pattern.strip_prefix("*.").unwrap_or(pattern);
        hold(
            host.len() <= 253 && canonical(host),
            &law::DOMAIN_PATTERN_HOSTNAME_OR_WILDCARD,
        )?;
    }
    Ok(())
}

pub(crate) fn hostname(host: &str) -> Result<()> {
    hold(!host.is_empty(), &law::HOSTNAME_NOT_EMPTY)?;
    hold(host.len() <= 253, &law::HOSTNAME_MAX_LENGTH)?;
    hold(canonical(host), &law::HOSTNAME_CANONICAL)
}

fn canonical(host: &str) -> bool {
    host.split('.').all(|label| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

pub(crate) fn network_peers(
    policy: &NetworkPolicyView,
    deployment_space: impl Fn(u64) -> Result<SpaceNumber>,
) -> Result<()> {
    let space = |peer: NetworkPolicyPeerView<&[u8]>| match peer.target() {
        NetworkPolicyPeerTargetView::SpacePeer(s) => Ok(s.space_id()),
        NetworkPolicyPeerTargetView::DeploymentPeer(d) => deployment_space(d.deployment_id()),
    };
    let owner = policy.space_id();
    hold(
        space(policy.destination())? == owner,
        &law::NETWORK_POLICY_LOCAL_DESTINATION,
    )?;
    let source = match space(policy.source()) {
        Ok(space) => space,
        Err(Error::Missing { .. }) => return Ok(()),
        Err(e) => return Err(e),
    };
    hold(
        source != owner,
        &law::NETWORK_POLICY_PEERS_IN_DIFFERENT_SPACES,
    )
}

/// At least one policy must allow the action. A matching denial is final.
fn allowed<P>(
    policies: impl Iterator<Item = Result<P>>,
    decision: impl Fn(P) -> Option<bool>,
) -> Result<bool> {
    let mut allowed = false;
    for policy in policies {
        match decision(policy?) {
            Some(false) => return Ok(false),
            Some(true) => allowed = true,
            None => {}
        }
    }
    Ok(allowed)
}

/// Whether a node can run deployments in the given space.
pub fn can_run<B: AsRef<[u8]>>(
    node: &visible::NodeView<&[u8]>,
    owner: SpaceNumber,
    policies: impl Iterator<Item = Result<NodeAccessPolicyView<B>>>,
) -> Result<bool> {
    permits(node, owner, NodePermission::RunDeployments, policies)
}

fn permits<B: AsRef<[u8]>>(
    node: &visible::NodeView<&[u8]>,
    owner: SpaceNumber,
    permission: NodePermission,
    policies: impl Iterator<Item = Result<NodeAccessPolicyView<B>>>,
) -> Result<bool> {
    if !node.worker() {
        return Ok(false);
    }
    let id = node.id();
    allowed(policies, |p| {
        let p = p.as_ref();
        (!p.disabled() && matches_node(&p, id, owner, permission))
            .then(|| p.rule().effect() == NodeAccessEffect::Allow)
    })
}

fn matches_node(
    p: &NodeAccessPolicyView<&[u8]>,
    node: u64,
    owner: SpaceNumber,
    run: NodePermission,
) -> bool {
    let s = p.rule().selector();
    Spaces::from(s.spaces()).include(owner)
        && match p.nodes() {
            NodeAccessPolicyNodesView::ExactNodes(v) => v.nodes().contains(&node),
            NodeAccessPolicyNodesView::AllNodes(v) => !v.excluding().contains(&node),
        }
        && match s.permissions() {
            NodeAccessSelectorPermissionsView::ExactNodePermissions(v) => {
                v.permissions().contains(&run)
            }
            NodeAccessSelectorPermissionsView::AllNodePermissions(v) => {
                !v.excluding().contains(&run)
            }
        }
}

pub(crate) fn privileged(i: &datamodel::views::core::IngressView<&[u8]>) -> bool {
    matches!(i.config(), datamodel::views::core::IngressConfigView::TlsPassthroughConfig(t)
        if t.host_port().is_some_and(|p| p.0 < 1024 && p.0 != 443))
}

pub(crate) fn can_host<B: AsRef<[u8]>, I: Iterator<Item = Result<NodeAccessPolicyView<B>>>>(
    node: &visible::NodeView<&[u8]>,
    d: &visible::DeploymentView<&[u8]>,
    privileged_listener: bool,
    policies: impl Fn() -> I,
) -> Result<bool> {
    use NodePermission::*;
    let spec = d.spec().as_container();
    let net = spec.networking();
    let privileged = privileged_listener || net.port_forwarding().any(|p| p.host_port().0 < 1024);
    for (required, capability) in [
        (true, RunDeployments),
        (spec.uses_host_mounts(), UseHostMounts),
        (net.mode() == NetworkingMode::Host, UseHostNetwork),
        (privileged, UsePrivilegedPorts),
    ] {
        if required && !permits(node, d.space_id(), capability, policies())? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn can_publish<B: AsRef<[u8]>>(
    owner: SpaceNumber,
    host: &str,
    allocations: impl Iterator<Item = Result<DomainAllocationView<B>>>,
) -> Result<bool> {
    for a in allocations {
        let a = a?;
        let a = a.as_ref();
        if a.space_id() == owner
            && a.domains().any(|pattern| match pattern.strip_prefix('*') {
                Some(suffix) => host.ends_with(suffix),
                None => host == pattern,
            })
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Exact matches and every possible enclosing wildcard must agree on the owner.
pub(crate) fn exclusive<B: AsRef<[u8]>>(
    allocations: impl Iterator<Item = Result<DomainAllocationView<B>>>,
) -> Result<()> {
    let mut owners = std::collections::BTreeMap::new();
    for a in allocations {
        let a = a?;
        let a = a.as_ref();
        for pattern in a.domains() {
            hold(
                owners
                    .insert(pattern.to_owned(), a.space_id())
                    .is_none_or(|space| space == a.space_id()),
                &law::DOMAIN_ALLOCATION_EXCLUSIVE,
            )?;
        }
    }
    for (pattern, owner) in &owners {
        for (dot, _) in pattern.match_indices('.') {
            let wildcard = format!("*{}", &pattern[dot..]);
            hold(
                owners.get(&wildcard).is_none_or(|other| other == owner),
                &law::DOMAIN_ALLOCATION_EXCLUSIVE,
            )?;
        }
    }
    Ok(())
}

impl View<'_> {
    pub fn can_run(&self, node: u64, owner: SpaceNumber) -> Result<bool> {
        let member = self.require_view::<Node>(node)?;
        self.can_run_on(&member.unredacted(), owner)
    }

    pub(crate) fn can_run_on(
        &self,
        node: &visible::NodeView<&[u8]>,
        owner: SpaceNumber,
    ) -> Result<bool> {
        let policies = self
            .laws()
            .access
            .node_policy_ids()
            .map(|id| self.require_view::<NodeAccessPolicy>(id));
        can_run(node, owner, policies)
    }

    // Dedicated deployments reserve their ports through the deployment
    // index. Dynamic ports follow the live instance and its pinned version.
    pub(crate) fn dynamic_ports_available(
        &self,
        node: u64,
        except: Option<u64>,
        ports: &std::collections::BTreeSet<(PortForwardProtocol, Port)>,
    ) -> Result<bool> {
        if ports.is_empty() {
            return Ok(true);
        }
        for (other, version) in self.laws().deployments.reservations(node) {
            if Some(other) == except {
                continue;
            }
            let pin = self.pinned_view::<Deployment>(other, version.0)?;
            let d = pin.unredacted();
            if crate::deployments::node(&d).is_none()
                && d.spec()
                    .as_container()
                    .networking()
                    .port_forwarding()
                    .any(|f| ports.contains(&(f.protocol(), f.host_port())))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn listener_available(
        &self,
        node: u64,
        d: &visible::DeploymentView<&[u8]>,
    ) -> Result<bool> {
        let network = d.spec().as_container().networking();
        let forwards = network
            .port_forwarding()
            .map(|f| (f.protocol(), f.host_port()))
            .collect::<std::collections::BTreeSet<_>>();
        if forwards.iter().any(|&(proto, port)| {
            self.laws()
                .deployments
                .forward_owner(&(node, proto, port))
                .is_some_and(|owner| owner != d.id())
        }) {
            return Ok(false);
        }
        if !forwards.is_empty() {
            if crate::validation::control_node(self, node)
                && let Some(config) = self.latest_view::<SystemConfig>(1)?
                && let Some(listeners) = crate::validation::stored_listeners(&config)
                && listeners
                    .iter()
                    .any(|l| forwards.contains(&(PortForwardProtocol::Tcp, l.port())))
            {
                return Ok(false);
            }
            if !self.dynamic_ports_available(node, Some(d.id()), &forwards)? {
                return Ok(false);
            }
            for id in self
                .laws()
                .ingresses_on(node)
                .chain(self.laws().ingresses_for(d.id()))
            {
                if self
                    .require_view::<Ingress>(id)?
                    .as_ref()
                    .host_ports()
                    .any(|p| forwards.contains(&(PortForwardProtocol::Tcp, p)))
                {
                    return Ok(false);
                }
            }
        }
        for id in self.laws().ingresses_for(d.id()) {
            let i = self.require_view::<Ingress>(id)?;
            match crate::validation::ingress::listener(self, &i, node) {
                Ok(()) => {}
                Err(Error::Law(_)) => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }

    pub(crate) fn listener_nodes(&self, d: &visible::DeploymentView<&[u8]>) -> Result<Vec<u64>> {
        if let Some(node) = crate::deployments::node(d) {
            return Ok(vec![node]);
        }
        let mut nodes = Vec::new();
        for id in self.laws().deployments.active_instances(d.id()) {
            let i = self.require_view::<Instance>(id)?;
            if i.state() == InstanceTarget::RunServing {
                nodes.push(i.node_id());
            }
        }
        Ok(nodes)
    }

    pub(crate) fn can_host(&self, node: u64, d: &visible::DeploymentView<&[u8]>) -> Result<bool> {
        let mut privileged_listener = false;
        for id in self.laws().ingresses_for(d.id()) {
            if privileged(&self.require_view::<Ingress>(id)?.as_ref()) {
                privileged_listener = true;
                break;
            }
        }
        let member = self.require_view::<Node>(node)?;
        can_host(&member.unredacted(), d, privileged_listener, || {
            self.laws()
                .access
                .node_policy_ids()
                .map(|id| self.require_view::<NodeAccessPolicy>(id))
        })
    }

    pub fn can_publish(&self, owner: SpaceNumber, host: &str) -> Result<bool> {
        let policies = self
            .laws()
            .access
            .domain_policy_ids()
            .map(|id| self.require_view::<DomainAllocation>(id));
        can_publish(owner, host, policies)
    }

    pub(crate) fn check_placements(&self) -> Result<()> {
        for (node, _, id) in self.laws().deployments.placements() {
            hold(
                self.can_host(node, &self.require_view::<Deployment>(id)?.unredacted())?,
                &law::DEPLOYMENT_AND_SCHEDULING_PLACEMENTS_ALLOWED,
            )?;
        }
        for (id, version, instance) in self.laws().deployments.pins() {
            let i = self.require_view::<Instance>(instance)?;
            if crate::resources::wants_running(i.state()) {
                let d = self.pinned_view::<Deployment>(id, version.0)?;
                hold(
                    self.can_host(i.node_id(), &d.unredacted())?,
                    &law::DEPLOYMENT_AND_SCHEDULING_PLACEMENTS_ALLOWED,
                )?;
            }
        }
        Ok(())
    }
    pub(crate) fn check_domains(&self) -> Result<()> {
        exclusive(
            self.laws()
                .access
                .domain_policy_ids()
                .map(|id| self.require_view::<DomainAllocation>(id)),
        )?;
        for id in self.laws().names.ingress_ids() {
            let i = self.require_view::<Ingress>(id)?;
            let d = self.require_view::<Deployment>(
                i.as_ref()
                    .deployment_id()
                    .ok_or(Error::Law(&law::HTTPS_CONFIG_ROUTES_REQUIRED))?,
            )?;
            hold(
                self.can_publish(d.unredacted().space_id(), i.hostname())?,
                &law::DEPLOYMENT_AND_SCHEDULING_PUBLISHED_HOSTNAMES_ALLOWED,
            )?;
        }
        Ok(())
    }
    pub(crate) fn pins(&self) -> std::collections::BTreeSet<(u64, PositiveU32)> {
        self.laws()
            .deployments
            .pins()
            .map(|(id, v, _)| (id, v))
            .collect()
    }
}
