import "control"

/// A worker joins by enrolment. A control decision admits a control-only
/// member directly: the System.ApplyControl write that makes its principal
/// the leader or a standby creates the node. The leader or a standby can
/// also be an existing worker. See docs/engineering/api.md, Node enrolment.
///
/// - The request is a write of the operation of enrolment requests,
/// authored by the node invite whose link the machine followed. It states
/// the node whole, in the status EnrollmentRequested.
/// - A machine holds one seed and derives its signing, TLS and WireGuard
/// keys from it. The three public halves are fixed for the life of the
/// node. reported.tls_key_fingerprint is the SHA-256 of the TLS public key
/// in DER SubjectPublicKeyInfo and serves to recognise a connection.
/// - enrollment_signature is by signing_key over the SHA-256 of
/// OpenDeploy/node-enrolment/v1, the cluster ID, the big-endian u64 ID of
/// the invite, the canonical signing_key, the TLS key fingerprint and the
/// WireGuard public key. The operator compares the fingerprint of the
/// signing key, so one comparison vouches for all three keys.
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
/// control-only member has no capability. The control state names the
/// principals of the leader and the standbys, which run the secret guard.
/// - principal_id binds a member to the live control principal that has its
/// signing key. The binding is one-to-one and follows the key: a control
/// decision that creates, deletes or re-keys the principal updates the node
/// in the same write, and the write that makes a node a member or evicts it
/// states the binding. The leader sets it: a proposal states principal_id
/// as the state holds it, the stored mutation states the result, and a
/// verifier reverses that before it checks the proof of the author. Only a
/// bound node can serve an assignment or an entitlement of its principal.
/// Enrolment grants no control role and no custody.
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
        tls_key_fingerprint@1: [32]u8
        underlay_address@2: oneof { IPv4Address@1 | IPv6Address@2 }
        wg_public_key@3: [32]u8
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
                id@2: DeviceId
                model@3: DeviceModel
                /// absent when the node cannot read it
                memory_bytes@4: ?PositiveU64
            }
            laws value {
                devices_sorted_unique@1 {
                    prose "devices are in ascending order of kind and then id, and no kind and id are there twice."
                }
                devices_max@2 {
                    assert devices.len() <= 64
                }
            }
        }
        /// the release of the agent that runs
        release@7: ?type RunningRelease {
            version@1: SoftwareVersion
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
        /// store and found nothing reports four empty lists. A node states
        /// it in its own Cluster.NodeReport, the node of the leader included.
        /// Under TDH2a a custody write of the leader also keeps the
        /// leader shares of the leader's own node.
        key_material@8: ?type KeyMaterialStatus@C57 {
            /// The guard versions this node holds in its local store.
            guard_keys@1: []GuardKey.id
            /// Standard custody. Each ID names an established key held locally.
            private_keys@2: []CustodialKey.id
            /// The leader and each standby need the leader share of every
            /// live TDH2a pair. A custodian share requires an entitlement.
            leader_shares@3: []CustodianPair.id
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
    /// preserves it.
    signing_key@8: NodeSigningKey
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
    /// Present on a node that followed an invite, and fixed from its request.
    enrollment_signature@10: ?[64]u8
    /// The live control principal that has signing_key, on a member.
    principal_id@11: ?control.ControlPrincipal.id
    laws value {
        enrollment_signed@15 {
            assert (invite is present) == (enrollment_signature is present)
        }
        enrollment_is_worker@2 {
            forbid status == EnrollmentRequested && capabilities.containers is absent
        }
        control_only@3 where capabilities.containers is absent {
            assert invite is absent
            assert status in [MemberActive, MemberEvicted]
        }
        host_addresses_max@13 {
            assert reported.host_addresses.len() <= 256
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
            prose "signing_key, reported.tls_key_fingerprint, reported.wg_public_key, invite and enrollment_signature are fixed. Only System.ApplyControl changes a key: signing_key to the new key of the bound principal, and all three keys on the node of a leader whose key the decision replaces."
        }
        profile_from_entity_write@14 on change {
            prose "Changing profile requires a Client.EntityWrites write. A report of the node and a write of the leader keep the profile. A member has the full body of each version of its own node and refuses a profile that changed in another write."
        }
    }
    laws entity {
        node_name@5 {
            unique (operator.name)
        }
        tls_key@6 {
            prose "No two nodes state the same reported.tls_key_fingerprint."
        }
        member_wg_public_key@12 where status in [MemberActive, MemberDraining] {
            prose "No two nodes whose status is MemberActive or MemberDraining report the same wg_public_key."
        }
        one_node_per_principal@17 where principal_id is present {
            unique (principal_id)
        }
    }
    laws global {
        control_member_active@1 {
            prose "Every principal that the LeaderAssignment or a StandbyAssignment names is bound to a Node, and that node is MemberActive."
        }
        profile_reference_current@11 {
            prose "Every Node that references a NodeProfile states the current version of that profile."
        }
        enrollment_proof@16 {
            prose "enrollment_signature verifies under signing_key for this cluster, invite, signing_key, reported.tls_key_fingerprint and reported.wg_public_key. The writer, every verifier and the client that accepts the request check it."
        }
        membership@8 {
            prose "Every MemberActive Node with no capability is bound to a principal that the LeaderAssignment or a StandbyAssignment names. Its admission creates no worker, grant or entitlement."
        }
        node_identity@18 {
            prose "principal_id of a Node that is MemberActive or MemberDraining names the live ControlPrincipal that has the signing key of the node, and is absent when no live principal has that key. A Node of any other status states no principal_id."
        }
        eviction_needs_no_appointment@19 on update {
            prose "A Node cannot become MemberEvicted while the principal bound to it holds the LeaderAssignment, a StandbyAssignment or a CustodyEntitlement."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing or updating a Node requires node.view or deployment.view in at least one space allowed to run on that node. A deployment.view grant for an exact deployment counts in its space. Both decisions use effective permissions after denies."
        }
        changes@2 on update {
            prose "Admitting and evicting a control-only node requires System.ApplyControl. For ordinary worker writes accepting or rejecting an enrolment request requires node.enrol. Evicting a worker requires node.evict. Any other update requires node.update. Changing its release or the proxy of its containers capability also requires node.upgrade. Changing its profile also requires cluster.configure."
        }
    }
}

/// The scheme is stated so that a later scheme can sit beside it.
type NodeSigningKey@C70 {
    scheme@1: enum NodeSignatureScheme { Ed25519@1 }
    public_key@2: NonEmptyBytes
    laws value {
        key_length@1 {
            prose "An Ed25519 public key holds 32 bytes."
        }
    }
}
