//! Deployment laws from datamodel/entities/core/deployment.dm.
use super::{
    distinct, listeners, pinned_space, port, positive, positive_u64, primary, require_live,
};
use crate::{
    Error, Result, View,
    deployments::{self, node, runtime},
    series::*,
};
use datamodel::{
    entities::core::*,
    partitions::{redacted as private, unredacted as public},
};
use std::net::Ipv6Addr;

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
    if !d.exact_dependencies() {
        return Err(Error::Invalid("invalid deployment dependency declaration"));
    }
    let c = d.redacted.spec.as_container();
    let spec = d.unredacted.spec.as_container();
    let version = match &c.container.source {
        ContainerSource::NixImageBuild(nix) => nix.version.is_some(),
        ContainerSource::RemoteImage(remote) => remote.version.is_some(),
    };
    if d.unredacted.scheduling.running && !version {
        return Err(Error::Invalid(
            "invalid deployment name, placement, space or version",
        ));
    }
    validate_container(c, spec)?;
    visible_change(&d.unredacted, before.map(|old| &old.unredacted))
}

pub(crate) fn visible_change(
    d: &public::Deployment,
    before: Option<&public::Deployment>,
) -> Result<()> {
    let SchedulingPlacement::DedicatedNodesScheduling(p) = &d.scheduling.placement;
    if p.nodes.len() != 1 || !d.name.is_valid() {
        return Err(Error::Invalid(
            "invalid deployment name, placement, space or version",
        ));
    }
    let spec = d.spec.as_container();
    validate_networking(&spec.networking)?;
    let resources = spec.container.runtime.resources.as_ref();
    if let Some(r) = resources {
        validate_resources(r)?;
    }
    if let ContainerSpecUpgradeStrategy::Rollover(rollover) = &spec.upgrade_strategy {
        if resources.is_some_and(|r| !r.devices.is_empty()) {
            return Err(Error::Invalid("invalid upgrade strategy"));
        }
        if let Some(signal) = &rollover.readiness_signal
            && let Some(timeout) = signal.timeout_seconds
        {
            positive(timeout)?;
        }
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

fn validate_container(c: &private::ContainerSpec, spec: &public::ContainerSpec) -> Result<()> {
    match &c.container.source {
        ContainerSource::NixImageBuild(nix) => {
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
        ContainerSource::RemoteImage(remote) => {
            if remote.image.0.is_empty() || remote.version.as_ref().is_some_and(|v| v.0.is_empty())
            {
                return Err(Error::Invalid("empty image or version"));
            }
        }
    }
    if matches!(
        spec.upgrade_strategy,
        ContainerSpecUpgradeStrategy::Rollover(_)
    ) && c
        .container
        .runtime
        .env_vars
        .contains_key(&EnvKey(READINESS_ENV_KEY.into()))
    {
        return Err(Error::Invalid("invalid upgrade strategy"));
    }
    validate_runtime(&c.container.runtime)
}

fn validate_runtime(r: &private::ContainerRuntime) -> Result<()> {
    if r.override_command
        .first()
        .is_some_and(|word| word.is_empty() || word.trim() != word)
    {
        return Err(Error::Invalid("invalid command executable"));
    }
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

    let container_paths = r
        .cross_deployment_mounts
        .iter()
        .map(|m| &m.container_path)
        .chain(r.host_mounts.iter().map(|m| &m.container_path))
        .chain(r.asset_mounts.iter().map(|m| &m.container_path));
    if matches!(&r.default_volume, private::ContainerRuntimeDefaultVolume::AtPath(p) if !clean_absolute(&p.container_path.0))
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
    if let Some(size) = r.dev_shm_size_bytes {
        positive_u64(size)?;
    }
    if let Some(limit) = r.file_descriptor_limit {
        positive(limit)?;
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

pub(super) fn ipv4_prefix(p: &IPv4Prefix) -> bool {
    p.prefix_length <= 32
        && u32::from_be_bytes(p.address.octets)
            & u32::MAX.checked_shr(p.prefix_length.into()).unwrap_or(0)
            == 0
}

pub(super) fn ipv6_prefix(p: &IPv6Prefix) -> bool {
    p.prefix_length <= 128
        && Ipv6Addr::from(p.address.octets).to_ipv4_mapped().is_none()
        && u128::from_be_bytes(p.address.octets)
            & u128::MAX.checked_shr(p.prefix_length.into()).unwrap_or(0)
            == 0
}

pub(super) fn path_prefix(prefix: &str) -> bool {
    prefix == "/"
        || clean_absolute(prefix)
            && !prefix
                .chars()
                .any(|c| c <= ' ' || matches!(c, '\x7f' | '?' | '#' | '\\'))
}

fn validate_networking(n: &NetworkingConfig) -> Result<()> {
    if n.mode == NetworkingMode::Host && !n.port_forwarding.is_empty() {
        return Err(Error::Invalid("port forwards need virtual networking"));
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
    Ok(())
}

pub(super) fn validate_listeners(d: &Deployment, held: &[&ListenAddress]) -> Result<()> {
    let network = &d.unredacted.spec.as_container().networking;
    for listener in held {
        let forwarded = network
            .port_forwarding
            .iter()
            .any(|f| f.protocol == PortForwardProtocol::Tcp && f.host_port.0 == listener.port.0);
        if forwarded {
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
    index.check_forwards()
}

pub(super) fn validate_deployment(
    view: &View<'_>,
    d: &Deployment,
    previous: Option<&Deployment>,
) -> Result<()> {
    require_live(view, SPACE, d.unredacted.space_id.0)?;
    if let Some(account) = d.unredacted.spec.as_container().service_account {
        require_live(view, SERVICE_ACCOUNT, account)?;
    }
    let host = validate_deployment_placement(view, d)?;
    if primary(view, host.unredacted.id)?
        && let Some(config) = view.latest::<SystemConfig>(1)?
    {
        validate_listeners(d, &listeners(&config.unredacted.settings))?;
    }
    capacity(
        &d.unredacted,
        previous.map(|p| &p.unredacted),
        &host.unredacted,
    )?;
    validate_deployment_addresses(view, d)?;
    validate_deployment_mounts(view, d)?;
    validate_deployment_pins(view, d)?;
    super::ingress::validate_deployment(view, d, previous)?;
    validate_affected_deployments(view, d)
}

fn validate_deployment_placement(view: &View<'_>, d: &Deployment) -> Result<Node> {
    let n = node(d);
    let host = view.require::<Node>(n)?;
    placement(&d.unredacted, &host.unredacted)?;
    if !view.can_run(n, d.unredacted.space_id)? {
        return Err(Error::Invalid("node policy denies placement"));
    }
    Ok(host)
}

pub(crate) fn placement(d: &public::Deployment, host: &public::Node) -> Result<()> {
    use NodeLifecycleStatus::*;
    if !(matches!(host.status, MemberActive)
        || host.status == MemberDraining && !d.scheduling.running)
    {
        return Err(Error::Invalid("deployment cannot run on this node"));
    }
    Ok(())
}

pub(crate) fn capacity(
    d: &public::Deployment,
    previous: Option<&public::Deployment>,
    host: &public::Node,
) -> Result<()> {
    let c = &d.spec.as_container().container.runtime;
    if let Some(resources) = &c.resources
        && previous
            .is_none_or(|old| old.spec.as_container().container.runtime.resources != c.resources)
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

pub(super) fn reachable(d: &Deployment, space: SpaceNumber) -> bool {
    in_reach(&d.unredacted, space)
}

fn in_reach(d: &public::Deployment, space: SpaceNumber) -> bool {
    space == d.space_id || space.0 == 1
}

pub(crate) fn address(
    d: &public::Deployment,
    a: &DeploymentAddress,
    other: &public::Deployment,
) -> Result<()> {
    if other.id == d.id
        || other.space_id != a.space_id
        || !in_reach(d, other.space_id)
        || other.spec.as_container().networking.mode != NetworkingMode::Virtual
    {
        return Err(Error::Invalid("unreachable deployment address"));
    }
    Ok(())
}

pub(crate) fn mount(d: &public::Deployment, other: &public::Deployment) -> Result<()> {
    if other.id == d.id
        || deployments::host(other) != deployments::host(d)
        || !in_reach(d, other.space_id)
        || matches!(
            other.spec.as_container().container.runtime.default_volume,
            public::ContainerRuntimeDefaultVolume::NoVolume(_)
        )
    {
        return Err(Error::Invalid("unreachable deployment mount"));
    }
    Ok(())
}

fn validate_deployment_addresses(view: &View<'_>, d: &Deployment) -> Result<()> {
    if d.unredacted.spec.as_container().networking.mode != NetworkingMode::Virtual
        && d.redacted
            .spec
            .as_container()
            .container
            .runtime
            .env_vars
            .values()
            .any(|e| matches!(e, ContainerRuntimeEnvVars::OwnAddressEnv(_)))
    {
        return Err(Error::Invalid("own address requires virtual networking"));
    }
    for a in &d.unredacted.dependencies.addresses {
        require_live(view, SPACE, a.space_id.0)?;
        let other = view.require::<Deployment>(a.deployment_id)?;
        address(&d.unredacted, a, &other.unredacted)?;
    }
    Ok(())
}

fn validate_deployment_mounts(view: &View<'_>, d: &Deployment) -> Result<()> {
    for m in &d.unredacted.dependencies.volumes {
        let other = view.require::<Deployment>(m.deployment_id)?;
        mount(&d.unredacted, &other.unredacted)?;
    }
    Ok(())
}

fn validate_deployment_pins(view: &View<'_>, d: &Deployment) -> Result<()> {
    let mut pins = vec![];
    deployments::pins(&d.unredacted.dependencies, |s, id, v| pins.push((s, id, v)));
    for (s, id, v) in pins {
        require_live(view, s, id)?;
        if !pinned_space(view, s, id, v)?.is_some_and(|space| reachable(d, space)) {
            return Err(Error::Invalid("pinned file is out of reach"));
        }
    }
    Ok(())
}

fn validate_affected_deployments(view: &View<'_>, d: &Deployment) -> Result<()> {
    let id = d.unredacted.id;
    let volume_disabled = matches!(
        runtime(d).default_volume,
        public::ContainerRuntimeDefaultVolume::NoVolume(_)
    );
    let address_disabled =
        d.unredacted.spec.as_container().networking.mode != NetworkingMode::Virtual;
    if !volume_disabled && !address_disabled {
        return Ok(());
    }
    for (s, source) in view.referring_to(DEPLOYMENT, id) {
        if s != DEPLOYMENT {
            continue;
        }
        let other = view.require::<Deployment>(source)?;
        let deps = &other.unredacted.dependencies;
        let mounted = volume_disabled && deps.volumes.iter().any(|m| m.deployment_id == id);
        let addressed = address_disabled && deps.addresses.iter().any(|a| a.deployment_id == id);
        if mounted || addressed {
            return Err(Error::Referenced {
                series: DEPLOYMENT,
                id,
            });
        }
    }

    Ok(())
}
