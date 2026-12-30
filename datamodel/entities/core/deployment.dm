/// A version of a Deployment is in use when it is the current version of the
/// deployment, or an Instance that is not Finalized runs it. A deleted
/// deployment has no current version, and a version of it stays in use until
/// its instances are Finalized.
type Deployment@R1 {
    id@1: u64 [key]
    name@2: DeploymentName
    space_id@3: Space.id
    spec@4: oneof {
        type ContainerSpec@C7 {
            container@1: type Container {
                source@1: oneof {
                    type NixImageBuild@C24 {
                        repo@1: NonEmptyString
                        flake@2: string
                        /// absent: the flake is built with no target stated
                        target@3: ?NixTarget
                        /// the commit to build. absent: none is chosen yet
                        version@4: ?NixCommit
                        laws value {
                            flake_path@1 {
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
                runtime@2: type ContainerRuntime@C25 {
                    /// absent: the user of the image
                    user@1: ?NonEmptyString
                    /// AddressEnv is the primary way to identify a peer. The
                    /// worker derives its stable inbound IPv6 address for
                    /// ordinal zero, even before that peer serves. OwnAddressEnv
                    /// uses this instance's deployment, space and ordinal.
                    env_vars@2: map<EnvKey, oneof {
                        type LiteralEnv {
                            value@1: string
                        }@1
                        type SecretEnv {
                            secret_index@1: u32
                        }@2
                        type PlainValueEnv {
                            plain_value_index@1: u32
                        }@3
                        type AssetEnv {
                            asset_index@1: u32
                        }@4
                        type AddressEnv@C8 {
                            address_index@1: u32
                        }@5
                        type OwnAddressEnv {
                        }@6
                    }>
                    override_command@3: []string
                    /// absent: the working directory of the image
                    override_working_dir@4: ?NonEmptyString
                    /// Where the container mounts the volume of the
                    /// deployment. DefaultPath: /data.
                    default_volume@5: oneof {
                        type NoVolume {
                        }@1
                        type DefaultPath {
                        }@2
                        type AtPath {
                            container_path@1: ContainerPath [redact]
                        }@3
                    } [unredact]
                    cross_deployment_mounts@6: []type CrossDeploymentMount@C9 {
                        volume_index@1: u32
                        container_path@2: ContainerPath
                        permission@3: FilePermission
                        laws value {
                            permission_read_write_or_read_only@1 {
                                assert permission in [ReadWrite, ReadOnly]
                            }
                        }
                    }
                    host_mounts@7: []type HostMount@C26 {
                        host_path@1: HostPath
                        container_path@2: ContainerPath
                        permission@3: FilePermission
                        laws value {
                            permission_read_write_or_read_only@1 {
                                assert permission in [ReadWrite, ReadOnly]
                            }
                        }
                    }
                    asset_mounts@8: []type AssetMount@C27 {
                        asset_index@1: u32
                        container_path@2: ContainerPath
                        permission@3: FilePermission
                        laws value {
                            permission_read_only_or_execute@1 {
                                assert permission in [ReadOnly, ReadExecute]
                            }
                        }
                    }
                    dev_shm_size_bytes@9: ?PositiveU64
                    file_descriptor_limit@10: ?PositiveU32
                    /// What an instance reserves and is limited to. A runtime
                    /// that states none of it states no resources.
                    resources@11: ?type ContainerResources@C40 {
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
                    } [unredact]
                    laws value {
                        command_args_normal@1 {
                            prose "The first element of override_command, the executable, is not empty and has no surrounding white space. Every later element is an argument and is taken as it is."
                        }
                    }
                }
            } [redact]
            upgrade_strategy@2: oneof {
                type Recreate {
                }@1
                type Rollover {
                    readiness_signal@1: ?type ContainerReadinessSignal {
                        timeout_seconds@1: ?PositiveU32
                    }
                }@2
            }
            networking@3: type NetworkingConfig@C10 {
                mode@1: enum NetworkingMode { Virtual@1 | Host@2 }
                port_forwarding@2: []type PortForward@C28 {
                    protocol@1: enum PortForwardProtocol { Tcp@1 | Udp@2 }
                    host_port@2: Port
                    container_port@3: Port
                    ip_filter@4: []type IpFilter@C29 {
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
                /// Applies to virtual workload traffic for this pinned version.
                connects_to@3: []oneof {
                    type DeploymentTarget {
                        deployment_id@1: Deployment.id
                    }@1
                    type OwnSpace {
                    }@2
                }
                laws value {
                    explicit_dependencies@4 {
                        prose "The list is empty for host networking. Entries are distinct. OwnSpace covers every current and future virtual deployment in this space. Empty permits no connections to other deployments."
                    }
                    port_forwarding_needs_virtual@1 {
                        forbid mode == Host && !port_forwarding.is_empty()
                    }
                    port_forwards_distinct@3 {
                        prose "No two entries of port_forwarding have the same protocol and host_port."
                    }
                }
            }
            /// The service account the workload acts on the cluster as. With
            /// none, the workload is given no session. A write of a deployment
            /// whose saved or stated spec names an account needs run_as on it.
            service_account@4: ?ServiceAccountRef
            /// Allows the privilege check without disclosing host paths.
            uses_host_mounts@5: bool
            /// Authorised origin and verification policy for the private input.
            source_ref@6: SourceRef
            /// Digest of the exact executable artifact when available.
            artifact_sha256@7: ?[32]u8
            /// Evidence for the exact input under SignedInput.
            input_signature@8: ?[64]u8
            /// Digest of the canonical source input checked against the private partition.
            input_digest@9: [32]u8
            laws value {
                host_mounts_disclosed@3 {
                    assert uses_host_mounts == (container.runtime.host_mounts.len() > 0)
                }
                readiness_env_key_reserved@1 {
                    forbid upgrade_strategy is Rollover && container.runtime.env_vars.contains_key("OPENDEPLOY_READINESS_SOCK_PATH")
                }
                /// A rollover runs two instances at once, and a device is held
                /// by one.
                devices_need_recreate@2 {
                    prose "A ContainerSpec whose container states a device states the upgrade strategy Recreate."
                }
            }
        }@1
    }
    scheduling@5: type Scheduling@C33 {
        running@1: bool
        /// Dynamic placement selects an eligible worker at assignment time.
        /// Moving a replica creates a new Instance with its own immutable node.
        placement@2: oneof {
            type DedicatedNodesScheduling@C12 {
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
            type DynamicScheduling {
            }@2
        }
        restart_generation@3: u32
        laws instance {
            placement_kind_fixed@3 on update {
                prose "Changing between dedicated and dynamic placement requires a new deployment."
            }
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
    /// The signed, exact requests for this version. Each private use is
    /// a zero-based index in the corresponding list. Visit env_vars in
    /// canonical EnvKey order, then cross_deployment_mounts and asset_mounts
    /// in list order. Assign each distinct target the next index at first
    /// use. ID substitution during a move never renumbers these slots.
    dependencies@7: type DeploymentDependencies@C63 {
        secrets@1: []SecretRef
        plain_values@2: []PlainValueRef
        assets@3: []AssetRef
        /// A pinned configuration can still need the stable peer address
        /// after the peer was removed from the current projection.
        addresses@4: []type DeploymentAddress@C64 {
            deployment_id@1: Deployment.id
            space_id@2: Space.id
        }
        volumes@5: []type DeploymentVolume@C65 {
            deployment_id@1: Deployment.id
        }
    }
    laws value {
        exact_dependencies@40 {
            prose "Each dependency list is distinct. Each index is within its typed list. First uses are consecutive from zero in canonical traversal order and consume the entire list. A literal or own address has no dependency."
        }
        own_address_needs_virtual@1 where spec is ContainerSpec c {
            forbid c.networking.mode == Host && (any e in c.container.runtime.env_vars : e is OwnAddressEnv)
        }
        running_needs_version@2 {
            forbid scheduling.running && spec is ContainerSpec c && (c.container.source is NixImageBuild n && n.version is absent || c.container.source is RemoteImage r && r.version is absent)
        }
        protected_host_paths_reserved@4 {
            prose "No host mount is of a protected path of a node, of a path under one or of a parent of one."
        }
    }
    laws instance {
        fixed_after_creation@5 on update {
            immutable (name, space_id, volume_id)
        }
        /// The instances of the deployment need not have ended.
        delete_needs_stopped@6 on delete {
            forbid before.scheduling.running
        }
        volume_from_move@24 on create {
            prose "A created Deployment states no volume_id. The clone of a move has the volume of its source: the volume_id of the source when it is present, the id of the source otherwise."
        }
    }
    laws entity {
        deployment_identity@7 {
            prose "Within a space each deployment has a unique DNS label derived from its name as specified by DeploymentName."
        }
        address_refs_resolve@8 {
            prose "An AddressEnv names another virtual deployment and its actual space. An unchanged reference may survive deletion as an unresolved dependency."
        }
        dynamic_storage@29 where scheduling.placement is DynamicScheduling {
            prose "The initial dynamic placement form requires a stateless workload with no host or deployment volume mounts and no default volume."
        }
        cross_deployment_mounts_resolve@9 where scheduling.placement is DedicatedNodesScheduling p {
            assert all m in dependencies.volumes : m.deployment_id != id && m.deployment_id->scheduling.placement is DedicatedNodesScheduling q && q.nodes.first() == p.nodes.first() && m.deployment_id->spec is ContainerSpec s && !(s.container.runtime.default_volume is NoVolume)
        }
        address_refs_in_reach@10 {
            prose "Each AddressEnv must be covered by connects_to. OwnAddressEnv needs no entry. Supplying an address grants no connectivity."
        }
        mount_sources_in_reach@11 {
            prose "Every cross-deployment mount names a deployment in the space of this deployment or in the default space."
        }
        volume_held_once@12 {
            prose "No two deployments have the same volume: volume_id when it is present, the id otherwise."
        }
        host_port_forwarded_once@13 {
            prose "No two deployments on a node forward the same host port of a protocol."
        }
    }
    laws global {
        declared_peers@25 on change {
            prose "A new exact dependency names another live virtual deployment. Each assigned version retains its own declarations. A missing peer is unreachable. A connection to another space also requires a current matching NetworkPolicy in that destination space."
        }
        local_account@26 {
            prose "A space service account belongs to the deployment space. A cluster service account can be used in any space."
        }
        authorised_origin@27 on change {
            prose "For a new or changed executable input the source pin names the current version available to this space. The repository or image must exactly match its origin. Revalidate availability before every new assignment or fetch. Retain the definition and exact input for audit after withdrawal."
        }
        signed_input@28 on change {
            prose "A running specification using SignedInput requires a valid signature by a listed key over the selected immutable input. A mutable image tag alone is insufficient. A remote image requires the exact artifact digest before execution."
        }
        placement_nodes_are_members@19 where scheduling.placement is DedicatedNodesScheduling p {
            assert all n in p.nodes : n->capabilities.containers is present && n->status in [MemberActive, MemberDraining]
        }
        stopped_after_write_on_draining_node@20 on change {
            prose "Creating or updating a dedicated Deployment whose node is draining requires the written deployment to be stopped."
        }
        pinned_values_in_reach@21 {
            prose "Every secret, plain value and asset the spec pins is in the space of this deployment or in the default space."
        }
        /// The total capacity the node states at the time of the write. What
        /// runs on the node is not read, and an instance that does not fit
        /// when it is scheduled is Pending. An update that leaves the
        /// resources as they were is not checked, so a deployment on a node
        /// whose capacity fell can be stopped.
        resources_within_node_capacity@22 on change {
            prose "For dedicated placement, creating a Deployment that states resources, or updating one so that they change, requires each to be no greater than the capacity its node states: memory_bytes its memory, cpu_millis 1000 times its CPUs, and the count of a kind its devices of the kind. A node that states no capacity takes no deployment that states resources."
        }
        delete_needs_unnamed@23 on delete {
            prose "A Deployment cannot be deleted while a mount, Ingress, destination policy, SpaceGrant or SpaceGrantTemplate names it. An external policy source, an address, a connectivity declaration or a surviving instance does not prevent deletion. A dangling connectivity reference permits nothing."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a Deployment requires deployment.view. Creating one requires deployment.write. Updating one requires deployment.view and deployment.write. Deleting one requires deployment.view and deployment.delete."
        }
        host_features@2 {
            prose "Creating or updating a Deployment requires the permission of each host feature it uses: deployment.use_host_mounts for a host mount, deployment.use_host_network for the Host networking mode, and outside that mode deployment.use_privileged_ports for a host port below 1024 in a port forward. An update requires them for the features of the stored deployment as well."
        }
        use_source@6 on change {
            prose "Creating a deployment or writing a running version requires source.use and current availability for its source in the deployment space. A change of executable input also requires source.use. Stopping or deleting it remains possible after withdrawal."
        }
        runs_as@3 {
            prose "Creating or updating a Deployment requires service_account.run_as for a local account or cluster_service_account.run_as for a cluster account. Check both the stored and proposed accounts on update. Deleting a deployment that uses a cluster account also requires cluster_service_account.run_as."
        }
        pins@4 on change {
            prose "Creating or updating a Deployment requires the view permission for every file pinned by the proposed spec, including unchanged pins. Each Secret requires secret.view, each PlainValue requires plain_value.view and each Asset requires asset.view. Pinning requires no secret.reveal. Removing a pin requires no permission on the removed file."
        }
        mounts@5 on change {
            prose "Creating or updating a Deployment requires deployment.write on every deployment named by a cross-deployment mount of the proposed spec, including unchanged mounts. Removing a mount requires no permission on the removed deployment."
        }
    }
}

laws global deployment_and_scheduling@G2 {
    placements_allowed@1 {
        prose "A placement requires RunDeployments on its worker for the deployment space. Each host feature requiring the author's deployment permission also requires the corresponding node capability, including a privileged ingress port. For each capability at least one enabled NodeAccessPolicy must allow it and none may deny it. Check dedicated targets and each serving, standby and draining assignment against their own pinned requirements. A policy change must leave them covered."
    }
    published_hostnames_allowed@2 {
        prose "Every Ingress hostname matches a DomainAllocation for the target space after the write. Releasing an allocation requires withdrawing or covering each affected publication in the same resulting state."
    }
    listeners_not_reserved@3 {
        prose "No port forward or Ingress claims a listener that the cluster settings hold on its node. No TCP port forward and Ingress claim the same port on a node."
    }
}
