/// A worker joins by enrolment. Genesis and a signed ControlRecord can
/// admit a control-only member directly. A control member can also be
/// an existing worker. See docs/engineering/api.md, Node enrolment.
///
/// - The request is a write of the operation of enrolment requests,
/// authored by the node invite whose link the machine followed. It states
/// the node whole, in the status EnrollmentRequested.
/// - identifier is the SHA-256 of the public key of the node, so no other
/// machine can ask for it, and it is unique.
/// - A user accepts a request, which names the node, states the time it was
/// enrolled and makes it a member, or rejects it, which leaves it
/// EnrollmentCancelled for good. Each is an update of the node through the
/// one write.
/// - Health and connectivity are observations. Losing contact does not
/// change membership, placement eligibility or draining status.
/// - reported holds the machine's own facts, including which key material
/// it can use locally. The node writes these when they differ from its
/// projection. It keeps the previous value for a hardware or network fact
/// it cannot read. It withdraws its key material report if it cannot check
/// the store. Usage belongs in metrics, release, proxy and profile outcomes
/// in reported.NodeReportedStatus and connectivity in
/// reported.NodeObservedStatus.
/// - A device is listed once, by its kind and the stable id its vendor gives
/// it, so an index that changes after a restart is no change. The count of
/// a kind is the number of its devices.
/// - The installer reads architecture and capacity for worker enrolment.
/// A control-only member has no worker capacity requirement.
/// - capabilities is what the node is equipped to run, and is fixed when
/// the node is admitted. containers makes the node a worker: workloads are
/// placed on it, and it runs the container runtime and the proxy. A
/// control-only member has no capability. Primary and keeper membership
/// come from the current ControlStatement alone.
/// - release pins the release a member runs, whatever its capabilities: the
/// Rust agent and its Go reconciler, which the node installs together and
/// restarts into. A member with no release runs what it was installed
/// with. release.time is when the write stated the release.
/// - reported.release names the running Rust binary. external_time is when
/// an installer that ran on the machine put that binary there. The node
/// states it while it runs that install, and states none once it runs a
/// release it installed from the state.
/// - A node installs the stated release once release.time is greater than
/// reported.release.external_time. Until then it keeps the external install
/// and reconciles everything else.
/// - capabilities.containers.proxy is the release whose reconciler binary
/// supplies the proxy container image. A change of it restarts the proxy
/// and leaves the agent, and a change of release leaves the proxy running.
/// With none, the node runs the proxy of the release it runs. Enrollment
/// requests state no release and no proxy.
/// - profile is the configuration the node applies to its machine: a shared
/// NodeProfile the node references by id and version, or one stated inline.
/// An inline profile has the shape of a NodeProfile without the id and the
/// name. A write that updates a shared profile updates every node that
/// references it, so the version of a node covers its profile. With none,
/// the node configures nothing beyond itself. A member applies its profile
/// whatever its capabilities.
/// - Whether the node runs the release and the proxy and applied the
/// profile is in its reported status, which names the version of this
/// entity it is of.
type Node@R3 {
    id@1: u64 [key]
    status@2: enum NodeLifecycleStatus {
        EnrollmentRequested@1
        EnrollmentCancelled@2
        MemberActive@3
        MemberDraining@4
        MemberEvicted@5
    }
    operator@3: type NodeOperator {
        name@1: Label
        enrolled_time@2: ?i64
    }
    reported@4: type NodeReported {
        identifier@1: string
        underlay_address@2: oneof { IPv4Address@1 | IPv6Address@2 }
        wg_public_key@3: string
        host_addresses@4: []oneof { IPv4Address@1 | IPv6Address@2 }
        architecture@5: ?enum CpuArchitecture { Amd64@1 | Arm64@2 }
        capacity@6: ?type NodeCapacity@C37 {
            /// the logical CPUs online
            cpu_count@1: PositiveU32
            /// MemTotal of /proc/meminfo
            memory_bytes@2: PositiveU64
            /// the size of the filesystem that holds the data directory
            disk_bytes@3: PositiveU64
            devices@4: []type NodeDevice {
                kind@1: DeviceKind
                /// the UUID of an NVIDIA GPU
                id@2: NonEmptyString
                model@3: NonEmptyString
                /// absent when the node cannot read it
                memory_bytes@4: ?PositiveU64
            }
            laws value {
                devices_sorted_unique@1 {
                    prose "devices are in ascending order of kind and then id, and no kind and id are there twice."
                }
            }
        }
        /// the release of the agent that runs
        release@7: ?type RunningRelease {
            version@1: NonEmptyString
            /// of the binary that runs
            sha256@2: [32]u8
            /// when an installer that ran on the machine installed this
            /// binary, in milliseconds; absent on a release the node
            /// installed from the state
            external_time@3: ?i64
        }
        /// The complete inventory of locally usable material, by ID only.
        /// Absent on enrolment, before a successful check and on a node
        /// with neither duties nor material. A holder that checked its
        /// store and found nothing reports four empty lists.
        key_material@8: ?type KeyMaterialStatus@C57 {
            /// Locally usable PrimaryMaster and Keeper slots for this node.
            machine_slots@1: []SecretKeyslot.id
            /// Standard custody. Each ID names an established key held locally.
            private_keys@2: []CustodialKey.id
            /// Every primary replica needs its side of every live TDH2a
            /// pair. Custodian shares require a separate assignment.
            primary_shares@3: []CustodianPair.id
            custodian_shares@4: []CustodianPair.id
            laws value {
                sorted_unique@1 {
                    prose "Each list holds its IDs in strictly increasing order."
                }
            }
        } [redact]
    }
    /// the invite whose link the request of the node followed
    invite@5: ?NodeInvite.id
    /// The agent and the reconciler of one release. The two hashes pin its
    /// binaries of the architecture of the node.
    release@6: ?type NodeRelease@C66 {
        version@1: NonEmptyString
        agent_sha256@2: [32]u8
        reconciler_sha256@3: [32]u8
        /// when the write stated this release, in milliseconds, by the
        /// clock of its author
        time@4: i64
        laws value {
            release_version@1 {
                prose "version starts with an ASCII letter or digit and holds ASCII letters, digits, '+', '-', '.' and '_' alone."
            }
        }
    }
    profile@7: ?oneof {
        type NodeProfileReference@C68 {
            profile_id@1: NodeProfile.id
            /// the version of the profile, which is its current version
            version@2: PositiveU32
        }@1
        type InlineNodeProfile {
            ssh@3: ?NodeProfile.SshServer [redact]
            sudo@4: ?NodeProfile.Sudo [redact]
        }@2
    }
    /// Public key for node-authored events and mint offers. A verifier
    /// uses the key from the accepted node history. Certificate renewal
    /// preserves it. The node generates the signing key separately from
    /// its transport credentials and any custody material.
    signing_public_key@8: NonEmptyBytes
    capabilities@9: type NodeCapabilities {
        /// The node runs containers and the proxy that serves them.
        containers@1: ?type ContainerCapability {
            proxy@1: ?type ProxyRelease@C67 {
                version@1: NonEmptyString
                /// of the reconciler binary of that release, of the
                /// architecture of the node
                sha256@2: [32]u8
                laws value {
                    release_version@1 {
                        prose "version starts with an ASCII letter or digit and holds ASCII letters, digits, '+', '-', '.' and '_' alone."
                    }
                }
            }
        }
    }
    laws value {
        enrollment_is_worker@2 {
            forbid status == EnrollmentRequested && capabilities.containers is absent
        }
        control_only@3 where capabilities.containers is absent {
            assert invite is absent
            assert status in [MemberActive, MemberEvicted]
        }
        one_reconciler_of_a_release@9 {
            forbid release is NodeRelease r && capabilities.containers?.proxy is NodeCapabilities.ContainerCapability.ProxyRelease p && p.version == r.version && p.sha256 != r.reconciler_sha256
        }
    }
    laws instance {
        capabilities_fixed@4 on update {
            forbid (before.capabilities.containers is present) != (after.capabilities.containers is present)
        }
        release_needs_current_time@10 on change {
            prose "Stating a new value of release requires release.time to be within 300000 milliseconds of the time of the block that holds the write."
        }
        signing_identity@7 on update {
            immutable (signing_public_key)
        }
    }
    laws entity {
        node_name@5 {
            unique (operator.name)
        }
        node_identifier@6 {
            unique (reported.identifier)
        }
    }
    laws global {
        primary_not_drained@1 {
            prose "Keep the current leader and standbys active. Remove a node from control before draining or evicting it. Evict a departing control-only member in the same control change. A departing worker retains its worker membership."
        }
        profile_reference_current@11 {
            prose "Every Node that references a NodeProfile states the current version of that profile."
        }
        membership@8 {
            prose "An active node with no capability must be the leader or a standby in the current control statement. Admission binds the new node ID and signing key to the statement and verifies the machine identity. This path creates no worker, grant or custody assignment."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing or updating a Node requires node.view or deployment.view in at least one space allowed to run on that node. A deployment.view grant for an exact deployment counts in its space. Both decisions use effective permissions after denies. A client viewer receives reported.key_material only with cluster.view."
        }
        changes@2 on update {
            prose "Control-only admission and removal follow ControlRecord. For ordinary worker writes accepting or rejecting an enrolment request requires node.enrol. Evicting a worker requires node.evict. Any other update requires node.update. Changing its release or the proxy of its containers capability also requires node.upgrade. Changing its profile also requires cluster.configure."
        }
    }
}
