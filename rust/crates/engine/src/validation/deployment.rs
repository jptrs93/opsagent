//! Deployment laws from datamodel/entities/core/deployment.dm.
use super::{
    distinct, listeners, pinned_space, port, positive, positive_u64, primary, require_live,
};
use crate::{
    Error, Result, View,
    deployments::{self, node, runtime},
    hold, law,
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
    let c = d.redacted.spec.as_container();
    let spec = d.unredacted.spec.as_container();
    hold(
        spec.uses_host_mounts != c.container.runtime.host_mounts.is_empty(),
        &law::CONTAINER_SPEC_HOST_MOUNTS_DISCLOSED,
    )?;
    hold(d.exact_dependencies(), &law::DEPLOYMENT_EXACT_DEPENDENCIES)?;
    let version = match &c.container.source {
        ContainerSource::NixImageBuild(nix) => nix.version.is_some(),
        ContainerSource::RemoteImage(remote) => remote.version.is_some(),
    };
    hold(
        !d.unredacted.scheduling.running || version,
        &law::DEPLOYMENT_RUNNING_NEEDS_VERSION,
    )?;
    validate_container(c, spec)?;
    visible_change(&d.unredacted, before.map(|old| &old.unredacted))
}

pub(crate) fn visible_change(
    d: &public::Deployment,
    before: Option<&public::Deployment>,
) -> Result<()> {
    let SchedulingPlacement::DedicatedNodesScheduling(p) = &d.scheduling.placement;
    hold(
        p.nodes.len() == 1,
        &law::DEDICATED_NODES_SCHEDULING_EXACTLY_ONE_NODE,
    )?;
    hold(d.name.is_valid(), &law::DEPLOYMENT_NAME_SPELLING)?;
    let spec = d.spec.as_container();
    validate_networking(&spec.networking)?;
    let resources = spec.container.runtime.resources.as_ref();
    if let Some(r) = resources {
        validate_resources(r)?;
    }
    if let ContainerSpecUpgradeStrategy::Rollover(rollover) = &spec.upgrade_strategy {
        hold(
            resources.is_none_or(|r| r.devices.is_empty()),
            &law::CONTAINER_SPEC_DEVICES_NEED_RECREATE,
        )?;
        if let Some(signal) = &rollover.readiness_signal
            && let Some(timeout) = signal.timeout_seconds
        {
            positive(timeout)?;
        }
    }
    if let Some(old) = before {
        hold(
            old.name == d.name && old.space_id == d.space_id && old.volume_id == d.volume_id,
            &law::DEPLOYMENT_FIXED_AFTER_CREATION,
        )?;
        hold(
            old.scheduling.placement == d.scheduling.placement,
            &law::DEDICATED_NODES_SCHEDULING_FIXED_AFTER_CREATION,
        )?;
        let prev = old.scheduling.restart_generation;
        let next = d.scheduling.restart_generation;
        if prev != next {
            hold(
                old.scheduling.running,
                &law::SCHEDULING_RESTART_NEEDS_RUNNING,
            )?;
            hold(
                prev.checked_add(1) == Some(next),
                &law::SCHEDULING_RESTART_MOVES_BY_ONE,
            )?;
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
            hold(!nix.repo.0.is_empty(), &law::NON_EMPTY_STRING_NOT_EMPTY)?;
            hold(
                flake.trim() == flake
                    && !flake.contains(['\0', '\n', '\r'])
                    && !flake.split('/').any(|c| matches!(c, "" | "." | ".."))
                    && flake.rsplit('/').next() == Some("flake.nix"),
                &law::NIX_IMAGE_BUILD_FLAKE_PATH,
            )?;
            hold(
                nix.target
                    .as_ref()
                    .is_none_or(|t| t.0.starts_with(".#") && t.0.trim() == t.0),
                &law::NIX_TARGET_LOCAL_SELECTOR,
            )?;
            hold(
                nix.version
                    .as_ref()
                    .is_none_or(|v| v.0.len() == 40 && v.0.bytes().all(|b| b.is_ascii_hexdigit())),
                &law::NIX_COMMIT_FULL_HASH,
            )?;
        }
        ContainerSource::RemoteImage(remote) => hold(
            !remote.image.0.is_empty() && remote.version.as_ref().is_none_or(|v| !v.0.is_empty()),
            &law::NON_EMPTY_STRING_NOT_EMPTY,
        )?,
    }
    hold(
        !matches!(
            spec.upgrade_strategy,
            ContainerSpecUpgradeStrategy::Rollover(_)
        ) || !c
            .container
            .runtime
            .env_vars
            .contains_key(&EnvKey(READINESS_ENV_KEY.into())),
        &law::CONTAINER_SPEC_READINESS_ENV_KEY_RESERVED,
    )?;
    validate_runtime(&c.container.runtime)
}

fn validate_runtime(r: &private::ContainerRuntime) -> Result<()> {
    hold(
        r.override_command
            .first()
            .is_none_or(|word| !word.is_empty() && word.trim() == word),
        &law::CONTAINER_RUNTIME_COMMAND_ARGS_NORMAL,
    )?;
    for key in r.env_vars.keys() {
        hold(!key.0.is_empty(), &law::ENV_KEY_NOT_EMPTY)?;
        hold(key.0.trim() == key.0, &law::ENV_KEY_TRIMMED)?;
    }
    hold(
        [&r.user, &r.override_working_dir]
            .into_iter()
            .flatten()
            .all(|v| !v.0.is_empty()),
        &law::NON_EMPTY_STRING_NOT_EMPTY,
    )?;

    let container_paths = r
        .cross_deployment_mounts
        .iter()
        .map(|m| &m.container_path)
        .chain(r.host_mounts.iter().map(|m| &m.container_path))
        .chain(r.asset_mounts.iter().map(|m| &m.container_path));
    hold(
        !matches!(&r.default_volume, private::ContainerRuntimeDefaultVolume::AtPath(p) if !clean_absolute(&p.container_path.0))
            && container_paths.into_iter().all(|p| clean_absolute(&p.0)),
        &law::CONTAINER_PATH_CLEAN_ABSOLUTE,
    )?;
    hold(
        r.host_mounts.iter().all(|m| clean_absolute(&m.host_path.0)),
        &law::HOST_PATH_CLEAN_ABSOLUTE,
    )?;
    hold(
        !r.host_mounts.iter().any(|m| {
            PROTECTED_HOST_PATHS
                .iter()
                .any(|root| under(&m.host_path.0, root) || under(root, &m.host_path.0))
        }),
        &law::DEPLOYMENT_PROTECTED_HOST_PATHS_RESERVED,
    )?;
    use FilePermission::*;
    hold(
        r.cross_deployment_mounts
            .iter()
            .all(|m| matches!(m.permission, ReadWrite | ReadOnly)),
        &law::CROSS_DEPLOYMENT_MOUNT_PERMISSION_READ_WRITE_OR_READ_ONLY,
    )?;
    hold(
        r.host_mounts
            .iter()
            .all(|m| matches!(m.permission, ReadWrite | ReadOnly)),
        &law::HOST_MOUNT_PERMISSION_READ_WRITE_OR_READ_ONLY,
    )?;
    hold(
        r.asset_mounts
            .iter()
            .all(|m| matches!(m.permission, ReadOnly | ReadExecute)),
        &law::ASSET_MOUNT_PERMISSION_READ_ONLY_OR_EXECUTE,
    )?;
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
    hold(
        r.memory_bytes.is_some()
            || r.cpu_millis.is_some()
            || r.cpu_limit_millis.is_some()
            || !r.devices.is_empty(),
        &law::CONTAINER_RESOURCES_STATES_A_RESOURCE,
    )?;
    hold(
        r.memory_bytes.is_none_or(|m| m.0 >= 4 << 20),
        &law::CONTAINER_RESOURCES_MEMORY_AT_LEAST_4_MIB,
    )?;
    hold(
        !matches!((r.cpu_millis, r.cpu_limit_millis), (Some(held), Some(limit)) if limit < held),
        &law::CONTAINER_RESOURCES_CPU_LIMIT_AT_LEAST_RESERVATION,
    )?;
    hold(
        r.devices.windows(2).all(|pair| pair[0].kind < pair[1].kind),
        &law::CONTAINER_RESOURCES_DEVICES_SORTED_UNIQUE,
    )
}

pub(super) fn ipv4_prefix(p: &IPv4Prefix) -> Result<()> {
    hold(p.prefix_length <= 32, &law::I_PV4_PREFIX_PREFIX_LENGTH_MAX)?;
    hold(
        u32::from_be_bytes(p.address.octets)
            & u32::MAX.checked_shr(p.prefix_length.into()).unwrap_or(0)
            == 0,
        &law::I_PV4_PREFIX_NO_HOST_BITS,
    )
}

pub(super) fn ipv6_prefix(p: &IPv6Prefix) -> Result<()> {
    hold(p.prefix_length <= 128, &law::I_PV6_PREFIX_PREFIX_LENGTH_MAX)?;
    hold(
        Ipv6Addr::from(p.address.octets).to_ipv4_mapped().is_none(),
        &law::I_PV6_PREFIX_NOT_IPV4_MAPPED,
    )?;
    hold(
        u128::from_be_bytes(p.address.octets)
            & u128::MAX.checked_shr(p.prefix_length.into()).unwrap_or(0)
            == 0,
        &law::I_PV6_PREFIX_NO_HOST_BITS,
    )
}

pub(super) fn path_prefix(prefix: &str) -> bool {
    prefix == "/"
        || clean_absolute(prefix)
            && !prefix
                .chars()
                .any(|c| c <= ' ' || matches!(c, '\x7f' | '?' | '#' | '\\'))
}

fn validate_networking(n: &NetworkingConfig) -> Result<()> {
    hold(
        n.mode != NetworkingMode::Host || n.port_forwarding.is_empty(),
        &law::NETWORKING_CONFIG_PORT_FORWARDING_NEEDS_VIRTUAL,
    )?;
    for f in &n.port_forwarding {
        port(f.host_port)?;
        port(f.container_port)?;
        for entry in &f.ip_filter {
            hold(
                entry.mode != IpFilterMode::Deny,
                &law::IP_FILTER_DENY_NOT_SUPPORTED,
            )?;
            match &entry.prefix {
                IpFilterPrefix::IPv4Prefix(p) => ipv4_prefix(p)?,
                IpFilterPrefix::IPv6Prefix(p) => ipv6_prefix(p)?,
            }
        }
        hold(
            distinct(&f.ip_filter),
            &law::PORT_FORWARD_IP_FILTER_DISTINCT,
        )?;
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
        hold(
            !forwarded,
            &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
        )?;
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
    hold(
        view.can_run(n, d.unredacted.space_id)?,
        &law::DEPLOYMENT_AND_SCHEDULING_PLACEMENTS_ALLOWED,
    )?;
    Ok(host)
}

pub(crate) fn placement(d: &public::Deployment, host: &public::Node) -> Result<()> {
    use NodeLifecycleStatus::*;
    match host.status {
        MemberActive => Ok(()),
        MemberDraining => hold(
            !d.scheduling.running,
            &law::DEPLOYMENT_STOPPED_AFTER_WRITE_ON_DRAINING_NODE,
        ),
        _ => Err(Error::Law(&law::DEPLOYMENT_PLACEMENT_NODES_ARE_MEMBERS)),
    }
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
            .ok_or(Error::Law(&law::DEPLOYMENT_RESOURCES_WITHIN_NODE_CAPACITY))?;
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
        hold(!too_large, &law::DEPLOYMENT_RESOURCES_WITHIN_NODE_CAPACITY)?;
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
    hold(
        other.id != d.id
            && other.space_id == a.space_id
            && other.spec.as_container().networking.mode == NetworkingMode::Virtual,
        &law::DEPLOYMENT_ADDRESS_REFS_RESOLVE,
    )?;
    hold(
        in_reach(d, other.space_id),
        &law::DEPLOYMENT_ADDRESS_REFS_IN_REACH,
    )
}

pub(crate) fn mount(d: &public::Deployment, other: &public::Deployment) -> Result<()> {
    hold(
        other.id != d.id
            && deployments::host(other) == deployments::host(d)
            && !matches!(
                other.spec.as_container().container.runtime.default_volume,
                public::ContainerRuntimeDefaultVolume::NoVolume(_)
            ),
        &law::DEPLOYMENT_CROSS_DEPLOYMENT_MOUNTS_RESOLVE,
    )?;
    hold(
        in_reach(d, other.space_id),
        &law::DEPLOYMENT_MOUNT_SOURCES_IN_REACH,
    )
}

fn validate_deployment_addresses(view: &View<'_>, d: &Deployment) -> Result<()> {
    hold(
        d.unredacted.spec.as_container().networking.mode == NetworkingMode::Virtual
            || !d
                .redacted
                .spec
                .as_container()
                .container
                .runtime
                .env_vars
                .values()
                .any(|e| matches!(e, ContainerRuntimeEnvVars::OwnAddressEnv(_))),
        &law::DEPLOYMENT_OWN_ADDRESS_NEEDS_VIRTUAL,
    )?;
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
        hold(
            pinned_space(view, s, id, v)?.is_some_and(|space| reachable(d, space)),
            &law::DEPLOYMENT_PINNED_VALUES_IN_REACH,
        )?;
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
                by: (DEPLOYMENT, source),
            });
        }
    }

    Ok(())
}
