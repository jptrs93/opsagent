/// A version of a Deployment is in use when it is the current version of the
/// deployment, or an Instance that is not Finalized runs it. A deleted
/// deployment has no current version, and a version of it stays in use until
/// its instances are Finalized.
type Deployment@R1 {
    id@1: u64 [key]
    name@2: NonEmptyString
    space_id@3: Space.id
    spec@4: type DeploymentSpec@C59 {
        workload@1: oneof {
            type ContainerSpec@C16 {
                reserve @3, @5
                source@1: oneof {
                    type NixImageBuild@C39 {
                        repo@1: NonEmptyString
                        flake@2: string
                        /// absent: the flake is built with no target stated
                        target@3: ?NixTarget
                        /// the commit to build. absent: none is chosen yet
                        version@4: ?NixCommit
                        laws value {
                            reserve @1, @3
                            flake_path@2 {
                                prose "flake is a clean path relative to the repository, with no NUL and no line break, whose last component is flake.nix."
                            }
                        }
                    }@1
                    type RemoteImage {
                        image@1: NonEmptyString
                        /// the version of the image to run. absent: none is
                        /// chosen yet
                        version@2: ?NonEmptyString
                    }@2
                }
                runtime@2: type ContainerRuntime@C41 {
                    /// absent: the user of the image
                    user@1: ?NonEmptyString
                    env_vars@2: map<EnvKey, oneof {
                        type LiteralEnv {
                            value@1: string
                        }@1
                        type SecretEnv {
                            secret@1: SecretRef
                        }@2
                        type PlainValueEnv {
                            plain_value@1: PlainValueRef
                        }@3
                        type AssetEnv {
                            asset@2: AssetRef
                        }@4
                        type AddressEnv@C17 {
                            deployment_id@1: Deployment.id
                            space_id@2: Space.id
                        }@5
                    }>
                    override_command@3: []string
                    /// absent: the working directory of the image
                    override_working_dir@4: ?NonEmptyString
                    default_volume@5: type DefaultVolumeMount@C42 {
                        container_path@1: string
                        disabled@2: bool
                        laws value {
                            container_path_clean@1 {
                                prose "container_path is empty, which is the default path, or a path as ContainerPath states it."
                            }
                        }
                    }
                    cross_deployment_mounts@6: []type CrossDeploymentMount@C18 {
                        deployment_id@1: Deployment.id
                        container_path@2: ContainerPath
                        permission@3: FilePermission
                        laws value {
                            permission_read_write_or_read_only@1 {
                                assert permission in [ReadWrite, ReadOnly]
                            }
                        }
                    }
                    host_mounts@7: []type HostMount@C43 {
                        host_path@1: HostPath
                        container_path@2: ContainerPath
                        permission@3: FilePermission
                        laws value {
                            permission_read_write_or_read_only@1 {
                                assert permission in [ReadWrite, ReadOnly]
                            }
                        }
                    }
                    asset_mounts@8: []type AssetMount@C44 {
                        asset@1: AssetRef
                        container_path@2: ContainerPath
                        permission@3: FilePermission
                        laws value {
                            permission_read_only_or_execute@1 {
                                assert permission in [ReadOnly, ReadExecute]
                            }
                        }
                    }
                    dev_shm_size_kb@9: ?PositiveU32
                    file_descriptor_limit@10: ?PositiveU32
                    /// What an instance reserves and is limited to. A runtime
                    /// that states none of it states no resources.
                    resources@12: ?type ContainerResources@C60 {
                        /// the reservation, which is also the limit
                        memory_bytes@1: ?PositiveU64
                        /// the reservation, in thousandths of a CPU
                        cpu_millis@2: ?PositiveU32
                        /// the hard limit, in thousandths of a CPU
                        cpu_limit_millis@3: ?PositiveU32
                        devices@4: []type DeviceRequest {
                            kind@1: DeviceKind
                            count@2: PositiveU32
                        }
                        laws value {
                            states_a_resource@1 {
                                prose "memory_bytes, cpu_millis or cpu_limit_millis is present, or devices is not empty."
                            }
                            memory_at_least_4_mib@2 {
                                prose "memory_bytes is absent or at least 4194304."
                            }
                            cpu_limit_at_least_reservation@3 {
                                prose "A cpu_limit_millis stated together with cpu_millis is at least cpu_millis."
                            }
                            devices_sorted_unique@4 {
                                prose "devices are in ascending order of kind, and no kind is there twice."
                            }
                        }
                    }
                    laws value {
                        command_args_normal@1 {
                            prose "The first element of override_command, the executable, is not empty and has no surrounding white space. Every later element is an argument and is taken as it is."
                        }
                    }
                }
                upgrade_strategy@4: oneof {
                    type Recreate {
                    }@1
                    type Rollover {
                        readiness_signal@1: ?type ContainerReadinessSignal {
                            timeout_seconds@1: ?PositiveU32
                        }
                    }@2
                }
                laws value {
                    reserve @2, @4
                    readiness_env_key_reserved@3 {
                        forbid upgrade_strategy is Rollover && runtime.env_vars.contains_key("OPENDEPLOY_READINESS_SOCK_PATH")
                    }
                    /// A rollover runs two instances at once, and a device is held
                    /// by one.
                    devices_need_recreate@5 {
                        prose "A spec whose runtime states a device states the upgrade strategy Recreate."
                    }
                }
            }@1
        }
        networking@2: type NetworkingConfig@C19 {
            mode@1: enum NetworkingMode { Virtual@1 | Host@2 }
            port_forwarding@2: []type PortForward@C46 {
                protocol@1: enum PortForwardProtocol { Tcp@1 | Udp@2 }
                host_port@2: Port
                container_port@3: Port
                ip_filter@4: []type IpFilter@C47 {
                    mode@1: enum IpFilterMode { Allow@1 | Deny@2 }
                    prefix@2: oneof { IPv4Prefix@1 | IPv6Prefix@2 }
                    laws value {
                        deny_not_supported@1 {
                            forbid mode == Deny
                        }
                    }
                }
                laws value {
                    ip_filter_distinct@1 {
                        prose "No entry of ip_filter is there twice."
                    }
                }
            }
            ingress@3: []type Ingress {
                hostname@1: Hostname
                listen@2: []type IngressListen@C48 {
                    node@1: ?oneof {
                        type AnyNode {
                        }@1
                        type SpecificNode@C20 {
                            node_id@1: Node.id
                        }@2
                    }
                    addresses@2: []oneof { IPv4Prefix@1 | IPv6Prefix@2 }
                    laws value {
                        addresses_distinct@1 {
                            prose "No entry of addresses is there twice."
                        }
                    }
                }
                config@3: oneof {
                    type TlsPassthroughConfig@C49 {
                        host_port@1: ?Port
                        container_port@2: Port
                        laws value {
                            host_port_not_reserved@1 {
                                forbid host_port == 53 || host_port == 80
                            }
                        }
                    }@1
                    type HttpsConfig@C50 {
                        container_port@1: Port
                        path_prefix@2: string
                        strip_prefix@3: bool
                        backend_protocol@4: enum HttpBackendProtocol { H2c@1 | Http1@2 }
                        max_request_body_bytes@5: ?PositiveU64
                        flush_interval_ms@6: ?PositiveU32
                        cert_source@7: ?oneof {
                            type AcmeCertSource {
                                challenge@1: enum AcmeChallenge { Http01@1 | TlsAlpn01@2 }
                            }@1
                            type SecretCertSource {
                                secret@1: SecretRef
                            }@2
                        }
                        laws value {
                            path_prefix_normal@1 {
                                prose "path_prefix is /, or a clean absolute path with no trailing slash, query, fragment, backslash, white space or control character."
                            }
                        }
                    }@2
                }
            }
            laws value {
                port_forwarding_needs_virtual@1 {
                    forbid mode == Host && !port_forwarding.is_empty()
                }
                ingress_needs_virtual@2 {
                    forbid mode == Host && !ingress.is_empty()
                }
                port_forwards_distinct@3 {
                    prose "No two entries of port_forwarding have the same protocol and host_port."
                }
                passthrough_routes_distinct@4 {
                    prose "No two passthrough routes have the same hostname and host port."
                }
                https_routes_distinct@5 {
                    prose "No two HTTPS routes have the same hostname and path prefix."
                }
                one_kind_per_hostname@6 {
                    prose "No hostname is both an HTTPS route and a passthrough route on port 443."
                }
                acme_method_per_hostname@7 {
                    prose "The HTTPS routes of a hostname that obtain a certificate by ACME state the same challenge."
                }
            }
        }
        /// The service account the workload acts on the cluster as. With
        /// none, the workload is given no session. A write of a deployment
        /// whose saved or stated spec names an account needs run_as on it.
        service_account@3: ?ServiceAccount.id
    }
    scheduling@5: type Scheduling@C51 {
        running@1: bool
        placement@2: oneof {
            type DedicatedNodesScheduling@C21 {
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
        }
        restart_generation@3: u32
        laws instance {
            restart_moves_by_one@1 on update {
                assert after.restart_generation == before.restart_generation || after.restart_generation == before.restart_generation + 1
            }
            restart_needs_running@2 on update {
                forbid after.restart_generation != before.restart_generation && !before.running
            }
        }
    }
    /// absent: the volume is named by this deployment's id
    volume_id@6: ?u64
    laws value {
        reserve @25
        running_needs_version@5 {
            forbid scheduling.running && spec.workload is ContainerSpec c && (c.source is NixImageBuild n && n.version is absent || c.source is RemoteImage r && r.version is absent)
        }
        listen_node_is_own_node@7 {
            prose "Every ingress listen selector that names a node names the node of the placement."
        }
        protected_host_paths_reserved@24 {
            prose "No host mount is of a protected path of a node, of a path under one or of a parent of one."
        }
    }
    laws instance {
        reserve @10
        fixed_after_creation@1 on update {
            immutable (name, space_id, volume_id)
        }
        /// The instances of the deployment need not have ended.
        delete_needs_stopped@27 on delete {
            forbid before.scheduling.running
        }
    }
    laws entity {
        address_refs_resolve@2 where spec.workload is ContainerSpec c {
            assert none e in c.runtime.env_vars : e is AddressEnv a && (a.deployment_id == id || a.deployment_id->spec.networking.mode != Virtual || a.space_id != a.deployment_id->space_id)
        }
        cross_deployment_mounts_resolve@3 where spec.workload is ContainerSpec c && scheduling.placement is DedicatedNodesScheduling p {
            assert all m in c.runtime.cross_deployment_mounts : m.deployment_id != id && m.deployment_id->scheduling.placement is DedicatedNodesScheduling q && q.nodes.first() == p.nodes.first() && m.deployment_id->spec.workload is ContainerSpec s && !s.runtime.default_volume.disabled
        }
        address_refs_in_reach@11 {
            prose "Every address reference names a deployment in the space of this deployment or in the default space."
        }
        mount_sources_in_reach@12 {
            prose "Every cross-deployment mount names a deployment in the space of this deployment or in the default space."
        }
        volume_held_once@13 {
            prose "No two deployments have the same volume: volume_id when it is present, the id otherwise."
        }
        host_port_forwarded_once@14 {
            prose "No two deployments on a node forward the same host port of a protocol."
        }
        forward_and_ingress_ports_disjoint@15 {
            prose "No port on a node is claimed by both a TCP port forward and an ingress route."
        }
        route_claimed_once@16 {
            prose "No two deployments on a node state an HTTPS route with the same hostname and path prefix, or a passthrough route with the same hostname and host port."
        }
        one_kind_per_hostname_on_node@17 {
            prose "No hostname is an HTTPS route of one deployment and a passthrough route of another on the same port of a node."
        }
        cert_source_per_hostname@18 {
            prose "The HTTPS routes of a hostname on a node state the same certificate source."
        }
        acme_method_per_hostname_in_cluster@19 {
            prose "Every route of a hostname that obtains a certificate by ACME states the same challenge, in every deployment."
        }
    }
    laws global {
        placement_nodes_are_members@4 where scheduling.placement is DedicatedNodesScheduling p {
            assert all n in p.nodes : n->status in [MemberNormal, MemberUnhealthy, MemberDraining, MemberMissing]
        }
        stopped_after_write_on_draining_node@21 on change {
            prose "Creating or updating a Deployment whose node is draining requires the written deployment to be stopped."
        }
        pinned_values_in_reach@22 {
            prose "Every secret, plain value and asset the spec pins is in the space of this deployment or in the default space."
        }
        /// The total capacity the node states at the time of the write. What
        /// runs on the node is not read, and an instance that does not fit
        /// when it is scheduled is Pending. An update that leaves the
        /// resources as they were is not checked, so a deployment on a node
        /// whose capacity fell can be stopped.
        resources_within_node_capacity@26 on change {
            prose "Creating a Deployment that states resources, or updating one so that they change, requires each to be no greater than the capacity its node states: memory_bytes its memory, cpu_millis 1000 times its CPUs, and the count of a kind its devices of the kind. A node that states no capacity takes no deployment that states resources."
        }
        delete_needs_unnamed@28 on delete {
            prose "A Deployment cannot be deleted while another Deployment names it in an address reference or in a cross-deployment mount, or while a NetworkPolicy, an AuthzGrant or an AuthzGrantTemplate names it. An Instance of it that has not ended does not stop the delete."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a Deployment requires deployment.view. Creating one requires deployment.write. Updating one requires deployment.view and deployment.write. Deleting one requires deployment.view and deployment.delete."
        }
        host_features@2 {
            prose "Creating or updating a Deployment requires the permission of each host feature it uses: deployment.use_host_mounts for a host mount, deployment.use_host_network for the Host networking mode, and outside that mode deployment.use_privileged_ports for a host port below 1024 in a port forward or in a TLS passthrough route other than 443. An update requires them for the features of the stored deployment as well."
        }
        runs_as@3 {
            prose "Creating or updating a Deployment that names a ServiceAccount requires service_account.run_as on that account. An update requires it for the account of the stored deployment as well."
        }
        new_pins@4 {
            prose "Pinning a file in a Deployment requires the view permission of its kind: secret.view for a Secret, plain_value.view for a PlainValue and asset.view for an Asset. A file that the stored deployment pins, at any version, requires nothing."
        }
    }
}

laws global deployment_and_scheduling@G2 {
    deployment_identity@1 (a: Deployment, b: Deployment, space: Space) where a.space_id == space.id && b.space_id == space.id && a.id != b.id {
        forbid a.name == b.name
    }
    placements_allowed@2 {
        prose "The node access policies allow the node of each deployment to run the space of the deployment."
    }
    published_hostnames_allowed@3 {
        prose "The space domain policies allow the space of each deployment every hostname its ingress states, in each version in use."
    }
    listeners_not_reserved@4 {
        prose "No port forward and no ingress route of a deployment claims a listener that the cluster settings hold on its node."
    }
}
