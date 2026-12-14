use crate::{Error, Result, View};
use datamodel::entities::core::*;
fn selector<T: Ord>(exact: &Option<Vec<T>>, excluding: &Option<Vec<T>>) -> Result<()> {
    let values = match (exact, excluding) {
        (Some(v), None) if !v.is_empty() => v,
        (None, Some(v)) => v,
        _ => return Err(Error::Invalid("expected one selector alternative")),
    };
    if values.len() > 256 || !values.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(Error::Invalid("invalid policy selector order or size"));
    }
    Ok(())
}

fn common(name: &Name, s: &AuthzSpaceSelector) -> Result<()> {
    if name.0.trim() != name.0 || name.0.is_empty() || name.0.len() > 64 {
        return Err(Error::Invalid("invalid policy name"));
    }
    selector(&s.exact_spaces, &s.all_spaces_excluding)
}

pub(crate) fn node(p: &NodeAccessPolicy) -> Result<()> {
    let s = &p.rule.selector;
    common(&p.name, &s.spaces)?;
    selector(&p.nodes.exact_nodes, &p.nodes.all_nodes_excluding)?;
    selector(
        &s.permissions.exact_permissions,
        &s.permissions.all_permissions_excluding,
    )
}

pub(crate) fn domain(p: &SpaceDomainPolicy) -> Result<()> {
    let s = &p.rule.selector;
    common(&p.name, &s.spaces)?;
    selector(&s.domains.exact_domains, &s.domains.all_domains_excluding)?;
    for pattern in s
        .domains
        .exact_domains
        .iter()
        .chain(&s.domains.all_domains_excluding)
        .flatten()
    {
        hostname(pattern.0.strip_prefix("*.").unwrap_or(&pattern.0))?;
    }
    Ok(())
}

fn hostname(host: &str) -> Result<()> {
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

fn selects<T>(
    exact: &Option<Vec<T>>,
    excluding: &Option<Vec<T>>,
    matches: impl Fn(&T) -> bool,
) -> bool {
    match exact {
        Some(v) => v.iter().any(matches),
        None => !excluding.as_ref().unwrap().iter().any(matches),
    }
}

fn space(s: &AuthzSpaceSelector, id: SpaceNumber) -> bool {
    selects(&s.exact_spaces, &s.all_spaces_excluding, |v| *v == id)
}

/// None for an unrelated rule. A matching denial wins over every allowance.
pub fn run_decision(p: &NodeAccessPolicy, node: u64, owner: SpaceNumber) -> Option<bool> {
    let s = &p.rule.selector;
    if space(&s.spaces, owner)
        && selects(&p.nodes.exact_nodes, &p.nodes.all_nodes_excluding, |n| {
            *n == node
        })
        && selects(
            &s.permissions.exact_permissions,
            &s.permissions.all_permissions_excluding,
            |v| *v == NodePermission::RunDeployments,
        )
    {
        Some(matches!(
            p.rule.effect,
            NodeAccessRuleEffect::NodeAccessAllow(_)
        ))
    } else {
        None
    }
}

impl View<'_> {
    pub fn can_run(&self, node: u64, owner: SpaceNumber) -> Result<bool> {
        let mut allowed = false;
        for id in self.laws().access.node_policy_ids() {
            let policy = self.require::<NodeAccessPolicy>(id)?;
            match run_decision(&policy, node, owner) {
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
            let s = &p.rule.selector;
            if space(&s.spaces, owner)
                && selects(
                    &s.domains.exact_domains,
                    &s.domains.all_domains_excluding,
                    |pattern| match pattern.0.strip_prefix('*') {
                        Some(suffix) => host.0.ends_with(suffix),
                        None => host.0 == pattern.0,
                    },
                )
            {
                if matches!(p.rule.effect, SpaceDomainRuleEffect::SpaceDomainDeny(_)) {
                    return Ok(false);
                }
                allowed = true;
            }
        }
        Ok(allowed)
    }

    pub(crate) fn check_hosts(&self, d: &Deployment) -> Result<()> {
        for route in &d.spec.networking.ingress {
            hostname(&route.hostname.0)?;
            if !self.can_publish(d.space_id, &route.hostname)? {
                return Err(Error::Invalid("domain policy denies ingress hostname"));
            }
        }
        Ok(())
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
        for (_, _, id) in self.laws().deployments.placements() {
            self.check_hosts(&self.require::<Deployment>(id)?)?;
        }
        for (id, version) in self.pins() {
            self.check_hosts(&self.pinned::<Deployment>(id, version.0)?)?;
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
