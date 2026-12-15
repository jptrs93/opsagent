//! Deployment laws from datamodel/entities/core/deployment.dm.
use super::{
    Listener, distinct, listeners, pinned_space, port, positive, positive_u64, primary,
    require_live,
};
use crate::{
    Error, Result, View,
    deployments::{self, node, runtime},
    series::*,
};
use datamodel::entities::core::*;
use std::net::{IpAddr, Ipv6Addr};

const READINESS_ENV_KEY: &str = "OPENDEPLOY_READINESS_SOCK_PATH";

const PROTECTED_HOST_PATHS: [&str; 19] = [
    "/boot",
    "/dev",
    "/etc",
    "/proc",
    "/root",
    "/run",
    "/sys",
    "/var/run",
    "/var/lib/containerd",
    "/var/lib/docker",
    "/var/lib/opendeploy",
    "/var/lib/opendeploy-assets",
    "/var/lib/opendeploy-build-logs",
    "/var/lib/opendeploy-containerd",
    "/var/lib/opendeploy-log-archive",
    "/var/lib/opendeploy-metrics",
    "/var/lib/opendeploy-releases",
    "/var/lib/opendeploy-run-logs",
    "/var/lib/opendeploy-volumes",
];

pub(super) fn validate_deployment_change(
    d: &Deployment,
    before: Option<&Deployment>,
) -> Result<()> {
    let SchedulingPlacement::DedicatedNodesScheduling(p) = &d.scheduling.placement;
    let DeploymentSpecWorkload::ContainerSpec(c) = &d.spec.workload;
    let version = match &c.source {
        ContainerSpecSource::NixImageBuild(nix) => nix.version.is_some(),
        ContainerSpecSource::RemoteImage(remote) => remote.version.is_some(),
    };
    if p.nodes.len() != 1 || d.name.0.is_empty() || (d.scheduling.running && !version) {
        return Err(Error::Invalid(
            "invalid deployment name, placement, space or version",
        ));
    }
    validate_container(c)?;
    validate_networking(&d.spec.networking, p.nodes[0])?;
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

fn clean_absolute(path: &str) -> bool {
    path.trim() == path
        && path
            .strip_prefix('/')
            .is_some_and(|rest| rest.split('/').all(|c| !matches!(c, "" | "." | "..")))
}

fn under(path: &str, root: &str) -> bool {
    path.strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn validate_container(c: &ContainerSpec) -> Result<()> {
    match &c.source {
        ContainerSpecSource::NixImageBuild(nix) => {
            let flake = &nix.flake;
            if nix.repo.0.is_empty()
                || flake.trim() != flake
                || flake.contains(['\0', '\n', '\r'])
                || flake.split('/').any(|c| matches!(c, "" | "." | ".."))
                || flake.rsplit('/').next() != Some("flake.nix")
                || nix
                    .target
                    .as_ref()
                    .is_some_and(|t| !t.0.starts_with(".#") || t.0.trim() != t.0)
            {
                return Err(Error::Invalid("invalid Nix source"));
            }
            if nix
                .version
                .as_ref()
                .is_some_and(|v| v.0.len() != 40 || !v.0.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err(Error::Invalid("Nix version is not a commit"));
            }
        }
        ContainerSpecSource::RemoteImage(remote) => {
            if remote.image.0.is_empty() || remote.version.as_ref().is_some_and(|v| v.0.is_empty())
            {
                return Err(Error::Invalid("empty image or version"));
            }
        }
    }
    let rollover = match &c.upgrade_strategy {
        ContainerSpecUpgradeStrategy::Recreate(_) => None,
        ContainerSpecUpgradeStrategy::Rollover(rollover) => Some(rollover),
    };
    let devices = c
        .runtime
        .resources
        .as_ref()
        .is_some_and(|r| !r.devices.is_empty());
    if rollover.is_some()
        && (devices
            || c.runtime
                .env_vars
                .contains_key(&EnvKey(READINESS_ENV_KEY.into())))
    {
        return Err(Error::Invalid("invalid upgrade strategy"));
    }
    if let Some(rollover) = rollover
        && let Some(signal) = &rollover.readiness_signal
        && let Some(timeout) = signal.timeout_seconds
    {
        positive(timeout)?;
    }
    validate_runtime(&c.runtime)
}

fn validate_runtime(r: &ContainerRuntime) -> Result<()> {
    if r.env_vars
        .keys()
        .any(|key| key.0.is_empty() || key.0.trim() != key.0)
    {
        return Err(Error::Invalid("invalid environment key"));
    }
    if [&r.user, &r.override_working_dir]
        .into_iter()
        .flatten()
        .any(|v| v.0.is_empty())
    {
        return Err(Error::Invalid("empty user or working directory"));
    }
    let volume = &r.default_volume.container_path;
    let container_paths = r
        .cross_deployment_mounts
        .iter()
        .map(|m| &m.container_path)
        .chain(r.host_mounts.iter().map(|m| &m.container_path))
        .chain(r.asset_mounts.iter().map(|m| &m.container_path));
    if !(volume.is_empty() || clean_absolute(volume))
        || container_paths.into_iter().any(|p| !clean_absolute(&p.0))
        || r.host_mounts
            .iter()
            .any(|m| !clean_absolute(&m.host_path.0))
    {
        return Err(Error::Invalid("mount path is not a clean absolute path"));
    }
    if r.host_mounts.iter().any(|m| {
        PROTECTED_HOST_PATHS
            .iter()
            .any(|root| under(&m.host_path.0, root) || under(root, &m.host_path.0))
    }) {
        return Err(Error::Invalid("host mount of a protected path"));
    }
    use FilePermission::*;
    if r.cross_deployment_mounts
        .iter()
        .any(|m| !matches!(m.permission, ReadWrite | ReadOnly))
        || r.host_mounts
            .iter()
            .any(|m| !matches!(m.permission, ReadWrite | ReadOnly))
        || r.asset_mounts
            .iter()
            .any(|m| !matches!(m.permission, ReadOnly | ReadExecute))
    {
        return Err(Error::Invalid("invalid mount permission"));
    }
    for limit in [r.dev_shm_size_kb, r.file_descriptor_limit]
        .into_iter()
        .flatten()
    {
        positive(limit)?;
    }
    if let Some(resources) = &r.resources {
        validate_resources(resources)?;
    }
    Ok(())
}

fn validate_resources(r: &ContainerResources) -> Result<()> {
    for millis in [r.cpu_millis, r.cpu_limit_millis].into_iter().flatten() {
        positive(millis)?;
    }
    for device in &r.devices {
        positive(device.count)?;
    }
    if r.memory_bytes.is_none()
        && r.cpu_millis.is_none()
        && r.cpu_limit_millis.is_none()
        && r.devices.is_empty()
        || r.memory_bytes.is_some_and(|m| m.0 < 4 << 20)
        || matches!((r.cpu_millis, r.cpu_limit_millis), (Some(held), Some(limit)) if limit < held)
        || !r.devices.windows(2).all(|pair| pair[0].kind < pair[1].kind)
    {
        return Err(Error::Invalid("invalid container resources"));
    }
    Ok(())
}

fn ipv4_prefix(p: &IPv4Prefix) -> bool {
    p.prefix_length <= 32
        && u32::from_be_bytes(p.address.octets)
            & u32::MAX.checked_shr(p.prefix_length.into()).unwrap_or(0)
            == 0
}

fn ipv6_prefix(p: &IPv6Prefix) -> bool {
    p.prefix_length <= 128
        && Ipv6Addr::from(p.address.octets).to_ipv4_mapped().is_none()
        && u128::from_be_bytes(p.address.octets)
            & u128::MAX.checked_shr(p.prefix_length.into()).unwrap_or(0)
            == 0
}

fn path_prefix(prefix: &str) -> bool {
    prefix == "/"
        || clean_absolute(prefix)
            && !prefix
                .chars()
                .any(|c| c <= ' ' || matches!(c, '\x7f' | '?' | '#' | '\\'))
}

fn validate_networking(n: &NetworkingConfig, own: u64) -> Result<()> {
    if n.mode == NetworkingMode::Host && !(n.port_forwarding.is_empty() && n.ingress.is_empty()) {
        return Err(Error::Invalid(
            "port forwards and ingress need virtual networking",
        ));
    }
    for f in &n.port_forwarding {
        port(f.host_port)?;
        port(f.container_port)?;
        if f.ip_filter.iter().any(|entry| {
            entry.mode == IpFilterMode::Deny
                || !match &entry.prefix {
                    IpFilterPrefix::IPv4Prefix(p) => ipv4_prefix(p),
                    IpFilterPrefix::IPv6Prefix(p) => ipv6_prefix(p),
                }
        }) || !distinct(&f.ip_filter)
        {
            return Err(Error::Invalid("invalid port forward filter"));
        }
    }
    for route in &n.ingress {
        for listen in &route.listen {
            if matches!(&listen.node, Some(IngressListenNode::SpecificNode(s)) if s.node_id != own)
            {
                return Err(Error::Invalid("ingress listens on another node"));
            }
            if listen.addresses.iter().any(|a| !match a {
                IngressListenAddresses::IPv4Prefix(p) => ipv4_prefix(p),
                IngressListenAddresses::IPv6Prefix(p) => ipv6_prefix(p),
            }) || !distinct(&listen.addresses)
            {
                return Err(Error::Invalid("invalid ingress listen addresses"));
            }
        }
        match &route.config {
            IngressConfig::TlsPassthroughConfig(t) => {
                if let Some(host_port) = t.host_port {
                    port(host_port)?;
                    if matches!(host_port.0, 53 | 80) {
                        return Err(Error::Invalid("reserved passthrough host port"));
                    }
                }
                port(t.container_port)?;
            }
            IngressConfig::HttpsConfig(h) => {
                port(h.container_port)?;
                if !path_prefix(&h.path_prefix) {
                    return Err(Error::Invalid("invalid HTTPS path prefix"));
                }
                if let Some(limit) = h.max_request_body_bytes {
                    positive_u64(limit)?;
                }
                if let Some(interval) = h.flush_interval_ms {
                    positive(interval)?;
                }
            }
        }
    }
    Ok(())
}

fn listens_on(listen: &IngressListen, address: IpAddr) -> bool {
    listen.addresses.is_empty()
        || listen
            .addresses
            .iter()
            .any(|prefix| match (prefix, address) {
                (IngressListenAddresses::IPv4Prefix(p), IpAddr::V4(a)) => {
                    (u32::from_be_bytes(p.address.octets) ^ u32::from(a)).leading_zeros()
                        >= p.prefix_length.into()
                }
                (IngressListenAddresses::IPv6Prefix(p), IpAddr::V6(a)) => {
                    (u128::from_be_bytes(p.address.octets) ^ u128::from(a)).leading_zeros()
                        >= p.prefix_length.into()
                }
                _ => false,
            })
}

pub(super) fn validate_listeners(d: &Deployment, held: &[Listener]) -> Result<()> {
    let network = &d.spec.networking;
    for listener in held {
        let forwarded = network
            .port_forwarding
            .iter()
            .any(|f| f.protocol == PortForwardProtocol::Tcp && f.host_port.0 == listener.port);
        let routed = network.ingress.iter().any(|route| {
            let claimed = match &route.config {
                IngressConfig::HttpsConfig(_) => matches!(listener.port, 443 | 80),
                IngressConfig::TlsPassthroughConfig(t) => {
                    t.host_port.unwrap_or(Port(443)).0 == listener.port
                }
            };
            claimed
                && listener.address.is_none_or(|address| {
                    route.listen.is_empty() || route.listen.iter().any(|l| listens_on(l, address))
                })
        });
        if forwarded || routed {
            return Err(Error::Invalid("listener is held by the cluster settings"));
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
    if primary(&host)
        && let Some(config) = view.latest::<SystemConfig>(1)?
    {
        validate_listeners(d, &listeners(view, &config.settings)?)?;
    }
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
        if !pinned_space(view, s, id, v)?.is_some_and(|space| reachable(d, space)) {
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
