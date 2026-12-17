use super::*;
use crate::tests::{deployment, https};

fn device(id: &str) -> NodeDevice {
    NodeDevice {
        kind: DeviceKind::NvidiaGpu,
        id: NonEmptyString(id.into()),
        model: NonEmptyString("accelerator".into()),
        memory_bytes: None,
    }
}

fn host() -> Node {
    let mut host = node();
    host.unredacted.reported.capacity = Some(NodeCapacity {
        cpu_count: PositiveU32(4),
        memory_bytes: PositiveU64(8 << 30),
        disk_bytes: PositiveU64(1 << 30),
        devices: vec![device("GPU-a")],
    });
    host
}

fn worker() -> Node {
    let mut worker = host();
    worker.unredacted.id = 7;
    worker.unredacted.capabilities = NodeCapabilities::of(true);
    worker.unredacted.operator.name = Label("worker".into());
    worker.unredacted.reported.identifier = "worker".into();
    worker
}

fn seed(b: &mut WriteContext<'_>) -> Result<()> {
    fixture(
        b,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(space(2, "apps").into()),
            Mutation::Create(host().into()),
            Mutation::Create(worker().into()),
            Mutation::Create(config().into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(domain_policy(1).into()),
        ],
    )
}

fn write(b: &mut WriteContext<'_>, change: Mutation) -> Result<u64> {
    Ok(b.submit(op(vec![change]), |_, _| Ok(()))?[0].entity_id)
}

fn refused(b: &mut WriteContext<'_>, change: Mutation, law: &Law) {
    match b.submit(op(vec![change]), |_, _| Ok(())) {
        Err(Error::Law(found)) if found == law => {}
        other => panic!("expected the refusal {law:?}, found {other:?}"),
    }
}

fn container(d: &mut LogicalDeployment) -> &mut ContainerSpec {
    d.spec.as_container_mut()
}

fn nix(d: &mut LogicalDeployment) -> &mut NixImageBuild {
    let ContainerSource::NixImageBuild(source) = &mut container(d).container.source else {
        unreachable!()
    };
    source
}

fn runtime(d: &mut LogicalDeployment) -> &mut ContainerRuntime {
    &mut container(d).container.runtime
}

fn resources(d: &mut LogicalDeployment) -> &mut ContainerResources {
    runtime(d).resources.as_mut().unwrap()
}

fn recreated(d: &mut LogicalDeployment) {
    let c = container(d);
    c.upgrade_strategy = ContainerSpecUpgradeStrategy::Recreate(Recreate {});
}

fn forward(d: &mut LogicalDeployment) -> &mut PortForward {
    &mut d.spec.as_container_mut().networking.port_forwarding[0]
}

fn v4(octets: [u8; 4], prefix_length: u8) -> IPv4Prefix {
    IPv4Prefix {
        address: IPv4Address { octets },
        prefix_length,
    }
}

fn v6(head: [u8; 2], tail: u8, prefix_length: u8) -> IPv6Prefix {
    let mut octets = [0; 16];
    octets[..2].copy_from_slice(&head);
    octets[15] = tail;
    IPv6Prefix {
        address: IPv6Address { octets },
        prefix_length,
    }
}

fn mapped() -> IPv6Prefix {
    let mut octets = [0; 16];
    octets[10..13].copy_from_slice(&[255, 255, 10]);
    IPv6Prefix {
        address: IPv6Address { octets },
        prefix_length: 104,
    }
}

fn allowed(prefix: IpFilterPrefix) -> IpFilter {
    IpFilter {
        mode: IpFilterMode::Allow,
        prefix,
    }
}

fn host_mount(host_path: &str, container_path: &str) -> HostMount {
    HostMount {
        host_path: HostPath(host_path.into()),
        container_path: ContainerPath(container_path.into()),
        permission: FilePermission::ReadOnly,
    }
}

fn passthrough(host_port: Option<u32>) -> Ingress {
    Ingress {
        id: 0,
        hostname: Hostname("example.org".into()),
        listen: vec![],
        config: IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
            host_port: host_port.map(Port),
            target: IngressTarget {
                deployment_id: 2,
                container_port: Port(8443),
            },
        }),
    }
}

fn full() -> LogicalDeployment {
    let mut d = LogicalDeployment::try_from(deployment(0, 1, 1)).unwrap();
    let c = container(&mut d);
    c.container.source = ContainerSource::NixImageBuild(NixImageBuild {
        repo: NonEmptyString("https://example.org/app.git".into()),
        flake: "services/api/flake.nix".into(),
        target: Some(NixTarget(".#image".into())),
        version: Some(NixCommit("0123456789abcdefABCDEF0123456789abcdef01".into())),
    });
    c.upgrade_strategy = ContainerSpecUpgradeStrategy::Rollover(Rollover {
        readiness_signal: Some(ContainerReadinessSignal {
            timeout_seconds: Some(PositiveU32(1)),
        }),
    });
    let r = &mut c.container.runtime;
    r.env_vars.insert(
        EnvKey("MODE".into()),
        ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
            value: "live".into(),
        }),
    );
    r.default_volume = ContainerRuntimeDefaultVolume::DefaultPath(DefaultPath {});
    c.uses_host_mounts = true;
    r.host_mounts = vec![
        host_mount("/srv/data", "/host"),
        host_mount("/etcetera", "/more"),
    ];
    r.dev_shm_size_bytes = Some(PositiveU64(1));
    r.file_descriptor_limit = Some(PositiveU32(1));
    r.resources = Some(ContainerResources {
        memory_bytes: Some(PositiveU64(4 << 20)),
        cpu_millis: Some(PositiveU32(500)),
        cpu_limit_millis: Some(PositiveU32(500)),
        devices: vec![],
    });
    d.spec.as_container_mut().networking.port_forwarding = vec![PortForward {
        protocol: PortForwardProtocol::Tcp,
        host_port: Port(65535),
        container_port: Port(1),
        ip_filter: vec![
            allowed(IpFilterPrefix::IPv4Prefix(v4([0, 0, 0, 0], 0))),
            allowed(IpFilterPrefix::IPv4Prefix(v4([10, 0, 0, 0], 8))),
            allowed(IpFilterPrefix::IPv4Prefix(v4([192, 0, 2, 1], 32))),
            allowed(IpFilterPrefix::IPv6Prefix(v6([0, 0], 0, 0))),
            allowed(IpFilterPrefix::IPv6Prefix(v6([0xfd, 0], 0, 8))),
            allowed(IpFilterPrefix::IPv6Prefix(v6([0xfd, 0], 1, 128))),
        ],
    }];
    d
}

#[test]
fn a_deployment_states_a_valid_source_runtime_and_network() -> Result<()> {
    let (_file, mut e) = File::create("laws-deployment");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let cases: Vec<(&Law, fn(&mut LogicalDeployment))> = vec![
        (&law::NON_EMPTY_STRING_NOT_EMPTY, |d| nix(d).repo.0.clear()),
        (&law::NIX_IMAGE_BUILD_FLAKE_PATH, |d| nix(d).flake.clear()),
        (&law::NIX_IMAGE_BUILD_FLAKE_PATH, |d| {
            nix(d).flake = "../flake.nix".into()
        }),
        (&law::NIX_IMAGE_BUILD_FLAKE_PATH, |d| {
            nix(d).flake = "/srv/flake.nix".into()
        }),
        (&law::NIX_IMAGE_BUILD_FLAKE_PATH, |d| {
            nix(d).flake = "services//flake.nix".into()
        }),
        (&law::NIX_IMAGE_BUILD_FLAKE_PATH, |d| {
            nix(d).flake = "./flake.nix".into()
        }),
        (&law::NIX_IMAGE_BUILD_FLAKE_PATH, |d| {
            nix(d).flake = "services/flake.lock".into()
        }),
        (&law::NIX_IMAGE_BUILD_FLAKE_PATH, |d| {
            nix(d).flake = "a\nb/flake.nix".into()
        }),
        (&law::NIX_TARGET_LOCAL_SELECTOR, |d| {
            nix(d).target = Some(NixTarget("image".into()))
        }),
        (&law::NIX_TARGET_LOCAL_SELECTOR, |d| {
            nix(d).target = Some(NixTarget(".#image ".into()))
        }),
        (&law::NIX_COMMIT_FULL_HASH, |d| {
            nix(d).version = Some(NixCommit("1".into()))
        }),
        (&law::NIX_COMMIT_FULL_HASH, |d| {
            nix(d).version = Some(NixCommit("g".repeat(40)))
        }),
        (&law::NIX_COMMIT_FULL_HASH, |d| {
            nix(d).version = Some(NixCommit("a".repeat(41)))
        }),
        (&law::NON_EMPTY_STRING_NOT_EMPTY, |d| {
            container(d).container.source = ContainerSource::RemoteImage(RemoteImage {
                image: NonEmptyString(String::new()),
                version: Some(NonEmptyString("1".into())),
            })
        }),
        (&law::NON_EMPTY_STRING_NOT_EMPTY, |d| {
            container(d).container.source = ContainerSource::RemoteImage(RemoteImage {
                image: NonEmptyString("nginx".into()),
                version: Some(NonEmptyString(String::new())),
            })
        }),
        (&law::NON_EMPTY_STRING_NOT_EMPTY, |d| {
            runtime(d).user = Some(NonEmptyString(String::new()))
        }),
        (&law::NON_EMPTY_STRING_NOT_EMPTY, |d| {
            runtime(d).override_working_dir = Some(NonEmptyString(String::new()))
        }),
        (&law::CONTAINER_SPEC_READINESS_ENV_KEY_RESERVED, |d| {
            runtime(d).env_vars.insert(
                EnvKey("OPENDEPLOY_READINESS_SOCK_PATH".into()),
                ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
                    value: "/run/ready".into(),
                }),
            );
        }),
        (&law::CONTAINER_SPEC_DEVICES_NEED_RECREATE, |d| {
            resources(d).devices.push(DeviceRequest {
                kind: DeviceKind::NvidiaGpu,
                count: PositiveU32(1),
            })
        }),
        (&law::POSITIVE_U32_POSITIVE, |d| {
            container(d).upgrade_strategy = ContainerSpecUpgradeStrategy::Rollover(Rollover {
                readiness_signal: Some(ContainerReadinessSignal {
                    timeout_seconds: Some(PositiveU32(0)),
                }),
            })
        }),
        (&law::POSITIVE_U64_POSITIVE, |d| {
            runtime(d).dev_shm_size_bytes = Some(PositiveU64(0))
        }),
        (&law::POSITIVE_U32_POSITIVE, |d| {
            runtime(d).file_descriptor_limit = Some(PositiveU32(0))
        }),
        (&law::POSITIVE_U32_POSITIVE, |d| {
            resources(d).cpu_millis = Some(PositiveU32(0))
        }),
        (&law::POSITIVE_U32_POSITIVE, |d| {
            resources(d).cpu_limit_millis = Some(PositiveU32(0))
        }),
        (&law::POSITIVE_U32_POSITIVE, |d| {
            recreated(d);
            resources(d).devices.push(DeviceRequest {
                kind: DeviceKind::NvidiaGpu,
                count: PositiveU32(0),
            })
        }),
        (&law::ENV_KEY_NOT_EMPTY, |d| {
            let value = runtime(d).env_vars.pop_first().unwrap().1;
            runtime(d).env_vars.insert(EnvKey(String::new()), value);
        }),
        (&law::ENV_KEY_TRIMMED, |d| {
            let value = runtime(d).env_vars.pop_first().unwrap().1;
            runtime(d).env_vars.insert(EnvKey(" MODE".into()), value);
        }),
        (&law::ENV_KEY_TRIMMED, |d| {
            let value = runtime(d).env_vars.pop_first().unwrap().1;
            runtime(d).env_vars.insert(EnvKey("MODE\t".into()), value);
        }),
        (&law::CONTAINER_PATH_CLEAN_ABSOLUTE, |d| {
            runtime(d).default_volume = ContainerRuntimeDefaultVolume::AtPath(AtPath {
                container_path: ContainerPath("relative".into()),
            })
        }),
        (&law::CONTAINER_PATH_CLEAN_ABSOLUTE, |d| {
            runtime(d).default_volume = ContainerRuntimeDefaultVolume::AtPath(AtPath {
                container_path: ContainerPath("/".into()),
            })
        }),
        (&law::CONTAINER_PATH_CLEAN_ABSOLUTE, |d| {
            runtime(d).default_volume = ContainerRuntimeDefaultVolume::AtPath(AtPath {
                container_path: ContainerPath("/data/".into()),
            })
        }),
        (&law::CONTAINER_PATH_CLEAN_ABSOLUTE, |d| {
            runtime(d).host_mounts[0].container_path = ContainerPath("/a/../b".into())
        }),
        (&law::CONTAINER_PATH_CLEAN_ABSOLUTE, |d| {
            runtime(d).host_mounts[0].container_path = ContainerPath("/a//b".into())
        }),
        (&law::CONTAINER_PATH_CLEAN_ABSOLUTE, |d| {
            runtime(d).host_mounts[0].container_path = ContainerPath(" /a".into())
        }),
        (&law::HOST_PATH_CLEAN_ABSOLUTE, |d| {
            runtime(d).host_mounts[0].host_path = HostPath("srv/data".into())
        }),
        (&law::HOST_PATH_CLEAN_ABSOLUTE, |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/".into())
        }),
        (&law::CONTAINER_PATH_CLEAN_ABSOLUTE, |d| {
            d.dependencies
                .volumes
                .push(DeploymentVolume { deployment_id: 9 });
            runtime(d)
                .cross_deployment_mounts
                .push(CrossDeploymentMount {
                    volume_index: 0,
                    container_path: ContainerPath("/".into()),
                    permission: FilePermission::ReadOnly,
                })
        }),
        (&law::CONTAINER_PATH_CLEAN_ABSOLUTE, |d| {
            d.dependencies.assets.push(AssetRef {
                asset_id: 9,
                version: PositiveU32(1),
            });
            runtime(d).asset_mounts.push(AssetMount {
                asset_index: 0,
                container_path: ContainerPath("files".into()),
                permission: FilePermission::ReadOnly,
            })
        }),
        (&law::DEPLOYMENT_PROTECTED_HOST_PATHS_RESERVED, |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/etc".into())
        }),
        (&law::DEPLOYMENT_PROTECTED_HOST_PATHS_RESERVED, |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/etc/ssl".into())
        }),
        (&law::DEPLOYMENT_PROTECTED_HOST_PATHS_RESERVED, |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/var".into())
        }),
        (&law::DEPLOYMENT_PROTECTED_HOST_PATHS_RESERVED, |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/var/lib".into())
        }),
        (&law::DEPLOYMENT_PROTECTED_HOST_PATHS_RESERVED, |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/var/lib/opendeploy/state".into())
        }),
        (&law::DEPLOYMENT_PROTECTED_HOST_PATHS_RESERVED, |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/dev/shm".into())
        }),
        (&law::HOST_MOUNT_PERMISSION_READ_WRITE_OR_READ_ONLY, |d| {
            runtime(d).host_mounts[0].permission = FilePermission::ReadExecute
        }),
        (
            &law::CROSS_DEPLOYMENT_MOUNT_PERMISSION_READ_WRITE_OR_READ_ONLY,
            |d| {
                d.dependencies
                    .volumes
                    .push(DeploymentVolume { deployment_id: 9 });
                runtime(d)
                    .cross_deployment_mounts
                    .push(CrossDeploymentMount {
                        volume_index: 0,
                        container_path: ContainerPath("/shared".into()),
                        permission: FilePermission::ReadExecute,
                    })
            },
        ),
        (&law::ASSET_MOUNT_PERMISSION_READ_ONLY_OR_EXECUTE, |d| {
            d.dependencies.assets.push(AssetRef {
                asset_id: 9,
                version: PositiveU32(1),
            });
            runtime(d).asset_mounts.push(AssetMount {
                asset_index: 0,
                container_path: ContainerPath("/files".into()),
                permission: FilePermission::ReadWrite,
            })
        }),
        (&law::CONTAINER_RESOURCES_STATES_A_RESOURCE, |d| {
            *resources(d) = ContainerResources {
                memory_bytes: None,
                cpu_millis: None,
                cpu_limit_millis: None,
                devices: vec![],
            }
        }),
        (&law::CONTAINER_RESOURCES_MEMORY_AT_LEAST_4_MIB, |d| {
            resources(d).memory_bytes = Some(PositiveU64((4 << 20) - 1))
        }),
        (&law::CONTAINER_RESOURCES_MEMORY_AT_LEAST_4_MIB, |d| {
            resources(d).memory_bytes = Some(PositiveU64(0))
        }),
        (
            &law::CONTAINER_RESOURCES_CPU_LIMIT_AT_LEAST_RESERVATION,
            |d| resources(d).cpu_limit_millis = Some(PositiveU32(499)),
        ),
        (&law::CONTAINER_RESOURCES_DEVICES_SORTED_UNIQUE, |d| {
            recreated(d);
            let request = DeviceRequest {
                kind: DeviceKind::NvidiaGpu,
                count: PositiveU32(1),
            };
            resources(d).devices = vec![request.clone(), request];
        }),
        (&law::NETWORKING_CONFIG_PORT_FORWARDING_NEEDS_VIRTUAL, |d| {
            d.spec.as_container_mut().networking.mode = NetworkingMode::Host;
        }),
        (&law::PORT_IN_RANGE, |d| forward(d).host_port = Port(0)),
        (&law::PORT_IN_RANGE, |d| forward(d).host_port = Port(65536)),
        (&law::PORT_IN_RANGE, |d| forward(d).container_port = Port(0)),
        (&law::IP_FILTER_DENY_NOT_SUPPORTED, |d| {
            forward(d).ip_filter[1].mode = IpFilterMode::Deny
        }),
        (&law::PORT_FORWARD_IP_FILTER_DISTINCT, |d| {
            let repeated = forward(d).ip_filter[1].clone();
            forward(d).ip_filter.push(repeated);
        }),
        (&law::I_PV4_PREFIX_PREFIX_LENGTH_MAX, |d| {
            forward(d).ip_filter[1].prefix = IpFilterPrefix::IPv4Prefix(v4([10, 0, 0, 0], 33))
        }),
        (&law::I_PV4_PREFIX_NO_HOST_BITS, |d| {
            forward(d).ip_filter[1].prefix = IpFilterPrefix::IPv4Prefix(v4([10, 0, 0, 1], 8))
        }),
        (&law::I_PV6_PREFIX_PREFIX_LENGTH_MAX, |d| {
            forward(d).ip_filter[4].prefix = IpFilterPrefix::IPv6Prefix(v6([0xfd, 0], 0, 129))
        }),
        (&law::I_PV6_PREFIX_NO_HOST_BITS, |d| {
            forward(d).ip_filter[4].prefix = IpFilterPrefix::IPv6Prefix(v6([0xfd, 0], 1, 8))
        }),
        (&law::I_PV6_PREFIX_NOT_IPV4_MAPPED, |d| {
            forward(d).ip_filter[4].prefix = IpFilterPrefix::IPv6Prefix(mapped())
        }),
    ];
    for (law, change) in cases {
        let mut d = full();
        change(&mut d);
        refused(&mut b, Mutation::Create(Deployment::from(d).into()), law);
    }
    assert_eq!(
        write(&mut b, Mutation::Create(Deployment::from(full()).into()))?,
        2
    );

    let mut gpu = deployment(0, 1, 1);
    gpu.unredacted.name = DeploymentName("gpu".into());
    gpu.unredacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .resources = Some(ContainerResources {
        memory_bytes: None,
        cpu_millis: None,
        cpu_limit_millis: None,
        devices: vec![DeviceRequest {
            kind: DeviceKind::NvidiaGpu,
            count: PositiveU32(1),
        }],
    });
    write(&mut b, Mutation::Create(gpu.into()))?;

    let mut direct = deployment(0, 1, 1);
    direct.unredacted.name = DeploymentName("direct".into());
    direct.unredacted.spec.as_container_mut().networking.mode = NetworkingMode::Host;
    write(&mut b, Mutation::Create(direct.into()))?;
    b.commit(&mut Log::default())?;
    Ok(())
}

fn web(i: &mut Ingress) -> &mut HttpsRoute {
    &mut config_https(i).routes[0]
}

fn config_https(i: &mut Ingress) -> &mut HttpsConfig {
    let IngressConfig::HttpsConfig(h) = &mut i.config else {
        unreachable!()
    };
    h
}

fn site() -> Ingress {
    let mut i = https(2, "/api");
    i.listen.push(IngressListen {
        node: Some(IngressListenNode::SpecificNode(SpecificNode { node_id: 1 })),
        addresses: vec![
            IngressListenAddresses::IPv4Prefix(v4([192, 0, 2, 0], 24)),
            IngressListenAddresses::IPv6Prefix(v6([0x20, 0x01], 0, 16)),
        ],
    });
    web(&mut i).max_request_body_bytes = Some(PositiveU64(1));
    web(&mut i).flush_interval_ms = Some(PositiveU32(1));
    i
}

#[test]
fn ingress_checks_routes_listeners_and_targets() -> Result<()> {
    let (_file, mut e) = File::create("laws-ingress");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    assert!(write(&mut b, Mutation::Create(site().into())).is_err());
    assert!(
        b.submit(
            op(vec![
                Mutation::Create(deployment(0, 1, 1).into()),
                Mutation::Create(site().into())
            ]),
            |_, _| Ok(())
        )
        .is_err()
    );
    write(&mut b, Mutation::Create(deployment(0, 1, 1).into()))?;
    type InvalidIngress = (&'static Law, fn(&mut Ingress));
    let cases: Vec<InvalidIngress> = vec![
        (&law::POSITIVE_U64_POSITIVE, |d| {
            web(d).max_request_body_bytes = Some(PositiveU64(0))
        }),
        (&law::POSITIVE_U32_POSITIVE, |d| {
            web(d).flush_interval_ms = Some(PositiveU32(0))
        }),
        (&law::PORT_IN_RANGE, |d| {
            web(d).target.container_port = Port(0)
        }),
        (&law::INGRESS_LOCAL_LISTENER, |d| {
            d.listen[0].node = Some(IngressListenNode::SpecificNode(SpecificNode {
                node_id: 99,
            }))
        }),
        (&law::INGRESS_LOCAL_LISTENER, |d| {
            d.listen[0].node = Some(IngressListenNode::SpecificNode(SpecificNode { node_id: 7 }))
        }),
        (&law::INGRESS_LOCAL_LISTENER, |d| {
            d.listen[0].node = Some(IngressListenNode::SpecificNode(SpecificNode { node_id: 0 }))
        }),
        (&law::INGRESS_LISTEN_ADDRESSES_DISTINCT, |d| {
            let repeated = d.listen[0].addresses[0].clone();
            d.listen[0].addresses.push(repeated);
        }),
        (&law::I_PV4_PREFIX_NO_HOST_BITS, |d| {
            d.listen[0].addresses[0] = IngressListenAddresses::IPv4Prefix(v4([192, 0, 2, 1], 24))
        }),
        (&law::I_PV6_PREFIX_NOT_IPV4_MAPPED, |d| {
            d.listen[0].addresses[1] = IngressListenAddresses::IPv6Prefix(mapped())
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "relative".into()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix.clear()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "/api/".into()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "/a b".into()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "/a?b".into()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "/a#b".into()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "/a\\b".into()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "/a//b".into()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "/a/./b".into()
        }),
        (&law::HTTPS_ROUTE_PATH_PREFIX_NORMAL, |d| {
            web(d).path_prefix = "/a\u{7f}".into()
        }),
        (&law::HOSTNAME_CANONICAL, |i| {
            i.hostname.0 = "Example.org".into()
        }),
        (&law::INGRESS_LISTEN_PLACEMENT_ONLY, |i| {
            i.listen[0].node = Some(IngressListenNode::AnyNode(AnyNode {}))
        }),
        (&law::HTTPS_CONFIG_ROUTES_REQUIRED, |i| {
            config_https(i).routes.clear()
        }),
        (&law::HTTPS_CONFIG_DISTINCT_PREFIXES, |i| {
            let extra = web(i).clone();
            config_https(i).routes.push(extra);
        }),
        (&law::HTTPS_CONFIG_SINGLE_DEPLOYMENT, |i| {
            let mut extra = web(i).clone();
            extra.path_prefix = "/login".into();
            extra.target.deployment_id = 3;
            config_https(i).routes.push(extra);
        }),
    ];
    for (law, change) in cases {
        let mut i = site();
        change(&mut i);
        refused(&mut b, Mutation::Create(i.into()), law);
    }
    for p in [53, 80] {
        refused(
            &mut b,
            Mutation::Create(passthrough(Some(p)).into()),
            &law::TLS_PASSTHROUGH_CONFIG_HOST_PORT_NOT_RESERVED,
        );
    }
    refused(
        &mut b,
        Mutation::Create(passthrough(Some(0)).into()),
        &law::PORT_IN_RANGE,
    );
    let mut tls = passthrough(None);
    let IngressConfig::TlsPassthroughConfig(t) = &mut tls.config else {
        unreachable!()
    };
    t.target.container_port = Port(65536);
    refused(&mut b, Mutation::Create(tls.into()), &law::PORT_IN_RANGE);
    let mut i = site();
    let mut extra = web(&mut i).clone();
    extra.path_prefix = "/".into();
    extra.target.container_port = Port(4000);
    config_https(&mut i).routes.push(extra);
    write(&mut b, Mutation::Create(i.into()))?;
    for port in [None, Some(443), Some(8443)] {
        refused(
            &mut b,
            Mutation::Create(passthrough(port).into()),
            &law::INGRESS_HOSTNAME_UNIQUE,
        );
    }
    b.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn a_deployment_is_deleted_only_when_it_is_set_to_stop() -> Result<()> {
    let (_file, mut e) = File::create("laws-delete");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let id = write(&mut b, Mutation::Create(deployment(0, 1, 1).into()))?;
    let delete = |version| Mutation::Delete {
        entity_type: EntityType::Deployment,
        id,
        version,
    };
    refused(&mut b, delete(2), &law::DEPLOYMENT_DELETE_NEEDS_STOPPED);
    let mut stopped = deployment(id, 1, 1);
    stopped.unredacted.scheduling.running = false;
    write(
        &mut b,
        Mutation::Update {
            entity: stopped.into(),
            version: 2,
        },
    )?;
    assert_ne!(
        b.view().require::<Instance>(2)?.state,
        InstanceTarget::Finalized
    );
    write(&mut b, delete(3))?;
    assert!(!b.exists(DEPLOYMENT, id));
    Ok(())
}

#[test]
fn a_deployment_claims_no_listener_the_settings_hold_on_the_primary_node() -> Result<()> {
    let (_file, mut e) = File::create("laws-listeners");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let forwarding = |name: &str, node, protocol, port| {
        let mut d = deployment(0, 1, node);
        d.unredacted.name = DeploymentName(name.into());
        d.unredacted
            .spec
            .as_container_mut()
            .networking
            .port_forwarding
            .push(PortForward {
                protocol,
                host_port: Port(port),
                container_port: Port(3000),
                ip_filter: vec![],
            });
        Mutation::Create(d.into())
    };
    write(&mut b, Mutation::Create(deployment(0, 1, 1).into()))?;
    let routed = |route: Ingress| Mutation::Create(route.into());
    let settings = |change: fn(&mut ClusterSettings), version| {
        let mut c = LogicalSystemConfig::try_from(config()).unwrap();
        change(&mut c.settings);
        Mutation::Update {
            entity: SystemConfig::from(c).into(),
            version,
        }
    };
    use PortForwardProtocol::*;
    refused(
        &mut b,
        forwarding("cluster", 1, Tcp, 9443),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    refused(
        &mut b,
        forwarding("public", 1, Tcp, 8080),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    refused(
        &mut b,
        routed(passthrough(Some(9443))),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    write(&mut b, forwarding("datagrams", 1, Udp, 9443))?;
    write(&mut b, forwarding("elsewhere", 7, Tcp, 9443))?;
    write(&mut b, forwarding("free", 1, Tcp, 9000))?;

    refused(
        &mut b,
        settings(|s| hosted(s).cluster.listen = super::listen(":9000"), 2),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    refused(
        &mut b,
        settings(
            |s| hosted(s).public.listen = super::listen("0.0.0.0:9000"),
            2,
        ),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    write(
        &mut b,
        settings(
            |s| hosted(s).public.listen = super::listen("192.0.2.10:80"),
            2,
        ),
    )?;

    let listening = |prefix| {
        let mut route = https(2, "/");
        route.listen.push(IngressListen {
            node: None,
            addresses: vec![IngressListenAddresses::IPv4Prefix(prefix)],
        });
        route
    };
    refused(
        &mut b,
        routed(https(2, "/")),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    refused(
        &mut b,
        routed(listening(v4([192, 0, 2, 0], 24))),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    write(&mut b, routed(listening(v4([198, 51, 100, 0], 24))))?;
    refused(
        &mut b,
        settings(
            |s| hosted(s).public.listen = super::listen("198.51.100.7:80"),
            3,
        ),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    refused(
        &mut b,
        settings(|s| hosted(s).public.listen = super::listen(":443"), 3),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    refused(
        &mut b,
        settings(|s| hosted(s).public.listen = super::listen("0.0.0.0:80"), 3),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    write(
        &mut b,
        settings(|s| hosted(s).public.listen = super::listen("[::]:80"), 3),
    )?;
    write(
        &mut b,
        settings(
            |s| hosted(s).public.listen = super::listen("[2001:db8::1]:80"),
            4,
        ),
    )?;
    Ok(())
}

#[test]
fn settings_enable_a_web_listener_on_valid_and_distinct_addresses() -> Result<()> {
    let (_file, mut e) = File::create("laws-settings");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let mut stored = |value: &str| -> Result<PlainValueRef> {
        let entity = PlainValue::from(LogicalPlainValue {
            id: 0,
            space_id: SpaceNumber(1),
            key: FileName(format!("flag-{value}")),
            directory_id: None,
            value: value.into(),
        });
        Ok(PlainValueRef {
            plain_value_id: write(&mut b, Mutation::Create(entity.into()))?,
            version: PositiveU32(1),
        })
    };
    let on = BoolSettingValue::PlainValueRef(stored("true")?);
    let off = BoolSettingValue::PlainValueRef(stored("false")?);
    let unclear = BoolSettingValue::PlainValueRef(stored("perhaps")?);
    let shouted = BoolSettingValue::PlainValueRef(stored("TRUE")?);
    let changed = |public: &str, cluster: &str, flag: BoolSettingValue, version| {
        let mut c = LogicalSystemConfig::try_from(config()).unwrap();
        let h = hosted(&mut c.settings);
        h.public.listen = super::listen(public);
        h.cluster.listen = super::listen(cluster);
        h.keep_local_copy.value = flag;
        Mutation::Update {
            entity: SystemConfig::from(c).into(),
            version,
        }
    };
    for v in [unclear, shouted] {
        refused(
            &mut b,
            changed(":80", ":443", v, 2),
            &law::BOOL_SETTING_REFERENCED_VALUE_IS_BOOL,
        );
    }
    for (addr, law) in [
        (
            "[::ffff:192.0.2.1]:80",
            &law::LISTEN_ADDRESS_NOT_IPV4_MAPPED,
        ),
        ("[fe80::1]:80", &law::LISTEN_ADDRESS_NOT_LINK_LOCAL),
    ] {
        refused(&mut b, changed(addr, ":443", on.clone(), 2), law);
    }
    for (public, cluster) in [
        (":80", "[::1]:80"),
        ("0.0.0.0:80", "127.0.0.1:80"),
        ("[::]:80", "[::1]:80"),
        ("[::1]:80", "[::1]:80"),
    ] {
        refused(
            &mut b,
            changed(public, cluster, on.clone(), 2),
            &law::SYSTEM_CONFIG_LISTENERS_DISJOINT,
        );
    }
    write(&mut b, changed("127.0.0.1:80", "127.0.0.2:80", on, 2))?;
    write(&mut b, changed("0.0.0.0:80", "[::]:80", off, 3))?;
    Ok(())
}

#[test]
fn a_network_policy_states_ordered_port_ranges() -> Result<()> {
    let (_file, mut e) = File::create("laws-network-policy");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let policy = |start, end| {
        let peer = |space| NetworkPolicyPeer {
            target: NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
                space_id: SpaceNumber(space),
            }),
        };
        Mutation::Create(
            NetworkPolicy {
                id: 0,
                action: NetworkPolicyAction::Allow,
                source: peer(1),
                destination: peer(2),
                ports: vec![NetPortMatch {
                    protocol: NetProtocol::Tcp,
                    range: PortRange {
                        start: Port(start),
                        end: Port(end),
                    },
                }],
            }
            .into(),
        )
    };
    refused(&mut b, policy(90, 80), &law::PORT_RANGE_ORDERED);
    refused(&mut b, policy(0, 80), &law::PORT_IN_RANGE);
    refused(&mut b, policy(80, 65536), &law::PORT_IN_RANGE);
    write(&mut b, policy(80, 80))?;
    write(&mut b, policy(1, 65535))?;
    Ok(())
}

#[test]
fn a_node_profile_lists_account_names_and_one_line_keys_once() -> Result<()> {
    let (_file, mut e) = File::create("laws-profile");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let key = |key: &str, comment: &str| AuthorizedKey {
        key: NonEmptyString(key.into()),
        comment: comment.into(),
    };
    let users = |names: &[&str]| -> Vec<_> {
        names
            .iter()
            .map(|name| NonEmptyString(name.to_string()))
            .collect()
    };
    let access = |names: &[&str], authorized_keys| SshAccess {
        users: users(names),
        authorized_keys,
    };
    let profile = |name: &str, ssh, sudo: Option<&[&str]>| {
        Mutation::Create(
            NodeProfile::from(LogicalNodeProfile {
                id: 0,
                name: Label(name.into()),
                ssh,
                sudo: sudo.map(|names| Sudo {
                    passwordless_users: users(names),
                }),
            })
            .into(),
        )
    };
    let exact = |password_authentication, access| {
        Some(SshServer {
            password_authentication,
            mode: SshKeysMode::Exact,
            access,
        })
    };
    let one = || key("ssh-ed25519 AAAA", "laptop");
    refused(
        &mut b,
        profile("p", exact(false, vec![]), None),
        &law::SSH_SERVER_EXACT_NEEDS_A_WAY_IN,
    );
    refused(
        &mut b,
        profile("p", exact(true, vec![access(&[], vec![one()])]), None),
        &law::SSH_ACCESS_HAS_A_USER,
    );
    refused(
        &mut b,
        profile("p", exact(true, vec![access(&["deploy"], vec![])]), None),
        &law::SSH_ACCESS_HAS_A_KEY,
    );
    let long = "a".repeat(33);
    for name in [
        "", "Deploy", "1deploy", "-deploy", "dep loy", "déploy", &long,
    ] {
        refused(
            &mut b,
            profile("p", exact(true, vec![access(&[name], vec![one()])]), None),
            &law::SSH_ACCESS_USER_IS_AN_ACCOUNT_NAME,
        );
        refused(
            &mut b,
            profile("p", None, Some(&[name])),
            &law::SUDO_USER_IS_AN_ACCOUNT_NAME,
        );
    }
    refused(
        &mut b,
        profile(
            "p",
            exact(true, vec![access(&["deploy", "deploy"], vec![one()])]),
            None,
        ),
        &law::SSH_ACCESS_USERS_UNIQUE,
    );
    refused(
        &mut b,
        profile("p", None, Some(&["ops", "ops"])),
        &law::SUDO_USERS_UNIQUE,
    );
    for (broken, law) in [
        (key("", ""), &law::NON_EMPTY_STRING_NOT_EMPTY),
        (
            key("ssh-ed25519 AAAA\nssh-ed25519 BBBB", ""),
            &law::SSH_ACCESS_KEYS_ONE_LINE,
        ),
        (
            key("ssh-ed25519 AAAA", "lap\ttop"),
            &law::SSH_ACCESS_KEYS_ONE_LINE,
        ),
    ] {
        refused(
            &mut b,
            profile(
                "p",
                exact(true, vec![access(&["deploy"], vec![broken])]),
                None,
            ),
            law,
        );
    }
    refused(
        &mut b,
        profile(
            "p",
            exact(
                true,
                vec![access(
                    &["deploy"],
                    vec![one(), key("ssh-ed25519  AAAA other", "desk")],
                )],
            ),
            None,
        ),
        &law::SSH_ACCESS_KEYS_UNIQUE,
    );

    let longest = "a".repeat(32);
    write(
        &mut b,
        profile(
            "keys",
            exact(
                false,
                vec![
                    access(
                        &["deploy", "_svc-1", &longest],
                        vec![one(), key("ssh-ed25519 BBBB", "")],
                    ),
                    access(&["deploy"], vec![one()]),
                ],
            ),
            Some(&["deploy", "ops"]),
        ),
    )?;
    write(&mut b, profile("passwords", exact(true, vec![]), None))?;
    write(
        &mut b,
        profile(
            "added",
            Some(SshServer {
                password_authentication: false,
                mode: SshKeysMode::Added,
                access: vec![],
            }),
            Some(&[]),
        ),
    )?;
    Ok(())
}

#[test]
fn a_built_in_node_access_policy_keeps_its_definition_and_its_marker() -> Result<()> {
    let (_file, mut e) = File::create("laws-node-policy");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let update = |mut p: NodeAccessPolicy, change: fn(&mut NodeAccessPolicy), version| {
        change(&mut p);
        Mutation::Update {
            entity: p.into(),
            version,
        }
    };
    let delete = |id, version| Mutation::Delete {
        entity_type: EntityType::NodeAccessPolicy,
        id,
        version,
    };
    let changes: [(&Law, fn(&mut NodeAccessPolicy)); 4] = [
        (&law::NODE_ACCESS_POLICY_BUILTIN_READ_ONLY, |p| {
            p.name = Name("renamed".into())
        }),
        (&law::NODE_ACCESS_POLICY_BUILTIN_READ_ONLY, |p| {
            p.nodes = NodeAccessPolicyNodes::ExactNodes(ExactNodes { nodes: vec![1] })
        }),
        (&law::NODE_ACCESS_POLICY_BUILTIN_READ_ONLY, |p| {
            p.rule.effect = NodeAccessEffect::Deny
        }),
        (&law::NODE_ACCESS_POLICY_FIXED_AFTER_CREATION, |p| {
            p.builtin = NodeAccessBuiltin::None
        }),
    ];
    for (law, change) in changes {
        refused(&mut b, update(allow_nodes(), change, 2), law);
    }
    refused(
        &mut b,
        delete(1, 2),
        &law::NODE_ACCESS_POLICY_BUILTIN_UNDELETABLE,
    );
    write(&mut b, update(allow_nodes(), |p| p.disabled = true, 2))?;
    write(&mut b, update(allow_nodes(), |p| p.disabled = false, 3))?;

    let mut custom = allow_nodes();
    custom.id = 0;
    custom.name = Name("custom".into());
    custom.builtin = NodeAccessBuiltin::None;
    custom.id = write(&mut b, Mutation::Create(custom.clone().into()))?;
    refused(
        &mut b,
        update(
            custom.clone(),
            |p| p.builtin = NodeAccessBuiltin::Default,
            2,
        ),
        &law::NODE_ACCESS_POLICY_FIXED_AFTER_CREATION,
    );
    let empty: [(&Law, fn(&mut NodeAccessPolicy)); 3] = [
        (&law::AUTHZ_SPACE_VALUES_VALUES_NOT_EMPTY, |p| {
            p.rule.selector.spaces =
                NodeAccessSelectorSpaces::AuthzSpaceValues(AuthzSpaceValues { values: vec![] })
        }),
        (&law::EXACT_NODES_NOT_EMPTY, |p| {
            p.nodes = NodeAccessPolicyNodes::ExactNodes(ExactNodes { nodes: vec![] })
        }),
        (&law::EXACT_NODE_PERMISSIONS_NOT_EMPTY, |p| {
            p.rule.selector.permissions =
                NodeAccessSelectorPermissions::ExactNodePermissions(ExactNodePermissions {
                    permissions: vec![],
                })
        }),
    ];
    for (law, change) in empty {
        refused(&mut b, update(custom.clone(), change, 2), law);
    }
    write(
        &mut b,
        update(
            custom.clone(),
            |p| {
                p.rule.selector.spaces =
                    NodeAccessSelectorSpaces::AuthzSpaceValues(AuthzSpaceValues {
                        values: vec![SpaceNumber(1), SpaceNumber(2)],
                    })
            },
            2,
        ),
    )?;
    write(&mut b, delete(custom.id, 3))?;
    Ok(())
}

#[test]
fn a_node_reports_positive_capacity_and_devices_in_order() -> Result<()> {
    let (_file, mut e) = File::create("laws-capacity");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let reported = |change: fn(&mut NodeReported)| {
        let mut n = host();
        let mut report =
            datamodel::partitions::merge_node_reported(n.redacted.reported, n.unredacted.reported)
                .unwrap();
        change(&mut report);
        (n.redacted.reported, n.unredacted.reported) =
            datamodel::partitions::split_node_reported(report);
        scheduler::report(
            submission::NODE_REPORT,
            vec![Mutation::Update {
                entity: n.into(),
                version: 2,
            }],
        )
    };
    fn capacity(r: &mut NodeReported) -> &mut NodeCapacity {
        r.capacity.as_mut().unwrap()
    }
    let cases: [(&Law, fn(&mut NodeReported)); 9] = [
        (&law::POSITIVE_U32_POSITIVE, |r| {
            capacity(r).cpu_count = PositiveU32(0)
        }),
        (&law::POSITIVE_U64_POSITIVE, |r| {
            capacity(r).memory_bytes = PositiveU64(0)
        }),
        (&law::POSITIVE_U64_POSITIVE, |r| {
            capacity(r).disk_bytes = PositiveU64(0)
        }),
        (&law::POSITIVE_U64_POSITIVE, |r| {
            capacity(r).devices[0].memory_bytes = Some(PositiveU64(0))
        }),
        (&law::NON_EMPTY_STRING_NOT_EMPTY, |r| {
            capacity(r).devices[0].id.0.clear()
        }),
        (&law::NON_EMPTY_STRING_NOT_EMPTY, |r| {
            capacity(r).devices[0].model.0.clear()
        }),
        (&law::NODE_CAPACITY_DEVICES_SORTED_UNIQUE, |r| {
            capacity(r).devices = vec![device("GPU-b"), device("GPU-a")]
        }),
        (&law::NODE_CAPACITY_DEVICES_SORTED_UNIQUE, |r| {
            capacity(r).devices = vec![device("GPU-a"), device("GPU-a")]
        }),
        (&law::NON_EMPTY_STRING_NOT_EMPTY, |r| {
            r.release = Some(RunningRelease {
                version: NonEmptyString(String::new()),
                sha256: [1; 32],
                external_time: None,
            })
        }),
    ];
    for (law, change) in cases {
        match b.submit(reported(change), |_, _| Ok(())) {
            Err(Error::Law(found)) if found == law => {}
            other => panic!("expected the refusal {law:?}, found {other:?}"),
        }
    }
    b.submit(
        reported(|r| {
            capacity(r).devices = vec![device("GPU-a"), device("GPU-b")];
            capacity(r).devices[1].memory_bytes = Some(PositiveU64(1));
            r.release = Some(RunningRelease {
                version: NonEmptyString("1.2.3".into()),
                sha256: [1; 32],
                external_time: Some(5),
            });
        }),
        |_, _| Ok(()),
    )?;
    Ok(())
}

#[test]
fn a_node_reports_a_positive_process_id() -> Result<()> {
    let (_file, mut e) = File::create("laws-status");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    write(&mut b, Mutation::Create(deployment(0, 1, 1).into()))?;
    let running = |pid| {
        let Mutation::Create(Entity::InstanceStatus(mut status)) =
            scheduler::status(2, 1, RunningStatus::Running)
        else {
            unreachable!()
        };
        status.redacted.runner.as_mut().unwrap().running_pid = Some(PositiveU32(pid));
        scheduler::report(
            submission::INSTANCE_STATUSES,
            vec![Mutation::Create(Entity::InstanceStatus(status))],
        )
    };
    assert!(matches!(
        b.submit(running(0), |_, _| Ok(())),
        Err(Error::Law(&law::POSITIVE_U32_POSITIVE))
    ));
    b.submit(running(1), |_, _| Ok(()))?;
    Ok(())
}

#[test]
fn a_signature_of_an_operation_is_not_empty() -> Result<()> {
    let (_file, mut e) = File::create("laws-signature");
    let mut b = e.open_block(1, 10)?;
    let signed = |name, signature: Option<Vec<u8>>| {
        let mut request = op(vec![create(name)]);
        request.signature = signature.map(NonEmptyBytes);
        request
    };
    assert!(matches!(
        b.submit(signed("default", Some(vec![])), |_, _| Ok(())),
        Err(Error::Law(&law::NON_EMPTY_BYTES_NOT_EMPTY))
    ));
    assert!(
        b.submit(signed("default", Some(vec![1])), |_, _| Ok(()))
            .is_err()
    );
    b.submit(signed("unsigned", None), |_, _| Ok(()))?;
    Ok(())
}

#[test]
fn the_handle_of_a_user_and_the_label_of_a_key_are_fixed() -> Result<()> {
    let (_file, mut e) = File::create("laws-credential");
    let mut b = e.open_block(1, 10)?;
    let user = |handle: u8| {
        User::from(LogicalUser {
            id: 1,
            name: Some(NonEmptyString("lee".into())),
            email: None,
            web_authn_id: vec![handle],
            password_hash: None,
            status: UserStatus::Active,
            invite: None,
        })
    };
    let key = |label: &str, revoked_at| UserKey {
        id: 1,
        user_id: 1,
        material: UserKeyMaterial::WebAuthnKey(WebAuthnKey {
            credential_id: NonEmptyBytes(vec![1]),
            public_key: NonEmptyBytes([vec![4], vec![1; 64]].concat()),
        }),
        revoked_at,
        label: label.into(),
    };
    let update = |entity: Entity| vec![Mutation::Update { entity, version: 2 }];
    fixture(
        &mut b,
        vec![
            Mutation::Create(user(1).into()),
            Mutation::Create(key("first", None).into()),
        ],
    )?;
    assert!(matches!(
        fixture(&mut b, update(user(2).into())),
        Err(Error::Law(&law::USER_FIXED_AFTER_CREATION))
    ));
    assert!(matches!(
        fixture(&mut b, update(key("other", Some(6)).into())),
        Err(Error::Law(&law::USER_KEY_BINDING))
    ));
    fixture(&mut b, update(key("first", Some(6)).into()))?;
    Ok(())
}

#[test]
fn only_current_ingress_owns_a_hostname_and_its_shared_ports() -> Result<()> {
    let (_file, mut e) = File::create("ingress-ports");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let mut policy = domain_policy(1);
    let SpaceDomainSelectorDomains::ExactDomains(domains) = &mut policy.rule.selector.domains
    else {
        unreachable!()
    };
    domains.domains.push(DomainPattern("second.org".into()));
    write(
        &mut b,
        Mutation::Update {
            entity: policy.into(),
            version: 2,
        },
    )?;
    write(&mut b, Mutation::Create(deployment(0, 1, 1).into()))?;
    let mut remote = deployment(0, 1, 7);
    remote.unredacted.name = DeploymentName("api".into());
    write(&mut b, Mutation::Create(remote.into()))?;
    let mut outside = deployment(0, 2, 1);
    outside.unredacted.name = DeploymentName("outside".into());
    write(&mut b, Mutation::Create(outside.into()))?;
    write(&mut b, Mutation::Create(site().into()))?;
    refused(
        &mut b,
        Mutation::Create(https(3, "/api").into()),
        &law::INGRESS_HOSTNAME_UNIQUE,
    );
    let edit = |mut i: Ingress| {
        i.id = 1;
        Mutation::Update {
            entity: i.into(),
            version: 2,
        }
    };
    refused(&mut b, edit(https(4, "/")), &law::INGRESS_SPACE_FIXED);
    let mut named = https(2, "/");
    named.hostname = Hostname("second.org".into());
    refused(&mut b, edit(named.clone()), &law::INGRESS_HOSTNAME_FIXED);
    refused(
        &mut b,
        Mutation::Create(named.clone().into()),
        &law::INGRESS_SHARED_PORT_SELECTORS,
    );
    let mut alternate = site().listen;
    alternate[0].addresses.reverse();
    alternate[0].node = None;
    named.listen = alternate;
    write(&mut b, Mutation::Create(named.into()))?;
    let mut host_mode = deployment(2, 1, 1);
    host_mode.unredacted.spec.as_container_mut().networking.mode = NetworkingMode::Host;
    refused(
        &mut b,
        Mutation::Update {
            entity: host_mode.into(),
            version: 2,
        },
        &law::INGRESS_TARGET_VIRTUAL_TARGET,
    );
    let mut forwards = deployment(2, 1, 1);
    forwards
        .unredacted
        .spec
        .as_container_mut()
        .networking
        .port_forwarding
        .push(PortForward {
            protocol: PortForwardProtocol::Tcp,
            host_port: Port(443),
            container_port: Port(8433),
            ip_filter: vec![],
        });
    refused(
        &mut b,
        Mutation::Update {
            entity: forwards.clone().into(),
            version: 2,
        },
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    // Releasing the last listener and claiming its port in the same write
    // is legal. A plain forward blocks the opposite change too.
    b.submit(
        op(vec![
            Mutation::Update {
                entity: forwards.into(),
                version: 2,
            },
            edit(https(3, "/")),
            Mutation::Delete {
                entity_type: EntityType::Ingress,
                id: 2,
                version: 2,
            },
        ]),
        |_, _| Ok(()),
    )?;
    let mut tls = passthrough(None);
    tls.hostname = Hostname("second.org".into());
    refused(
        &mut b,
        Mutation::Create(tls.into()),
        &law::DEPLOYMENT_AND_SCHEDULING_LISTENERS_NOT_RESERVED,
    );
    assert_eq!(b.view().laws().ingresses_on(1).next(), None);
    assert_eq!(b.view().laws().ingresses_on(7).collect::<Vec<_>>(), [1]);
    Ok(())
}

#[test]
fn dependency_slots_are_exact_typed_and_in_first_use_order() -> Result<()> {
    let (_file, mut e) = File::create("dependency-slots");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let secret = |version| SecretRef {
        secret_id: 9,
        version: PositiveU32(version),
    };
    let make = |pins: Vec<SecretRef>, indexes: &[u32]| {
        let mut d = deployment(0, 1, 1);
        d.unredacted.dependencies.secrets = pins;
        let env = &mut d
            .redacted
            .spec
            .as_container_mut()
            .container
            .runtime
            .env_vars;
        for (i, &secret_index) in indexes.iter().enumerate().rev() {
            env.insert(
                EnvKey(format!("KEY_{i}")),
                ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index }),
            );
        }
        d
    };
    let mut d = make(vec![secret(7), secret(2)], &[0, 0, 1]);
    assert!(d.exact_dependencies());
    let mut pins = vec![];
    crate::deployment_pins(&d.unredacted.dependencies, |s, id, v| {
        pins.push((s, id, v.0))
    });
    assert_eq!(pins, [(SECRET, 9, 7), (SECRET, 9, 2)]);
    d.unredacted.spec.as_container_mut().uses_host_mounts = true;
    refused(
        &mut b,
        Mutation::Create(d.into()),
        &law::CONTAINER_SPEC_HOST_MOUNTS_DISCLOSED,
    );
    for invalid in [
        make(vec![], &[0]),
        make(vec![secret(1)], &[u32::MAX]),
        make(vec![secret(1), secret(2)], &[0]),
        make(vec![secret(1), secret(1)], &[0, 1]),
        make(vec![secret(1), secret(2)], &[1, 0]),
    ] {
        refused(
            &mut b,
            Mutation::Create(invalid.into()),
            &law::DEPLOYMENT_EXACT_DEPENDENCIES,
        );
    }
    let mut wrong_kind = make(vec![], &[0]);
    wrong_kind
        .unredacted
        .dependencies
        .plain_values
        .push(PlainValueRef {
            plain_value_id: 9,
            version: PositiveU32(1),
        });
    assert!(!wrong_kind.exact_dependencies());
    Ok(())
}
