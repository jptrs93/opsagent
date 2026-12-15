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
    host.reported.capacity = Some(NodeCapacity {
        cpu_count: PositiveU32(4),
        memory_bytes: PositiveU64(8 << 30),
        disk_bytes: PositiveU64(1 << 30),
        devices: vec![device("GPU-a")],
    });
    host
}

fn worker() -> Node {
    let mut worker = host();
    worker.id = 7;
    worker.operator.roles = vec![NodeRole::Secondary];
    worker.operator.name = Label("worker".into());
    worker.reported.identifier = "worker".into();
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

fn refused(b: &mut WriteContext<'_>, change: Mutation, reason: &str) {
    match b.submit(op(vec![change]), |_, _| Ok(())) {
        Err(Error::Invalid(found)) if found == reason => {}
        other => panic!("expected the refusal {reason:?}, found {other:?}"),
    }
}

fn container(d: &mut Deployment) -> &mut ContainerSpec {
    let DeploymentSpecWorkload::ContainerSpec(c) = &mut d.spec.workload;
    c
}

fn nix(d: &mut Deployment) -> &mut NixImageBuild {
    let ContainerSpecSource::NixImageBuild(source) = &mut container(d).source else {
        unreachable!()
    };
    source
}

fn runtime(d: &mut Deployment) -> &mut ContainerRuntime {
    &mut container(d).runtime
}

fn resources(d: &mut Deployment) -> &mut ContainerResources {
    runtime(d).resources.as_mut().unwrap()
}

fn recreated(d: &mut Deployment) {
    let c = container(d);
    c.upgrade_strategy = ContainerSpecUpgradeStrategy::Recreate(Recreate {});
}

fn forward(d: &mut Deployment) -> &mut PortForward {
    &mut d.spec.networking.port_forwarding[0]
}

fn web(d: &mut Deployment) -> &mut HttpsConfig {
    let IngressConfig::HttpsConfig(config) = &mut d.spec.networking.ingress[0].config else {
        unreachable!()
    };
    config
}

fn tunnel(d: &mut Deployment) -> &mut TlsPassthroughConfig {
    let IngressConfig::TlsPassthroughConfig(config) = &mut d.spec.networking.ingress[1].config
    else {
        unreachable!()
    };
    config
}

fn listen(d: &mut Deployment) -> &mut IngressListen {
    &mut d.spec.networking.ingress[0].listen[0]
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
        hostname: Hostname("example.org".into()),
        listen: vec![],
        config: IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
            host_port: host_port.map(Port),
            container_port: Port(8443),
        }),
    }
}

fn full() -> Deployment {
    let mut d = deployment(0, 1, 1);
    let c = container(&mut d);
    c.source = ContainerSpecSource::NixImageBuild(NixImageBuild {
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
    let r = &mut c.runtime;
    r.env_vars.insert(
        EnvKey("MODE".into()),
        ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
            value: "live".into(),
        }),
    );
    r.default_volume.container_path = String::new();
    r.host_mounts = vec![
        host_mount("/srv/data", "/host"),
        host_mount("/etcetera", "/more"),
    ];
    r.dev_shm_size_kb = Some(PositiveU32(1));
    r.file_descriptor_limit = Some(PositiveU32(1));
    r.resources = Some(ContainerResources {
        memory_bytes: Some(PositiveU64(4 << 20)),
        cpu_millis: Some(PositiveU32(500)),
        cpu_limit_millis: Some(PositiveU32(500)),
        devices: vec![],
    });
    let mut route = https("/api");
    route.listen = vec![
        IngressListen {
            node: Some(IngressListenNode::SpecificNode(SpecificNode { node_id: 1 })),
            addresses: vec![
                IngressListenAddresses::IPv4Prefix(v4([192, 0, 2, 0], 24)),
                IngressListenAddresses::IPv6Prefix(v6([0x20, 0x01], 0, 16)),
            ],
        },
        IngressListen {
            node: Some(IngressListenNode::AnyNode(AnyNode {})),
            addresses: vec![],
        },
    ];
    d.spec.networking.ingress = vec![route, passthrough(Some(8443))];
    let config = web(&mut d);
    config.max_request_body_bytes = Some(PositiveU64(1));
    config.flush_interval_ms = Some(PositiveU32(1));
    d.spec.networking.port_forwarding = vec![PortForward {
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
    let cases: Vec<(&str, fn(&mut Deployment))> = vec![
        ("invalid Nix source", |d| nix(d).repo.0.clear()),
        ("invalid Nix source", |d| nix(d).flake.clear()),
        ("invalid Nix source", |d| {
            nix(d).flake = "../flake.nix".into()
        }),
        ("invalid Nix source", |d| {
            nix(d).flake = "/srv/flake.nix".into()
        }),
        ("invalid Nix source", |d| {
            nix(d).flake = "services//flake.nix".into()
        }),
        ("invalid Nix source", |d| {
            nix(d).flake = "./flake.nix".into()
        }),
        ("invalid Nix source", |d| {
            nix(d).flake = "services/flake.lock".into()
        }),
        ("invalid Nix source", |d| {
            nix(d).flake = "a\nb/flake.nix".into()
        }),
        ("invalid Nix source", |d| {
            nix(d).target = Some(NixTarget("image".into()))
        }),
        ("invalid Nix source", |d| {
            nix(d).target = Some(NixTarget(".#image ".into()))
        }),
        ("Nix version is not a commit", |d| {
            nix(d).version = Some(NixCommit("1".into()))
        }),
        ("Nix version is not a commit", |d| {
            nix(d).version = Some(NixCommit("g".repeat(40)))
        }),
        ("Nix version is not a commit", |d| {
            nix(d).version = Some(NixCommit("a".repeat(41)))
        }),
        ("empty image or version", |d| {
            container(d).source = ContainerSpecSource::RemoteImage(RemoteImage {
                image: NonEmptyString(String::new()),
                version: Some(NonEmptyString("1".into())),
            })
        }),
        ("empty image or version", |d| {
            container(d).source = ContainerSpecSource::RemoteImage(RemoteImage {
                image: NonEmptyString("nginx".into()),
                version: Some(NonEmptyString(String::new())),
            })
        }),
        ("empty user or working directory", |d| {
            runtime(d).user = Some(NonEmptyString(String::new()))
        }),
        ("empty user or working directory", |d| {
            runtime(d).override_working_dir = Some(NonEmptyString(String::new()))
        }),
        ("invalid upgrade strategy", |d| {
            runtime(d).env_vars.insert(
                EnvKey("OPENDEPLOY_READINESS_SOCK_PATH".into()),
                ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
                    value: "/run/ready".into(),
                }),
            );
        }),
        ("invalid upgrade strategy", |d| {
            resources(d).devices.push(DeviceRequest {
                kind: DeviceKind::NvidiaGpu,
                count: PositiveU32(1),
            })
        }),
        ("expected a positive number", |d| {
            container(d).upgrade_strategy = ContainerSpecUpgradeStrategy::Rollover(Rollover {
                readiness_signal: Some(ContainerReadinessSignal {
                    timeout_seconds: Some(PositiveU32(0)),
                }),
            })
        }),
        ("expected a positive number", |d| {
            runtime(d).dev_shm_size_kb = Some(PositiveU32(0))
        }),
        ("expected a positive number", |d| {
            runtime(d).file_descriptor_limit = Some(PositiveU32(0))
        }),
        ("expected a positive number", |d| {
            resources(d).cpu_millis = Some(PositiveU32(0))
        }),
        ("expected a positive number", |d| {
            resources(d).cpu_limit_millis = Some(PositiveU32(0))
        }),
        ("expected a positive number", |d| {
            recreated(d);
            resources(d).devices.push(DeviceRequest {
                kind: DeviceKind::NvidiaGpu,
                count: PositiveU32(0),
            })
        }),
        ("expected a positive number", |d| {
            web(d).max_request_body_bytes = Some(PositiveU64(0))
        }),
        ("expected a positive number", |d| {
            web(d).flush_interval_ms = Some(PositiveU32(0))
        }),
        ("invalid environment key", |d| {
            let value = runtime(d).env_vars.pop_first().unwrap().1;
            runtime(d).env_vars.insert(EnvKey(String::new()), value);
        }),
        ("invalid environment key", |d| {
            let value = runtime(d).env_vars.pop_first().unwrap().1;
            runtime(d).env_vars.insert(EnvKey(" MODE".into()), value);
        }),
        ("invalid environment key", |d| {
            let value = runtime(d).env_vars.pop_first().unwrap().1;
            runtime(d).env_vars.insert(EnvKey("MODE\t".into()), value);
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).default_volume.container_path = "relative".into()
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).default_volume.container_path = "/".into()
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).default_volume.container_path = "/data/".into()
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).host_mounts[0].container_path = ContainerPath("/a/../b".into())
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).host_mounts[0].container_path = ContainerPath("/a//b".into())
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).host_mounts[0].container_path = ContainerPath(" /a".into())
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).host_mounts[0].host_path = HostPath("srv/data".into())
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/".into())
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d)
                .cross_deployment_mounts
                .push(CrossDeploymentMount {
                    deployment_id: 9,
                    container_path: ContainerPath("/".into()),
                    permission: FilePermission::ReadOnly,
                })
        }),
        ("mount path is not a clean absolute path", |d| {
            runtime(d).asset_mounts.push(AssetMount {
                asset: AssetRef {
                    asset_id: 9,
                    version: PositiveU32(1),
                },
                container_path: ContainerPath("files".into()),
                permission: FilePermission::ReadOnly,
            })
        }),
        ("host mount of a protected path", |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/etc".into())
        }),
        ("host mount of a protected path", |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/etc/ssl".into())
        }),
        ("host mount of a protected path", |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/var".into())
        }),
        ("host mount of a protected path", |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/var/lib".into())
        }),
        ("host mount of a protected path", |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/var/lib/opendeploy/state".into())
        }),
        ("host mount of a protected path", |d| {
            runtime(d).host_mounts[0].host_path = HostPath("/dev/shm".into())
        }),
        ("invalid mount permission", |d| {
            runtime(d).host_mounts[0].permission = FilePermission::ReadExecute
        }),
        ("invalid mount permission", |d| {
            runtime(d)
                .cross_deployment_mounts
                .push(CrossDeploymentMount {
                    deployment_id: 9,
                    container_path: ContainerPath("/shared".into()),
                    permission: FilePermission::ReadExecute,
                })
        }),
        ("invalid mount permission", |d| {
            runtime(d).asset_mounts.push(AssetMount {
                asset: AssetRef {
                    asset_id: 9,
                    version: PositiveU32(1),
                },
                container_path: ContainerPath("/files".into()),
                permission: FilePermission::ReadWrite,
            })
        }),
        ("invalid container resources", |d| {
            *resources(d) = ContainerResources {
                memory_bytes: None,
                cpu_millis: None,
                cpu_limit_millis: None,
                devices: vec![],
            }
        }),
        ("invalid container resources", |d| {
            resources(d).memory_bytes = Some(PositiveU64((4 << 20) - 1))
        }),
        ("invalid container resources", |d| {
            resources(d).memory_bytes = Some(PositiveU64(0))
        }),
        ("invalid container resources", |d| {
            resources(d).cpu_limit_millis = Some(PositiveU32(499))
        }),
        ("invalid container resources", |d| {
            recreated(d);
            let request = DeviceRequest {
                kind: DeviceKind::NvidiaGpu,
                count: PositiveU32(1),
            };
            resources(d).devices = vec![request.clone(), request];
        }),
        ("port forwards and ingress need virtual networking", |d| {
            d.spec.networking.mode = NetworkingMode::Host;
            d.spec.networking.ingress.clear();
        }),
        ("port forwards and ingress need virtual networking", |d| {
            d.spec.networking.mode = NetworkingMode::Host;
            d.spec.networking.port_forwarding.clear();
        }),
        ("port out of range", |d| forward(d).host_port = Port(0)),
        ("port out of range", |d| forward(d).host_port = Port(65536)),
        ("port out of range", |d| forward(d).container_port = Port(0)),
        ("port out of range", |d| tunnel(d).host_port = Some(Port(0))),
        ("port out of range", |d| {
            tunnel(d).container_port = Port(65536)
        }),
        ("port out of range", |d| web(d).container_port = Port(0)),
        ("invalid port forward filter", |d| {
            forward(d).ip_filter[1].mode = IpFilterMode::Deny
        }),
        ("invalid port forward filter", |d| {
            let repeated = forward(d).ip_filter[1].clone();
            forward(d).ip_filter.push(repeated);
        }),
        ("invalid port forward filter", |d| {
            forward(d).ip_filter[1].prefix = IpFilterPrefix::IPv4Prefix(v4([10, 0, 0, 0], 33))
        }),
        ("invalid port forward filter", |d| {
            forward(d).ip_filter[1].prefix = IpFilterPrefix::IPv4Prefix(v4([10, 0, 0, 1], 8))
        }),
        ("invalid port forward filter", |d| {
            forward(d).ip_filter[4].prefix = IpFilterPrefix::IPv6Prefix(v6([0xfd, 0], 0, 129))
        }),
        ("invalid port forward filter", |d| {
            forward(d).ip_filter[4].prefix = IpFilterPrefix::IPv6Prefix(v6([0xfd, 0], 1, 8))
        }),
        ("invalid port forward filter", |d| {
            forward(d).ip_filter[4].prefix = IpFilterPrefix::IPv6Prefix(mapped())
        }),
        ("ingress listens on another node", |d| {
            listen(d).node = Some(IngressListenNode::SpecificNode(SpecificNode {
                node_id: 99,
            }))
        }),
        ("ingress listens on another node", |d| {
            listen(d).node = Some(IngressListenNode::SpecificNode(SpecificNode { node_id: 7 }))
        }),
        ("ingress listens on another node", |d| {
            listen(d).node = Some(IngressListenNode::SpecificNode(SpecificNode { node_id: 0 }))
        }),
        ("invalid ingress listen addresses", |d| {
            let repeated = listen(d).addresses[0].clone();
            listen(d).addresses.push(repeated);
        }),
        ("invalid ingress listen addresses", |d| {
            listen(d).addresses[0] = IngressListenAddresses::IPv4Prefix(v4([192, 0, 2, 1], 24))
        }),
        ("invalid ingress listen addresses", |d| {
            listen(d).addresses[1] = IngressListenAddresses::IPv6Prefix(mapped())
        }),
        ("reserved passthrough host port", |d| {
            tunnel(d).host_port = Some(Port(80))
        }),
        ("reserved passthrough host port", |d| {
            tunnel(d).host_port = Some(Port(53))
        }),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "relative".into()
        }),
        ("invalid HTTPS path prefix", |d| web(d).path_prefix.clear()),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "/api/".into()
        }),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "/a b".into()
        }),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "/a?b".into()
        }),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "/a#b".into()
        }),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "/a\\b".into()
        }),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "/a//b".into()
        }),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "/a/./b".into()
        }),
        ("invalid HTTPS path prefix", |d| {
            web(d).path_prefix = "/a\u{7f}".into()
        }),
    ];
    for (reason, change) in cases {
        let mut d = full();
        change(&mut d);
        refused(&mut b, Mutation::Create(d.into()), reason);
    }
    assert_eq!(write(&mut b, Mutation::Create(full().into()))?, 2);

    let mut gpu = deployment(0, 1, 1);
    gpu.name = NonEmptyString("gpu".into());
    runtime(&mut gpu).resources = Some(ContainerResources {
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
    direct.name = NonEmptyString("direct".into());
    direct.spec.networking.mode = NetworkingMode::Host;
    write(&mut b, Mutation::Create(direct.into()))?;
    b.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn a_hostname_is_one_kind_of_route_on_a_port_of_a_node() -> Result<()> {
    let (_file, mut e) = File::create("laws-route-kind");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let named = |name: &str, ingress| {
        let mut d = deployment(0, 1, 1);
        d.name = NonEmptyString(name.into());
        d.spec.networking.ingress = ingress;
        Mutation::Create(d.into())
    };
    for port in [None, Some(443)] {
        refused(
            &mut b,
            named("both", vec![https("/"), passthrough(port)]),
            "conflicting HTTPS route",
        );
    }
    write(
        &mut b,
        named("both", vec![https("/"), passthrough(Some(8443))]),
    )?;
    for port in [None, Some(443)] {
        refused(
            &mut b,
            named("other", vec![passthrough(port)]),
            "conflicting TLS route",
        );
    }
    refused(
        &mut b,
        named("other", vec![passthrough(Some(80))]),
        "reserved passthrough host port",
    );
    write(&mut b, named("other", vec![passthrough(Some(9000))]))?;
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
    refused(&mut b, delete(2), "deployment must be stopped");
    let mut stopped = deployment(id, 1, 1);
    stopped.scheduling.running = false;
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
    const HELD: &str = "listener is held by the cluster settings";
    let (_file, mut e) = File::create("laws-listeners");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let forwarding = |name: &str, node, protocol, port| {
        let mut d = deployment(0, 1, node);
        d.name = NonEmptyString(name.into());
        d.spec.networking.port_forwarding.push(PortForward {
            protocol,
            host_port: Port(port),
            container_port: Port(3000),
            ip_filter: vec![],
        });
        Mutation::Create(d.into())
    };
    let routed = |name: &str, route| {
        let mut d = deployment(0, 1, 1);
        d.name = NonEmptyString(name.into());
        d.spec.networking.ingress.push(route);
        Mutation::Create(d.into())
    };
    let settings = |change: fn(&mut ClusterSettings), version| {
        let mut c = config();
        change(&mut c.settings);
        Mutation::Update {
            entity: c.into(),
            version,
        }
    };
    use PortForwardProtocol::*;
    refused(&mut b, forwarding("cluster", 1, Tcp, 9443), HELD);
    refused(&mut b, forwarding("web", 1, Tcp, 8080), HELD);
    refused(&mut b, routed("tunnel", passthrough(Some(9443))), HELD);
    write(&mut b, forwarding("datagrams", 1, Udp, 9443))?;
    write(&mut b, forwarding("elsewhere", 7, Tcp, 9443))?;
    write(&mut b, forwarding("free", 1, Tcp, 9000))?;

    fn text(value: &str) -> StringSettingValue {
        StringSettingValue::String(value.into())
    }
    refused(
        &mut b,
        settings(|s| s.cluster.listen.value = text(":9000"), 2),
        HELD,
    );
    refused(
        &mut b,
        settings(
            |s| {
                s.https_web.enabled.value = BoolSettingValue::Bool(true);
                s.https_web.listen.value = text("0.0.0.0:9000");
            },
            2,
        ),
        HELD,
    );
    write(
        &mut b,
        settings(
            |s| {
                s.https_web.listen.value = text(":9000");
                s.http_web.listen.value = text("192.0.2.10:80");
            },
            2,
        ),
    )?;

    let listening = |prefix| {
        let mut route = https("/");
        route.listen.push(IngressListen {
            node: None,
            addresses: vec![IngressListenAddresses::IPv4Prefix(prefix)],
        });
        route
    };
    refused(&mut b, routed("site", https("/")), HELD);
    refused(
        &mut b,
        routed("site", listening(v4([192, 0, 2, 0], 24))),
        HELD,
    );
    write(&mut b, routed("site", listening(v4([198, 51, 100, 0], 24))))?;
    refused(
        &mut b,
        settings(|s| s.http_web.listen.value = text("198.51.100.7:80"), 3),
        HELD,
    );
    refused(
        &mut b,
        settings(|s| s.http_web.listen.value = text(":443"), 3),
        HELD,
    );
    write(
        &mut b,
        settings(|s| s.http_web.listen.value = text("[2001:db8::1]:80"), 3),
    )?;
    Ok(())
}

#[test]
fn settings_enable_a_web_listener_on_valid_and_distinct_addresses() -> Result<()> {
    let (_file, mut e) = File::create("laws-settings");
    let mut b = e.open_block(1, 10)?;
    seed(&mut b)?;
    let mut stored = |value: &str| -> Result<PlainValueRef> {
        let entity = PlainValue {
            id: 0,
            space_id: SpaceNumber(1),
            fs: PlainValueFs {
                key: FileName(format!("flag-{value}")),
                directory_id: None,
            },
            value: value.into(),
        };
        Ok(PlainValueRef {
            plain_value_id: write(&mut b, Mutation::Create(entity.into()))?,
            version: PositiveU32(1),
        })
    };
    let on = BoolSettingValue::PlainValueRef(stored("true")?);
    let off = BoolSettingValue::PlainValueRef(stored("false")?);
    let unclear = BoolSettingValue::PlainValueRef(stored("perhaps")?);
    let shouted = BoolSettingValue::PlainValueRef(stored("TRUE")?);
    let text = |value: &str| StringSettingValue::String(value.into());
    let changed = |change: &dyn Fn(&mut ClusterSettings), version| {
        let mut c = config();
        change(&mut c.settings);
        Mutation::Update {
            entity: c.into(),
            version,
        }
    };

    const DISABLED: &str = "no web listener is enabled";
    const NOT_BOOL: &str = "setting names a value that is not true or false";
    const ADDRESS: &str = "invalid listen address";
    let disabled =
        |s: &mut ClusterSettings| s.http_web.enabled.value = BoolSettingValue::Bool(false);
    refused(&mut b, changed(&disabled, 2), DISABLED);
    refused(
        &mut b,
        changed(&|s| s.http_web.enabled.value = off.clone(), 2),
        DISABLED,
    );
    refused(
        &mut b,
        changed(&|s| s.http_web.enabled.value = unclear.clone(), 2),
        NOT_BOOL,
    );
    refused(
        &mut b,
        changed(&|s| s.http_web.enabled.value = shouted.clone(), 2),
        NOT_BOOL,
    );
    refused(
        &mut b,
        changed(&|s| s.archive.enabled.value = unclear.clone(), 2),
        NOT_BOOL,
    );
    for listen in [
        "",
        "invalid",
        "localhost:",
        "::1:8080",
        "[::1]",
        "[::ffff:192.0.2.1]:80",
    ] {
        refused(
            &mut b,
            changed(&|s| s.http_web.listen.value = text(listen), 2),
            ADDRESS,
        );
        refused(
            &mut b,
            changed(&|s| s.cluster.listen.value = text(listen), 2),
            ADDRESS,
        );
    }
    let both = |listen: &'static str| {
        move |s: &mut ClusterSettings| {
            s.https_web.enabled.value = BoolSettingValue::Bool(true);
            s.https_web.listen.value = StringSettingValue::String(listen.into());
        }
    };
    refused(&mut b, changed(&both("invalid"), 2), ADDRESS);
    refused(
        &mut b,
        changed(&both(":8080"), 2),
        "web listeners share a listen address",
    );
    write(&mut b, changed(&both("[::1]:8443"), 2))?;
    write(
        &mut b,
        changed(
            &|s| {
                s.http_web.enabled.value = on.clone();
                s.http_web.listen.value = text("localhost:8080");
                s.https_web.listen.value = text("invalid");
                s.cluster.listen.value = text("127.0.0.1:9443");
                s.archive.enabled.value = off.clone();
            },
            3,
        ),
    )?;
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
    refused(&mut b, policy(90, 80), "port range is not ordered");
    refused(&mut b, policy(0, 80), "port out of range");
    refused(&mut b, policy(80, 65536), "port out of range");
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
            NodeProfile {
                id: 0,
                name: Label(name.into()),
                ssh,
                sudo: sudo.map(|names| Sudo {
                    passwordless_users: users(names),
                }),
            }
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
    const NAME: &str = "invalid or repeated account name";
    const KEY: &str = "SSH key is empty or not one line";
    const GROUP: &str = "SSH access needs a user and a key";

    refused(
        &mut b,
        profile("p", exact(false, vec![]), None),
        "exact SSH keys leave no way in",
    );
    refused(
        &mut b,
        profile("p", exact(true, vec![access(&[], vec![one()])]), None),
        GROUP,
    );
    refused(
        &mut b,
        profile("p", exact(true, vec![access(&["deploy"], vec![])]), None),
        GROUP,
    );
    let long = "a".repeat(33);
    for name in [
        "", "Deploy", "1deploy", "-deploy", "dep loy", "déploy", &long,
    ] {
        refused(
            &mut b,
            profile("p", exact(true, vec![access(&[name], vec![one()])]), None),
            NAME,
        );
        refused(&mut b, profile("p", None, Some(&[name])), NAME);
    }
    refused(
        &mut b,
        profile(
            "p",
            exact(true, vec![access(&["deploy", "deploy"], vec![one()])]),
            None,
        ),
        NAME,
    );
    refused(&mut b, profile("p", None, Some(&["ops", "ops"])), NAME);
    for broken in [
        key("", ""),
        key("ssh-ed25519 AAAA\nssh-ed25519 BBBB", ""),
        key("ssh-ed25519 AAAA", "lap\ttop"),
    ] {
        refused(
            &mut b,
            profile(
                "p",
                exact(true, vec![access(&["deploy"], vec![broken])]),
                None,
            ),
            KEY,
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
        "SSH key listed twice",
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
    const FIXED: &str = "built-in node access policy is fixed";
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
    let changes: [fn(&mut NodeAccessPolicy); 4] = [
        |p| p.name = Name("renamed".into()),
        |p| p.nodes = NodeAccessPolicyNodes::ExactNodes(ExactNodes { nodes: vec![1] }),
        |p| p.rule.effect = NodeAccessEffect::Deny,
        |p| p.builtin = NodeAccessBuiltin::None,
    ];
    for change in changes {
        refused(&mut b, update(allow_nodes(), change, 2), FIXED);
    }
    refused(&mut b, delete(1, 2), FIXED);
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
        FIXED,
    );
    let empty: [fn(&mut NodeAccessPolicy); 3] = [
        |p| {
            p.rule.selector.spaces =
                NodeAccessSelectorSpaces::AuthzSpaceValues(AuthzSpaceValues { values: vec![] })
        },
        |p| p.nodes = NodeAccessPolicyNodes::ExactNodes(ExactNodes { nodes: vec![] }),
        |p| {
            p.rule.selector.permissions =
                NodeAccessSelectorPermissions::ExactNodePermissions(ExactNodePermissions {
                    permissions: vec![],
                })
        },
    ];
    for change in empty {
        refused(
            &mut b,
            update(custom.clone(), change, 2),
            "expected at least one value",
        );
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
        change(&mut n.reported);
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
    const POSITIVE: &str = "expected a positive number";
    const DEVICES: &str = "invalid node devices";
    let cases: [(&str, fn(&mut NodeReported)); 9] = [
        (POSITIVE, |r| capacity(r).cpu_count = PositiveU32(0)),
        (POSITIVE, |r| capacity(r).memory_bytes = PositiveU64(0)),
        (POSITIVE, |r| capacity(r).disk_bytes = PositiveU64(0)),
        (POSITIVE, |r| {
            capacity(r).devices[0].memory_bytes = Some(PositiveU64(0))
        }),
        (DEVICES, |r| capacity(r).devices[0].id.0.clear()),
        (DEVICES, |r| capacity(r).devices[0].model.0.clear()),
        (DEVICES, |r| {
            capacity(r).devices = vec![device("GPU-b"), device("GPU-a")]
        }),
        (DEVICES, |r| {
            capacity(r).devices = vec![device("GPU-a"), device("GPU-a")]
        }),
        ("empty agent version", |r| {
            r.agent = Some(RunningRelease {
                version: NonEmptyString(String::new()),
                sha256: [1; 32],
            })
        }),
    ];
    for (reason, change) in cases {
        match b.submit(reported(change), |_, _| Ok(())) {
            Err(Error::Invalid(found)) if found == reason => {}
            other => panic!("expected the refusal {reason:?}, found {other:?}"),
        }
    }
    b.submit(
        reported(|r| {
            capacity(r).devices = vec![device("GPU-a"), device("GPU-b")];
            capacity(r).devices[1].memory_bytes = Some(PositiveU64(1));
            r.agent = Some(RunningRelease {
                version: NonEmptyString("1.2.3".into()),
                sha256: [1; 32],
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
        status.runner.as_mut().unwrap().running_pid = Some(PositiveU32(pid));
        scheduler::report(
            submission::INSTANCE_STATUSES,
            vec![Mutation::Create(Entity::InstanceStatus(status))],
        )
    };
    assert!(matches!(
        b.submit(running(0), |_, _| Ok(())),
        Err(Error::Invalid("expected a positive number"))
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
        Err(Error::Invalid("empty signature"))
    ));
    b.submit(signed("default", Some(vec![1])), |_, _| Ok(()))?;
    b.submit(signed("unsigned", None), |_, _| Ok(()))?;
    Ok(())
}

#[test]
fn a_credential_of_a_user_keeps_its_creation_time() -> Result<()> {
    let (_file, mut e) = File::create("laws-credential");
    let mut b = e.open_block(1, 10)?;
    let credential = |id: &[u8], created_at| WebAuthnCredential {
        id: NonEmptyBytes(id.to_vec()),
        data: NonEmptyBytes(vec![1]),
        label: String::new(),
        created_at,
        last_used_at: None,
    };
    let user = |credentials| User {
        id: 1,
        name: Some(NonEmptyString("lee".into())),
        email: None,
        authentication: UserAuthentication {
            web_authn_id: vec![1],
            credentials,
        },
        password_hash: None,
        status: UserStatus::Active,
        invite: None,
    };
    let update = |credentials, version| {
        vec![Mutation::Update {
            entity: user(credentials).into(),
            version,
        }]
    };
    assert!(matches!(
        fixture(
            &mut b,
            vec![Mutation::Create(user(vec![credential(b"", 5)]).into())]
        ),
        Err(Error::Invalid("empty credential"))
    ));
    fixture(
        &mut b,
        vec![Mutation::Create(user(vec![credential(b"a", 5)]).into())],
    )?;
    assert!(matches!(
        fixture(
            &mut b,
            update(vec![credential(b"b", 6), credential(b"a", 6)], 2)
        ),
        Err(Error::Invalid("credential creation time is fixed"))
    ));
    let mut used = credential(b"a", 5);
    used.data = NonEmptyBytes(vec![2]);
    used.last_used_at = Some(6);
    fixture(&mut b, update(vec![used, credential(b"b", 6)], 2))?;
    fixture(&mut b, update(vec![credential(b"c", 7)], 3))?;
    Ok(())
}
