use crate::{
    Error, Result, View, hold, law,
    permissions::{Spaces, SpacesView},
};
use datamodel::{
    entities::core::*,
    laws::Law,
    views::core::{
        NodeAccessPolicyNodesView, NodeAccessPolicyView, NodeAccessSelectorPermissionsView,
        SpaceDomainPolicyView, SpaceDomainSelectorDomainsView,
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

fn common(name: &str, spaces: SpacesView<'_>, laws: Listed) -> Result<()> {
    hold(!name.is_empty(), &law::NAME_NOT_EMPTY)?;
    hold(name.trim() == name, &law::NAME_TRIMMED)?;
    hold(name.chars().count() <= 64, &law::NAME_MAX_LENGTH)?;
    match spaces {
        SpacesView::Listed(values) => {
            exact(values, &law::AUTHZ_SPACE_VALUES_VALUES_NOT_EMPTY, laws)
        }
        SpacesView::All => Ok(()),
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

pub(crate) fn domain(p: &SpaceDomainPolicyView) -> Result<()> {
    let s = p.rule().selector();
    common(
        p.name(),
        s.spaces().into(),
        (
            &law::SPACE_DOMAIN_SELECTOR_SPACES_MAX_256_VALUES,
            &law::SPACE_DOMAIN_SELECTOR_SPACES_SORTED_UNIQUE,
        ),
    )?;
    let patterns = match s.domains() {
        SpaceDomainSelectorDomainsView::ExactDomains(v) => {
            exact(
                v.domains(),
                &law::EXACT_DOMAINS_NOT_EMPTY,
                (
                    &law::EXACT_DOMAINS_MAX_256_VALUES,
                    &law::EXACT_DOMAINS_SORTED_UNIQUE,
                ),
            )?;
            v.domains()
        }
        SpaceDomainSelectorDomainsView::AllDomains(v) => {
            listed(
                v.excluding(),
                (
                    &law::ALL_DOMAINS_MAX_256_VALUES,
                    &law::ALL_DOMAINS_SORTED_UNIQUE,
                ),
            )?;
            v.excluding()
        }
    };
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

/// None for an unrelated rule. A matching denial wins over every allowance.
pub fn run_decision(p: &NodeAccessPolicy, node: &Node, owner: SpaceNumber) -> Option<bool> {
    public_run_decision(p, &node.unredacted, owner)
}
pub(crate) fn public_run_decision(
    p: &NodeAccessPolicy,
    node: &datamodel::partitions::unredacted::Node,
    owner: SpaceNumber,
) -> Option<bool> {
    if !node.worker() {
        return None;
    }
    worker_run_decision(p, node.id, owner)
}

fn worker_run_decision(p: &NodeAccessPolicy, node: u64, owner: SpaceNumber) -> Option<bool> {
    let s = &p.rule.selector;
    let run = NodePermission::RunDeployments;
    if Spaces::from(&s.spaces).include(owner)
        && match &p.nodes {
            NodeAccessPolicyNodes::ExactNodes(v) => v.nodes.contains(&node),
            NodeAccessPolicyNodes::AllNodes(v) => !v.excluding.contains(&node),
        }
        && match &s.permissions {
            NodeAccessSelectorPermissions::ExactNodePermissions(v) => v.permissions.contains(&run),
            NodeAccessSelectorPermissions::AllNodePermissions(v) => !v.excluding.contains(&run),
        }
    {
        Some(p.rule.effect == NodeAccessEffect::Allow)
    } else {
        None
    }
}

fn worker_run_decision_view(
    p: &NodeAccessPolicyView,
    node: u64,
    owner: SpaceNumber,
) -> Option<bool> {
    let s = p.rule().selector();
    let run = NodePermission::RunDeployments;
    if SpacesView::from(s.spaces()).include(owner)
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
    {
        Some(p.rule().effect() == NodeAccessEffect::Allow)
    } else {
        None
    }
}

impl View<'_> {
    pub fn can_run(&self, node: u64, owner: SpaceNumber) -> Result<bool> {
        let member = self.require_view::<Node>(node)?;
        if member.unredacted().capabilities().containers().is_none() {
            return Ok(false);
        }
        let mut allowed = false;
        for id in self.laws().access.node_policy_ids() {
            let policy = self.require_view::<NodeAccessPolicy>(id)?;
            match worker_run_decision_view(&policy, node, owner) {
                Some(false) => return Ok(false),
                Some(true) => allowed = true,
                None => {}
            }
        }
        Ok(allowed)
    }

    pub fn can_publish(&self, owner: SpaceNumber, host: &str) -> Result<bool> {
        let mut allowed = false;
        for id in self.laws().access.domain_policy_ids() {
            let p = self.require_view::<SpaceDomainPolicy>(id)?;
            if matches_domain_view(&p, owner, host) {
                if p.rule().effect() == SpaceDomainEffect::Deny {
                    return Ok(false);
                }
                allowed = true;
            }
        }
        Ok(allowed)
    }

    pub(crate) fn check_placements(&self) -> Result<()> {
        for (node, space, _) in self.laws().deployments.placements() {
            hold(
                self.can_run(node, space)?,
                &law::DEPLOYMENT_AND_SCHEDULING_PLACEMENTS_ALLOWED,
            )?;
        }
        Ok(())
    }
    pub(crate) fn check_domains(&self) -> Result<()> {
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

pub(crate) fn matches_domain(p: &SpaceDomainPolicy, owner: SpaceNumber, host: &Hostname) -> bool {
    let s = &p.rule.selector;
    let matches = |pattern: &DomainPattern| match pattern.0.strip_prefix('*') {
        Some(suffix) => host.0.ends_with(suffix),
        None => host.0 == pattern.0,
    };
    Spaces::from(&s.spaces).include(owner)
        && match &s.domains {
            SpaceDomainSelectorDomains::ExactDomains(v) => v.domains.iter().any(matches),
            SpaceDomainSelectorDomains::AllDomains(v) => !v.excluding.iter().any(matches),
        }
}

pub(crate) fn matches_domain_view(
    p: &SpaceDomainPolicyView,
    owner: SpaceNumber,
    host: &str,
) -> bool {
    let s = p.rule().selector();
    let matches = |pattern: &str| match pattern.strip_prefix('*') {
        Some(suffix) => host.ends_with(suffix),
        None => host == pattern,
    };
    SpacesView::from(s.spaces()).include(owner)
        && match s.domains() {
            SpaceDomainSelectorDomainsView::ExactDomains(v) => v.domains().any(matches),
            SpaceDomainSelectorDomainsView::AllDomains(v) => !v.excluding().any(matches),
        }
}
