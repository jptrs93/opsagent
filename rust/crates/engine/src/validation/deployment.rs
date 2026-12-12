//! Deployment laws from datamodel/entities/core/deployment.dm.
use super::{pinned_space, require_live};
use crate::{
    Error, Result, View,
    deployments::{self, node, runtime},
    series::*,
};
use datamodel::entities::core::*;

pub(super) fn validate_deployment_change(
    d: &Deployment,
    before: Option<&Deployment>,
) -> Result<()> {
    let SchedulingPlacement::DedicatedNodesScheduling(p) = &d.scheduling.placement;
    let DeploymentSpecWorkload::ContainerSpec(c) = &d.spec.workload;
    if p.nodes.len() != 1
        || d.name.0.is_empty()
        || d.space_id.0 == 0
        || (d.scheduling.running && c.version.is_empty())
    {
        return Err(Error::Invalid(
            "invalid deployment name, placement, space or version",
        ));
    }
    if let Some(old) = before {
        if old.name != d.name
            || old.space_id != d.space_id
            || old.volume_id != d.volume_id
            || old.scheduling.placement != d.scheduling.placement
        {
            return Err(Error::Invalid(
                "deployment identity and placement are fixed",
            ));
        }
        let prev = old.scheduling.restart_generation;
        let next = d.scheduling.restart_generation;
        if prev != next && (!old.scheduling.running || prev.checked_add(1) != Some(next)) {
            return Err(Error::Invalid("invalid restart generation"));
        }
    }
    Ok(())
}

// Check shared keys once, after every release and claim has been staged.
pub(super) fn validate_deployment_claims(view: &View<'_>) -> Result<()> {
    let index = &view.laws().deployments;
    index.names.check_unique()?;
    index.check_volumes()?;
    index.check_forwards()?;
    index.check_routes()?;
    index.check_certificates()
}

pub(super) fn validate_deployment(
    view: &View<'_>,
    d: &Deployment,
    previous: Option<&Deployment>,
) -> Result<()> {
    require_live(view, SPACE, d.space_id.0)?;
    if let Some(account) = d.spec.service_account {
        require_live(view, SERVICE_ACCOUNT, account)?;
    }
    let host = validate_deployment_placement(view, d)?;
    validate_deployment_resources(d, previous, &host)?;
    validate_deployment_addresses(view, d)?;
    validate_deployment_mounts(view, d)?;
    validate_deployment_pins(view, d)?;
    validate_deployment_ingress(view, d)?;
    validate_affected_deployments(view, d)
}

fn validate_deployment_placement(view: &View<'_>, d: &Deployment) -> Result<Node> {
    use NodeLifecycleStatus::*;
    let n = node(d);
    let host = view.require::<Node>(n)?;
    if !(matches!(host.status, MemberNormal | MemberUnhealthy | MemberMissing)
        || host.status == MemberDraining && !d.scheduling.running)
    {
        return Err(Error::Invalid("deployment cannot run on this node"));
    }
    if !view.can_run(n, d.space_id)? {
        return Err(Error::Invalid("node policy denies placement"));
    }
    Ok(host)
}

fn validate_deployment_resources(
    d: &Deployment,
    previous: Option<&Deployment>,
    host: &Node,
) -> Result<()> {
    let c = runtime(d);
    if let Some(resources) = &c.resources
        && previous.is_none_or(|old| runtime(old).resources != c.resources)
    {
        let capacity = host
            .reported
            .capacity
            .as_ref()
            .ok_or(Error::Invalid("node has not reported capacity"))?;
        let too_large = resources
            .memory_bytes
            .is_some_and(|v| v > capacity.memory_bytes)
            || resources
                .cpu_millis
                .is_some_and(|v| u64::from(v.0) > 1000 * u64::from(capacity.cpu_count.0))
            || resources.devices.iter().any(|r| {
                capacity
                    .devices
                    .iter()
                    .filter(|dev| dev.kind == r.kind)
                    .count()
                    < r.count.0 as usize
            });
        if too_large {
            return Err(Error::Invalid("deployment exceeds node capacity"));
        }
    }
    Ok(())
}

fn reachable(d: &Deployment, space: SpaceNumber) -> bool {
    space == d.space_id || space.0 == 1
}

fn validate_deployment_addresses(view: &View<'_>, d: &Deployment) -> Result<()> {
    for env in runtime(d).env_vars.values() {
        if let ContainerRuntimeEnvVars::AddressEnv(a) = env {
            require_live(view, SPACE, a.space_id.0)?;
            let other = view.require::<Deployment>(a.deployment_id)?;
            if other.id == d.id
                || other.space_id != a.space_id
                || !reachable(d, other.space_id)
                || other.spec.networking.mode != NetworkingMode::Virtual
            {
                return Err(Error::Invalid("unreachable deployment address"));
            }
        }
    }
    Ok(())
}

fn validate_deployment_mounts(view: &View<'_>, d: &Deployment) -> Result<()> {
    for m in &runtime(d).cross_deployment_mounts {
        let other = view.require::<Deployment>(m.deployment_id)?;
        if other.id == d.id
            || node(&other) != node(d)
            || !reachable(d, other.space_id)
            || runtime(&other).default_volume.disabled
        {
            return Err(Error::Invalid("unreachable deployment mount"));
        }
    }
    Ok(())
}

fn validate_deployment_pins(view: &View<'_>, d: &Deployment) -> Result<()> {
    let mut pins = vec![];
    deployments::pins(d, |s, id, v| pins.push((s, id, v)));
    for (s, id, v) in pins {
        require_live(view, s, id)?;
        if !reachable(d, pinned_space(view, s, id, v)?) {
            return Err(Error::Invalid("pinned file is out of reach"));
        }
    }
    Ok(())
}

fn validate_deployment_ingress(view: &View<'_>, d: &Deployment) -> Result<()> {
    view.check_hosts(d)?;
    let n = node(d);
    let network = &d.spec.networking;
    let index = &view.laws().deployments;
    for f in &network.port_forwarding {
        if f.protocol == PortForwardProtocol::Tcp
            && index.ingress_owners(n, f.host_port).next().is_some()
        {
            return Err(Error::Invalid("port already claimed"));
        }
    }
    let forwarded = |p| {
        index
            .forward_owner(&(n, PortForwardProtocol::Tcp, p))
            .is_some()
    };
    for route in &network.ingress {
        let host = route.hostname.clone();
        match &route.config {
            IngressConfig::HttpsConfig(_) => {
                if forwarded(Port(80))
                    || forwarded(Port(443))
                    || index.passthrough_owner(&(n, host, Port(443))).is_some()
                {
                    return Err(Error::Invalid("conflicting HTTPS route"));
                }
            }
            IngressConfig::TlsPassthroughConfig(t) => {
                let port = t.host_port.unwrap_or(Port(443));
                if forwarded(port) || port == Port(443) && index.has_certificate(&(n, host)) {
                    return Err(Error::Invalid("conflicting TLS route"));
                }
            }
        }
    }
    Ok(())
}

fn validate_affected_deployments(view: &View<'_>, d: &Deployment) -> Result<()> {
    let id = d.id;
    let volume_disabled = runtime(d).default_volume.disabled;
    let address_disabled = d.spec.networking.mode != NetworkingMode::Virtual;
    if !volume_disabled && !address_disabled {
        return Ok(());
    }
    for (s, source) in view.referring_to(DEPLOYMENT, id) {
        if s != DEPLOYMENT {
            continue;
        }
        let other = view.require::<Deployment>(source)?;
        let c = runtime(&other);
        let mounted = volume_disabled
            && c.cross_deployment_mounts
                .iter()
                .any(|m| m.deployment_id == id);
        let addressed = address_disabled
            && c.env_vars.values().any(|env| {
                matches!(env, ContainerRuntimeEnvVars::AddressEnv(a) if a.deployment_id == id)
            });
        if mounted || addressed {
            return Err(Error::Referenced {
                series: DEPLOYMENT,
                id,
            });
        }
    }

    Ok(())
}
