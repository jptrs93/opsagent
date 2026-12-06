type Deployment@R1 {
    id@1: u64 [key]
    name@2: NonEmptyString
    space_id@3: Space.id
    spec@4: type DeploymentSpec {
        workload@1: type ContainerSpec@C16 {
            source@1: type NixImageBuild {
                repo@1: string
                flake@2: string
                target@3: string
            }@1 | type RemoteImage {
                image@1: string
            }@2
            runtime@2: type ContainerRuntime {
                user@1: string
                env_vars@2: map<string, type LiteralEnv {
                    value@1: string
                }@1 | type SecretEnv {
                    secret@1: SecretRef
                }@2 | type PlainValueEnv {
                    plain_value@1: PlainValueRef
                }@3 | type AssetEnv {
                    asset@2: AssetRef
                }@4 | type AddressEnv@C17 {
                    deployment_id@1: Deployment.id
                    space_id@2: Space.id
                }@5>
                override_command@3: []string
                override_working_dir@4: string
                default_volume@5: type DefaultVolumeMount {
                    container_path@1: string
                    disabled@2: bool
                }
                cross_deployment_mounts@6: []type CrossDeploymentMount@C18 {
                    deployment_id@1: Deployment.id
                    container_path@2: string
                    permission@3: FilePermission
                }
                mounts@7: []type HostMount {
                    host_path@1: string
                    container_path@2: string
                    permission@3: FilePermission
                }
                asset_mounts@8: []type AssetMount {
                    asset@1: AssetRef
                    container_path@2: string
                    permission@3: FilePermission
                }
                dev_shm_size_kb@9: ?PositiveU32
                file_descriptor_limit@10: ?PositiveU32
                issued_tls_mount@11: ?type IssuedTLSMount {
                    container_path@1: string
                    extra_names@2: []string
                    ca_only@3: bool
                }
            }
            version@3: string
            upgrade_strategy@4: enum ContainerUpgradeStrategy {
                Recreate@1
                Rollover@2
            }
            readiness_signal@5: ?type ContainerReadinessSignal {
                timeout_seconds@1: ?PositiveU32
            }
            laws value {
                rollover_needs_readiness@1 {
                    assert upgrade_strategy != Rollover || readiness_signal is present
                }
            }
        }@1
        networking@2: type NetworkingConfig@C19 {
            mode@1: enum NetworkingMode {
                Virtual@1
                Host@2
            }
            port_forwarding@2: []type PortForward {
                protocol@1: enum PortForwardProtocol {
                    Tcp@1
                    Udp@2
                }
                host_port@2: Port
                container_port@3: Port
                ip_filter@4: []type IpFilter {
                    mode@1: enum IpFilterMode {
                        Allow@1
                        Deny@2
                    }
                    prefix@2: IPv4Prefix@1 | IPv6Prefix@2
                }
            }
            ingress@3: []type Ingress {
                hostname@1: string
                listen@2: []type IngressListen {
                    node@1: ?(type AnyNode {
                    }@1 | type SpecificNode@C20 {
                        node_id@1: Node.id
                    }@2)
                    addresses@2: [](IPv4Prefix@1 | IPv6Prefix@2)
                }
                config@3: type TlsPassthroughConfig {
                    host_port@1: ?Port
                    container_port@2: Port
                }@1 | type HttpsConfig {
                    container_port@1: Port
                    path_prefix@2: string
                    strip_prefix@3: bool
                    backend_protocol@4: enum HttpBackendProtocol {
                        H2c@1
                        Http1@2
                    }
                    max_request_body_bytes@5: ?PositiveU64
                    flush_interval_ms@6: ?PositiveU32
                    cert_source@7: ?(type AcmeCertSource {
                        challenge@1: enum AcmeChallenge {
                            Http01@1
                            TlsAlpn01@2
                        }
                    }@1 | type SecretCertSource {
                        secret@1: SecretRef
                    }@2)
                }@2
            }
            laws value {
                port_forwarding_needs_virtual@1 {
                    forbid mode == Host && !port_forwarding.is_empty()
                }
                ingress_needs_virtual@2 {
                    forbid mode == Host && !ingress.is_empty()
                }
            }
        }
    }
    scheduling@5: type Scheduling {
        running@1: bool
        placement@2: type DedicatedNodesScheduling@C21 {
            nodes@1: []Node.id
            laws value {
                exactly_one_node@1 {
                    assert nodes.len() == 1
                }
            }
            laws instance {
                fixed_after_creation@2 on update {
                    immutable (nodes)
                }
            }
        }@1
        restart_generation@3: u32
    }
    // absent: the volume is named by this deployment's id
    volume_id@6: ?u64
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id, volume_id)
        }
    }
    laws entity {
        address_refs_resolve@2 where spec.workload is ContainerSpec c {
            assert none e in c.runtime.env_vars : e is AddressEnv a && (a.deployment_id == id || a.deployment_id->spec.networking.mode != Virtual || a.space_id != a.deployment_id->space_id)
        }
        cross_deployment_mounts_resolve@3 where spec.workload is ContainerSpec c && scheduling.placement is DedicatedNodesScheduling p {
            assert all m in c.runtime.cross_deployment_mounts : m.deployment_id != id && m.deployment_id->scheduling.placement is DedicatedNodesScheduling q && q.nodes.first() == p.nodes.first() && m.deployment_id->spec.workload is ContainerSpec s && !s.runtime.default_volume.disabled
        }
    }
    laws global {
        placement_nodes_are_members@4 where scheduling.placement is DedicatedNodesScheduling p {
            assert all n in p.nodes : n->status in [MemberNormal, MemberUnhealthy, MemberDraining, MemberMissing]
        }
    }
}

laws global deployment_and_scheduling@G2 {
    deployment_identity@1 (a: Deployment, b: Deployment, space: Space) where a.space_id == space.id && b.space_id == space.id && a.id != b.id && a.name == b.name {
        forbid a.scheduling.placement is DedicatedNodesScheduling pa && b.scheduling.placement is DedicatedNodesScheduling pb && pa.nodes.first() == pb.nodes.first()
    }
}
