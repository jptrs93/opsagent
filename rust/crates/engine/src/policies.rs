use crate::{Error, Result, View, permissions::Spaces};
use datamodel::entities::core::*;

fn listed<T: Ord>(values: &[T]) -> Result<()> {
    if values.len() > 256 || !values.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(Error::Invalid("invalid policy selector order or size"));
    }
    Ok(())
}

fn exact<T: Ord>(values: &[T]) -> Result<()> {
    if values.is_empty() {
        return Err(Error::Invalid("expected at least one value"));
    }
    listed(values)
}

fn common(name: &Name, spaces: Spaces<'_>) -> Result<()> {
    if name.0.trim() != name.0 || name.0.is_empty() || name.0.chars().count() > 64 {
        return Err(Error::Invalid("invalid policy name"));
    }
    match spaces {
        Spaces::Listed(values) => exact(values),
        Spaces::All => Ok(()),
    }
}

pub(crate) fn node(p: &NodeAccessPolicy, before: Option<&NodeAccessPolicy>) -> Result<()> {
    if let Some(old) = before
        && (old.builtin != p.builtin
            || old.builtin != NodeAccessBuiltin::None
                && (old.name != p.name || old.nodes != p.nodes || old.rule != p.rule))
    {
        return Err(Error::Invalid("built-in node access policy is fixed"));
    }
    let s = &p.rule.selector;
    common(&p.name, (&s.spaces).into())?;
    match &p.nodes {
        NodeAccessPolicyNodes::ExactNodes(v) => exact(&v.nodes)?,
        NodeAccessPolicyNodes::AllNodes(v) => listed(&v.excluding)?,
    }
    match &s.permissions {
        NodeAccessSelectorPermissions::ExactNodePermissions(v) => exact(&v.permissions),
        NodeAccessSelectorPermissions::AllNodePermissions(v) => listed(&v.excluding),
    }
}

pub(crate) fn domain(p: &SpaceDomainPolicy) -> Result<()> {
    let s = &p.rule.selector;
    common(&p.name, (&s.spaces).into())?;
    let patterns = match &s.domains {
        SpaceDomainSelectorDomains::ExactDomains(v) => {
            exact(&v.domains)?;
            &v.domains
        }
        SpaceDomainSelectorDomains::AllDomains(v) => {
            listed(&v.excluding)?;
            &v.excluding
        }
    };
    for pattern in patterns {
        hostname(pattern.0.strip_prefix("*.").unwrap_or(&pattern.0))?;
    }
    Ok(())
}

pub(crate) fn hostname(host: &str) -> Result<()> {
    if host.len() > 253
        || !host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
    {
        return Err(Error::Invalid("invalid hostname"));
    }
    Ok(())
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
    if !node.operator.worker {
        return None;
    }
    let s = &p.rule.selector;
    let run = NodePermission::RunDeployments;
    if Spaces::from(&s.spaces).include(owner)
        && match &p.nodes {
            NodeAccessPolicyNodes::ExactNodes(v) => v.nodes.contains(&node.id),
            NodeAccessPolicyNodes::AllNodes(v) => !v.excluding.contains(&node.id),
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

impl View<'_> {
    pub fn can_run(&self, node: u64, owner: SpaceNumber) -> Result<bool> {
        let node = self.require::<Node>(node)?;
        let mut allowed = false;
        for id in self.laws().access.node_policy_ids() {
            let policy = self.require::<NodeAccessPolicy>(id)?;
            match run_decision(&policy, &node, owner) {
                Some(false) => return Ok(false),
                Some(true) => allowed = true,
                None => {}
            }
        }
        Ok(allowed)
    }

    pub fn can_publish(&self, owner: SpaceNumber, host: &Hostname) -> Result<bool> {
        let mut allowed = false;
        for id in self.laws().access.domain_policy_ids() {
            let p = self.require::<SpaceDomainPolicy>(id)?;
            if matches_domain(&p, owner, host) {
                if p.rule.effect == SpaceDomainEffect::Deny {
                    return Ok(false);
                }
                allowed = true;
            }
        }
        Ok(allowed)
    }

    pub(crate) fn check_placements(&self) -> Result<()> {
        for (node, space, _) in self.laws().deployments.placements() {
            if !self.can_run(node, space)? {
                return Err(Error::Invalid("node policy denies existing placement"));
            }
        }
        Ok(())
    }
    pub(crate) fn check_domains(&self) -> Result<()> {
        for id in self.laws().names.ingress_ids() {
            let i = self.require::<Ingress>(id)?;
            let d = self.require::<Deployment>(
                i.deployment_id()
                    .ok_or(Error::Invalid("missing ingress target"))?,
            )?;
            if !self.can_publish(d.unredacted.space_id, &i.hostname)? {
                return Err(Error::Invalid("domain policy denies ingress hostname"));
            }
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
