//! Deployment laws from datamodel/entities/core/deployment.dm.
use super::{
    control_node, distinct, pinned_space, port, positive, positive_u64, require_live,
    stored_listeners,
};
use crate::{
    Error, Result, View,
    deployments::{self, node_view},
    hold, law,
    series::*,
};
use datamodel::views::{core::*, redacted as hidden, unredacted as visible};
use datamodel::{entities::core::*, partitions::unredacted as public};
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
    d: &DeploymentView,
    before: Option<&DeploymentView>,
) -> Result<()> {
    let c = d.redacted().spec().as_container();
    let spec = d.unredacted().spec().as_container();
    hold(
        spec.uses_host_mounts() != c.container().runtime().host_mounts().is_empty(),
        &law::CONTAINER_SPEC_HOST_MOUNTS_DISCLOSED,
    )?;
    hold(
        d.as_ref().exact_dependencies(),
        &law::DEPLOYMENT_EXACT_DEPENDENCIES,
    )?;
    let version = match c.container().source() {
        ContainerSourceView::NixImageBuild(nix) => nix.version().is_some(),
        ContainerSourceView::RemoteImage(remote) => remote.version().is_some(),
    };
    hold(
        !d.unredacted().scheduling().running() || version,
        &law::DEPLOYMENT_RUNNING_NEEDS_VERSION,
    )?;
    validate_container(&c, &spec)?;
    visible_change_view(&d.unredacted(), before.map(|old| old.unredacted()).as_ref())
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

pub(crate) fn visible_change_view(
    d: &visible::DeploymentView<&[u8]>,
    before: Option<&visible::DeploymentView<&[u8]>>,
) -> Result<()> {
    let SchedulingPlacementView::DedicatedNodesScheduling(p) = d.scheduling().placement();
    hold(
        p.nodes().len() == 1,
        &law::DEDICATED_NODES_SCHEDULING_EXACTLY_ONE_NODE,
    )?;
    hold(
        DeploymentName(d.name().to_owned()).is_valid(),
        &law::DEPLOYMENT_NAME_SPELLING,
    )?;
    let spec = d.spec().as_container();
    validate_networking_view(&spec.networking())?;
    let resources = spec.container().runtime().resources();
    if let Some(r) = &resources {
        validate_resources_view(r)?;
    }
    if let ContainerSpecUpgradeStrategyView::Rollover(rollover) = spec.upgrade_strategy() {
        hold(
            resources.is_none_or(|r| r.devices().is_empty()),
            &law::CONTAINER_SPEC_DEVICES_NEED_RECREATE,
        )?;
        if let Some(signal) = rollover.readiness_signal()
            && let Some(timeout) = signal.timeout_seconds()
        {
            positive(timeout)?;
        }
    }
    if let Some(old) = before {
        hold(
            old.name() == d.name()
                && old.space_id() == d.space_id()
                && old.volume_id() == d.volume_id(),
            &law::DEPLOYMENT_FIXED_AFTER_CREATION,
        )?;
        hold(
            old.scheduling().placement() == d.scheduling().placement(),
            &law::DEDICATED_NODES_SCHEDULING_FIXED_AFTER_CREATION,
        )?;
        let prev = old.scheduling().restart_generation();
        let next = d.scheduling().restart_generation();
        if prev != next {
            hold(
                old.scheduling().running(),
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

fn validate_container(
    c: &hidden::ContainerSpecView<&[u8]>,
    spec: &visible::ContainerSpecView<&[u8]>,
) -> Result<()> {
    match c.container().source() {
        ContainerSourceView::NixImageBuild(nix) => {
            let flake = nix.flake();
            hold(!nix.repo().is_empty(), &law::NON_EMPTY_STRING_NOT_EMPTY)?;
            hold(
                flake.trim() == flake
                    && !flake.contains(['\0', '\n', '\r'])
                    && !flake.split('/').any(|c| matches!(c, "" | "." | ".."))
                    && flake.rsplit('/').next() == Some("flake.nix"),
                &law::NIX_IMAGE_BUILD_FLAKE_PATH,
            )?;
            hold(
                nix.target()
                    .is_none_or(|t| t.starts_with(".#") && t.trim() == t),
                &law::NIX_TARGET_LOCAL_SELECTOR,
            )?;
            hold(
                nix.version()
                    .is_none_or(|v| v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit())),
                &law::NIX_COMMIT_FULL_HASH,
            )?;
        }
        ContainerSourceView::RemoteImage(remote) => hold(
            !remote.image().is_empty() && remote.version().is_none_or(|v| !v.is_empty()),
            &law::NON_EMPTY_STRING_NOT_EMPTY,
        )?,
    }
    hold(
        !matches!(
            spec.upgrade_strategy(),
            ContainerSpecUpgradeStrategyView::Rollover(_)
        ) || !c
            .container()
            .runtime()
            .env_vars()
            .any(|(key, _)| key == READINESS_ENV_KEY),
        &law::CONTAINER_SPEC_READINESS_ENV_KEY_RESERVED,
    )?;
    validate_runtime(&c.container().runtime())
}

fn validate_runtime(r: &hidden::ContainerRuntimeView<&[u8]>) -> Result<()> {
    hold(
        r.override_command()
            .first()
            .is_none_or(|word| !word.is_empty() && word.trim() == word),
        &law::CONTAINER_RUNTIME_COMMAND_ARGS_NORMAL,
    )?;
    for (key, _) in r.env_vars() {
        hold(!key.is_empty(), &law::ENV_KEY_NOT_EMPTY)?;
        hold(key.trim() == key, &law::ENV_KEY_TRIMMED)?;
    }
    hold(
        [r.user(), r.override_working_dir()]
            .into_iter()
            .flatten()
            .all(|v| !v.is_empty()),
        &law::NON_EMPTY_STRING_NOT_EMPTY,
    )?;

    let container_paths = r
        .cross_deployment_mounts()
        .map(|m| m.container_path())
        .chain(r.host_mounts().map(|m| m.container_path()))
        .chain(r.asset_mounts().map(|m| m.container_path()));
    hold(
        !matches!(r.default_volume(), hidden::ContainerRuntimeDefaultVolumeView::AtPath(p) if !clean_absolute(p.container_path()))
            && container_paths.into_iter().all(clean_absolute),
        &law::CONTAINER_PATH_CLEAN_ABSOLUTE,
    )?;
    hold(
        r.host_mounts().all(|m| clean_absolute(m.host_path())),
        &law::HOST_PATH_CLEAN_ABSOLUTE,
    )?;
    hold(
        !r.host_mounts().any(|m| {
            PROTECTED_HOST_PATHS
                .iter()
                .any(|root| under(m.host_path(), root) || under(root, m.host_path()))
        }),
        &law::DEPLOYMENT_PROTECTED_HOST_PATHS_RESERVED,
    )?;
    use FilePermission::*;
    hold(
        r.cross_deployment_mounts()
            .all(|m| matches!(m.permission(), ReadWrite | ReadOnly)),
        &law::CROSS_DEPLOYMENT_MOUNT_PERMISSION_READ_WRITE_OR_READ_ONLY,
    )?;
    hold(
        r.host_mounts()
            .all(|m| matches!(m.permission(), ReadWrite | ReadOnly)),
        &law::HOST_MOUNT_PERMISSION_READ_WRITE_OR_READ_ONLY,
    )?;
    hold(
        r.asset_mounts()
            .all(|m| matches!(m.permission(), ReadOnly | ReadExecute)),
        &law::ASSET_MOUNT_PERMISSION_READ_ONLY_OR_EXECUTE,
    )?;
    if let Some(size) = r.dev_shm_size_bytes() {
        positive_u64(size)?;
    }
    if let Some(limit) = r.file_descriptor_limit() {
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

fn validate_resources_view(r: &ContainerResourcesView<&[u8]>) -> Result<()> {
    for millis in [r.cpu_millis(), r.cpu_limit_millis()].into_iter().flatten() {
        positive(millis)?;
    }
    for device in r.devices() {
        positive(device.count())?;
    }
    hold(
        r.memory_bytes().is_some()
            || r.cpu_millis().is_some()
            || r.cpu_limit_millis().is_some()
            || !r.devices().is_empty(),
        &law::CONTAINER_RESOURCES_STATES_A_RESOURCE,
    )?;
    hold(
        r.memory_bytes().is_none_or(|m| m.0 >= 4 << 20),
        &law::CONTAINER_RESOURCES_MEMORY_AT_LEAST_4_MIB,
    )?;
    hold(
        !matches!((r.cpu_millis(), r.cpu_limit_millis()), (Some(held), Some(limit)) if limit < held),
        &law::CONTAINER_RESOURCES_CPU_LIMIT_AT_LEAST_RESERVATION,
    )?;
    hold(
        r.devices()
            .zip(r.devices().skip(1))
            .all(|(first, second)| first.kind() < second.kind()),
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

pub(super) fn ipv4_prefix_view(p: &IPv4PrefixView<&[u8]>) -> Result<()> {
    hold(
        p.prefix_length() <= 32,
        &law::I_PV4_PREFIX_PREFIX_LENGTH_MAX,
    )?;
    hold(
        u32::from_be_bytes(p.address().octets())
            & u32::MAX.checked_shr(p.prefix_length().into()).unwrap_or(0)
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

pub(super) fn ipv6_prefix_view(p: &IPv6PrefixView<&[u8]>) -> Result<()> {
    hold(
        p.prefix_length() <= 128,
        &law::I_PV6_PREFIX_PREFIX_LENGTH_MAX,
    )?;
    hold(
        Ipv6Addr::from(p.address().octets())
            .to_ipv4_mapped()
            .is_none(),
        &law::I_PV6_PREFIX_NOT_IPV4_MAPPED,
    )?;
    hold(
        u128::from_be_bytes(p.address().octets())
            & u128::MAX.checked_shr(p.prefix_length().into()).unwrap_or(0)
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

fn validate_networking_view(n: &NetworkingConfigView<&[u8]>) -> Result<()> {
    hold(
        n.mode() != NetworkingMode::Host || n.port_forwarding().is_empty(),
        &law::NETWORKING_CONFIG_PORT_FORWARDING_NEEDS_VIRTUAL,
    )?;
    for f in n.port_forwarding() {
        port(f.host_port())?;
        port(f.container_port())?;
        for entry in f.ip_filter() {
            hold(
                entry.mode() != IpFilterMode::Deny,
                &law::IP_FILTER_DENY_NOT_SUPPORTED,
            )?;
            match entry.prefix() {
                IpFilterPrefixView::IPv4Prefix(p) => ipv4_prefix_view(&p)?,
                IpFilterPrefixView::IPv6Prefix(p) => ipv6_prefix_view(&p)?,
            }
        }
        hold(
            distinct(&f.ip_filter().collect::<Vec<_>>()),
            &law::PORT_FORWARD_IP_FILTER_DISTINCT,
        )?;
    }
    Ok(())
}

pub(super) fn validate_listeners(
    mut forwards: impl Iterator<Item = (PortForwardProtocol, Port)>,
    held: &[ListenAddressView<&[u8]>],
) -> Result<()> {
    hold(
        !forwards.any(|(protocol, port)| {
            protocol == PortForwardProtocol::Tcp && held.iter().any(|l| l.port() == port)
        }),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    )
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
    d: &DeploymentView,
    previous: Option<&DeploymentView>,
) -> Result<()> {
    require_live(view, SPACE, d.unredacted().space_id().0)?;
    if let Some(account) = d.unredacted().spec().as_container().service_account() {
        require_live(view, SERVICE_ACCOUNT, account)?;
    }
    let host = validate_deployment_placement(view, d)?;
    if control_node(view, host.unredacted().id())
        && let Some(config) = view.latest_view::<SystemConfig>(1)?
        && let Some(held) = stored_listeners(&config)
    {
        let network = d.unredacted().spec().as_container().networking();
        validate_listeners(
            network
                .port_forwarding()
                .map(|f| (f.protocol(), f.host_port())),
            &held,
        )?;
    }
    if let Some(request) =
        changed_resources_view(&d.unredacted(), previous.map(|p| p.unredacted()).as_ref())
    {
        let visible = host.unredacted();
        let reported = visible.reported();
        let host = reported
            .capacity()
            .ok_or(Error::Law(&law::DEPLOYMENT_RESOURCES_WITHIN_NODE_CAPACITY))?;
        capacity_view(&request, host.memory_bytes(), host.cpu_count(), |kind| {
            host.devices()
                .filter(|device| device.kind() == kind)
                .count()
        })?;
    }
    validate_deployment_addresses(view, d)?;
    validate_deployment_mounts(view, d)?;
    validate_deployment_pins(view, d)?;
    super::ingress::validate_deployment(view, d, previous)?;
    validate_affected_deployments(view, d)
}

fn validate_deployment_placement(view: &View<'_>, d: &DeploymentView) -> Result<NodeView> {
    let n = node_view(d);
    let host = view.require_view::<Node>(n)?;
    placement_view(&d.unredacted(), host.unredacted().status())?;
    hold(
        view.can_run(n, d.unredacted().space_id())?,
        &law::DEPLOYMENT_AND_SCHEDULING_PLACEMENTS_ALLOWED,
    )?;
    Ok(host)
}

pub(crate) fn placement(d: &public::Deployment, status: NodeLifecycleStatus) -> Result<()> {
    use NodeLifecycleStatus::*;
    match status {
        MemberActive => Ok(()),
        MemberDraining => hold(
            !d.scheduling.running,
            &law::DEPLOYMENT_STOPPED_AFTER_WRITE_ON_DRAINING_NODE,
        ),
        _ => Err(Error::Law(&law::DEPLOYMENT_PLACEMENT_NODES_ARE_MEMBERS)),
    }
}

pub(crate) fn placement_view(
    d: &visible::DeploymentView<&[u8]>,
    status: NodeLifecycleStatus,
) -> Result<()> {
    use NodeLifecycleStatus::*;
    match status {
        MemberActive => Ok(()),
        MemberDraining => hold(
            !d.scheduling().running(),
            &law::DEPLOYMENT_STOPPED_AFTER_WRITE_ON_DRAINING_NODE,
        ),
        _ => Err(Error::Law(&law::DEPLOYMENT_PLACEMENT_NODES_ARE_MEMBERS)),
    }
}

pub(crate) fn changed_resources<'a>(
    d: &'a public::Deployment,
    previous: Option<&public::Deployment>,
) -> Option<&'a ContainerResources> {
    let resources = &d.spec.as_container().container.runtime.resources;
    resources.as_ref().filter(|_| {
        previous.is_none_or(|old| &old.spec.as_container().container.runtime.resources != resources)
    })
}

pub(crate) fn changed_resources_view<'a>(
    d: &visible::DeploymentView<&'a [u8]>,
    previous: Option<&visible::DeploymentView<&[u8]>>,
) -> Option<ContainerResourcesView<&'a [u8]>> {
    let resources = d.spec().as_container().container().runtime().resources();
    resources.filter(|_| {
        previous.is_none_or(|old| {
            old.spec().as_container().container().runtime().resources() != resources
        })
    })
}

pub(crate) fn capacity(
    request: &ContainerResources,
    memory: PositiveU64,
    cpus: PositiveU32,
    devices: impl Fn(DeviceKind) -> usize,
) -> Result<()> {
    let too_large = request.memory_bytes.is_some_and(|v| v > memory)
        || request
            .cpu_millis
            .is_some_and(|v| u64::from(v.0) > 1000 * u64::from(cpus.0))
        || request
            .devices
            .iter()
            .any(|r| devices(r.kind) < r.count.0 as usize);
    hold(!too_large, &law::DEPLOYMENT_RESOURCES_WITHIN_NODE_CAPACITY)
}

pub(crate) fn capacity_view(
    request: &ContainerResourcesView<&[u8]>,
    memory: PositiveU64,
    cpus: PositiveU32,
    devices: impl Fn(DeviceKind) -> usize,
) -> Result<()> {
    let too_large = request.memory_bytes().is_some_and(|v| v > memory)
        || request
            .cpu_millis()
            .is_some_and(|v| u64::from(v.0) > 1000 * u64::from(cpus.0))
        || request
            .devices()
            .any(|r| devices(r.kind()) < r.count().0 as usize);
    hold(!too_large, &law::DEPLOYMENT_RESOURCES_WITHIN_NODE_CAPACITY)
}

pub(super) fn in_reach(owner: SpaceNumber, space: SpaceNumber) -> bool {
    space == owner || space.0 == 1
}

pub(crate) fn address(
    d: &public::Deployment,
    a: &DeploymentAddress,
    target_space: SpaceNumber,
    mode: NetworkingMode,
) -> Result<()> {
    hold(
        a.deployment_id != d.id && target_space == a.space_id && mode == NetworkingMode::Virtual,
        &law::DEPLOYMENT_ADDRESS_REFS_RESOLVE,
    )?;
    hold(
        in_reach(d.space_id, target_space),
        &law::DEPLOYMENT_ADDRESS_REFS_IN_REACH,
    )
}

pub(crate) fn address_view(
    d: &visible::DeploymentView<&[u8]>,
    a: &DeploymentAddressView<&[u8]>,
    target_space: SpaceNumber,
    mode: NetworkingMode,
) -> Result<()> {
    hold(
        a.deployment_id() != d.id()
            && target_space == a.space_id()
            && mode == NetworkingMode::Virtual,
        &law::DEPLOYMENT_ADDRESS_REFS_RESOLVE,
    )?;
    hold(
        in_reach(d.space_id(), target_space),
        &law::DEPLOYMENT_ADDRESS_REFS_IN_REACH,
    )
}

pub(crate) fn mount(
    d: &public::Deployment,
    source_id: u64,
    space: SpaceNumber,
    node: u64,
    has_volume: bool,
) -> Result<()> {
    hold(
        source_id != d.id && node == deployments::host(d) && has_volume,
        &law::DEPLOYMENT_CROSS_DEPLOYMENT_MOUNTS_RESOLVE,
    )?;
    hold(
        in_reach(d.space_id, space),
        &law::DEPLOYMENT_MOUNT_SOURCES_IN_REACH,
    )
}

pub(crate) fn mount_view(
    d: &visible::DeploymentView<&[u8]>,
    source_id: u64,
    space: SpaceNumber,
    node: u64,
    has_volume: bool,
) -> Result<()> {
    hold(
        source_id != d.id() && node == deployments::scheduled_node(&d.scheduling()) && has_volume,
        &law::DEPLOYMENT_CROSS_DEPLOYMENT_MOUNTS_RESOLVE,
    )?;
    hold(
        in_reach(d.space_id(), space),
        &law::DEPLOYMENT_MOUNT_SOURCES_IN_REACH,
    )
}

fn validate_deployment_addresses(view: &View<'_>, d: &DeploymentView) -> Result<()> {
    hold(
        d.unredacted().spec().as_container().networking().mode() == NetworkingMode::Virtual
            || !d
                .redacted()
                .spec()
                .as_container()
                .container()
                .runtime()
                .env_vars()
                .any(|(_, e)| matches!(e, ContainerRuntimeEnvVarsView::OwnAddressEnv(_))),
        &law::DEPLOYMENT_OWN_ADDRESS_NEEDS_VIRTUAL,
    )?;
    for a in d.unredacted().dependencies().addresses() {
        require_live(view, SPACE, a.space_id().0)?;
        let other = view.require_view::<Deployment>(a.deployment_id())?;
        let visible = other.unredacted();
        let visible::DeploymentSpecView::ContainerSpec(spec) = visible.spec();
        address_view(
            &d.unredacted(),
            &a,
            visible.space_id(),
            spec.networking().mode(),
        )?;
    }
    Ok(())
}

fn validate_deployment_mounts(view: &View<'_>, d: &DeploymentView) -> Result<()> {
    for m in d.unredacted().dependencies().volumes() {
        let other = view.require_view::<Deployment>(m.deployment_id())?;
        let visible = other.unredacted();
        let visible::DeploymentSpecView::ContainerSpec(spec) = visible.spec();
        let has_volume = !matches!(
            spec.container().runtime().default_volume(),
            visible::ContainerRuntimeDefaultVolumeView::NoVolume(_)
        );
        mount_view(
            &d.unredacted(),
            visible.id(),
            visible.space_id(),
            deployments::scheduled_node(&visible.scheduling()),
            has_volume,
        )?;
    }
    Ok(())
}

fn validate_deployment_pins(view: &View<'_>, d: &DeploymentView) -> Result<()> {
    let mut pins = vec![];
    deployments::pins_view(d.unredacted().dependencies(), |s, id, v| {
        pins.push((s, id, v))
    });
    for (s, id, v) in pins {
        require_live(view, s, id)?;
        hold(
            pinned_space(view, s, id, v)?
                .is_some_and(|space| in_reach(d.unredacted().space_id(), space)),
            &law::DEPLOYMENT_PINNED_VALUES_IN_REACH,
        )?;
    }
    Ok(())
}

fn validate_affected_deployments(view: &View<'_>, d: &DeploymentView) -> Result<()> {
    let id = d.unredacted().id();
    let spec = d.unredacted().spec().as_container();
    let volume_disabled = matches!(
        spec.container().runtime().default_volume(),
        visible::ContainerRuntimeDefaultVolumeView::NoVolume(_)
    );
    let address_disabled =
        d.unredacted().spec().as_container().networking().mode() != NetworkingMode::Virtual;
    if !volume_disabled && !address_disabled {
        return Ok(());
    }
    for (s, source) in view.referring_to(DEPLOYMENT, id) {
        if s != DEPLOYMENT {
            continue;
        }
        let other = view.require_view::<Deployment>(source)?;
        let public = other.unredacted();
        let deps = public.dependencies();
        let mounted = volume_disabled && deps.volumes().any(|m| m.deployment_id() == id);
        let addressed = address_disabled && deps.addresses().any(|a| a.deployment_id() == id);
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
