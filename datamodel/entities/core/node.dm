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
/// the store. Usage belongs in metrics, software and profile outcomes in
/// reported.NodeReportedStatus and connectivity in reported.NodeObservedStatus.
/// - A device is listed once, by its kind and the stable id its vendor gives
/// it, so an index that changes after a restart is no change. The count of
/// a kind is the number of its devices.
/// - The installer reads architecture and capacity for worker enrolment.
/// A control-only member has no worker capacity requirement.
/// - software pins one worker release for a member. Both the Rust agent
/// and its Go reconciler have a required hash on a new software write.
/// The node installs the pair together. The Go executable also supplies
/// the proxy container image. reported.agent names the running Rust
/// binary. Enrollment requests have no desired software.
/// - profile is the profile whose configuration the node applies to its
/// machine. With none, the node configures nothing beyond itself.
/// - Whether the node runs the software and applied the profile is in its
/// reported status, which names the version of this entity it is of.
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
        /// Workload participation. Derive primary and keeper membership
        /// solely from the current ControlStatement.
        worker@2: bool
        enrolled_time@3: ?i64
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
        agent@7: ?type RunningRelease {
            version@1: NonEmptyString
            /// of the binary that runs
            sha256@2: [32]u8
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
    software@6: ?type NodeSoftware {
        agent@1: type SoftwareRelease {
            version@1: NonEmptyString
            /// of the release binary of the architecture of the node
            sha256@2: ?[32]u8
        }
        /// The worker and the Go reconciler are installed as a single
        /// version. The two hashes pin the pair for this architecture.
        reconciler@2: SoftwareRelease
    }
    profile@7: ?NodeProfile.id
    /// Public key for node-authored events and mint offers. A verifier
    /// uses the key from the accepted node history. Certificate renewal
    /// preserves it. The node generates the signing key separately from
    /// its transport credentials and any custody material.
    signing_public_key@8: NonEmptyBytes
    laws value {
        enrollment_is_worker@2 {
            forbid status == EnrollmentRequested && !operator.worker
        }
        control_only@3 where !operator.worker {
            assert invite is absent && software is absent && profile is absent
            assert status in [MemberActive, MemberEvicted]
        }
    }
    laws instance {
        worker_fixed@4 on update {
            immutable (operator.worker)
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
        membership@8 {
            prose "An active node with worker false must be the leader or a standby in the current control statement. Admission binds the new node ID and signing key to the statement and verifies the machine identity. This path creates no worker, grant or custody assignment."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing or updating a Node requires node.view or deployment.view in at least one space allowed to run on that node. A deployment.view grant for an exact deployment counts in its space. Both decisions use effective permissions after denies. A client viewer receives reported.key_material only with cluster.view."
        }
        changes@2 on update {
            prose "Control-only admission and removal follow ControlRecord. For ordinary worker writes accepting or rejecting an enrolment request requires node.enrol. Evicting a worker requires node.evict. Any other update requires node.update. Changing its software also requires node.upgrade. Changing its profile also requires cluster.configure."
        }
    }
}
