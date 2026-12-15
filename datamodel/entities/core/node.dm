// A node is created by its request for enrolment and is a member once a user
// accepts the request. See docs/engineering/api.md, Node enrolment.
//
// - The request is a write of the operation of enrolment requests,
//   authored by the node invite whose link the machine followed. It states
//   the node whole, in the status EnrollmentRequested.
// - identifier is the SHA-256 of the public key of the node, so no other
//   machine can ask for it, and it is unique.
// - A user accepts a request, which names the node, states the time it was
//   enrolled and makes it a member, or rejects it, which leaves it
//   EnrollmentCancelled for good. Each is an update of the node through the
//   one write.
// - Status 3 was EnrollmentRequestExpired, which releases up to v0.0.643
//   wrote after ten minutes. Storage format 7 restates it as cancelled.
// - Tags 3 and 6 were the time of the open request and of the newest
//   request. A request is the create of the node, and its time is the time
//   of that write.
// - reported is what the node states about itself. It holds what a law, the
//   projection or the write of another author reads: facts that change with
//   the machine. It holds nothing that follows the use of the machine, which
//   node metrics hold, and nothing of how the node stands against what the
//   state wants of it, which reported.NodeReportedStatus holds. What the
//   primary observes of the node is in reported.NodeObservedStatus. The
//   node writes reported when it differs from what its
//   projection holds, and states the value its projection holds for a fact
//   it fails to read. Tag 5 of NodeReported was host_addresses_unknown,
//   which that rule replaces.
// - A device is listed once, by its kind and the stable id its vendor gives
//   it, so an index that changes after a restart is no change. The count of
//   a kind is the number of its devices.
// - architecture and capacity are stated by every request for enrolment and
//   every report, so a node holds them from its request on. The installer
//   reads them and stops when it cannot. They are absent on a node of a
//   release up to v0.0.643 until its first report. A node that fails to
//   read them later states the values it holds.
// - software pins one worker release for a member. Both the Rust agent
//   and its Go reconciler have a required hash on a new software write.
//   The node installs the pair together. The Go executable also supplies
//   the proxy container image. reported.agent names the running Rust
//   binary. Enrollment requests have no desired software.
// - profile is the profile whose configuration the node applies to its
//   machine. With none, the node configures nothing beyond itself.
// - Whether the node runs the software and applied the profile is in its
//   reported status, which names the version of this entity it is of.
// - Tag 9 of NodeReported was the profile the node applied, which no
//   release wrote.

type Node@R3 {
    id@1: u64 [key]
    status@2: enum NodeLifecycleStatus {
        reserve @0
        EnrollmentRequested@1
        EnrollmentCancelled@2
        reserve @3
        MemberNormal@4
        MemberUnhealthy@5
        MemberDraining@6
        MemberMissing@7
        MemberEvicted@8
    }
    reserve @3
    operator@4: type NodeOperator {
        name@1: Label
        roles@2: []enum NodeRole {
            Primary@0
            Secondary@1
        }
        reserve @3
        enrolled_time@4: ?i64
    }
    reported@5: type NodeReported {
        identifier@1: string
        underlay_address@2: IPv4Address@1 | IPv6Address@2
        wg_public_key@3: string
        host_addresses@4: [](IPv4Address@1 | IPv6Address@2)
        reserve @5
        architecture@6: ?enum CpuArchitecture {
            reserve @0
            Amd64@1
            Arm64@2
        }
        capacity@7: ?type NodeCapacity@C56 {
            // the logical CPUs online
            cpu_count@1: PositiveU32
            // MemTotal of /proc/meminfo
            memory_bytes@2: PositiveU64
            // the size of the filesystem that holds the data directory
            disk_bytes@3: PositiveU64
            devices@4: []type NodeDevice {
                kind@1: DeviceKind
                // the UUID of an NVIDIA GPU
                id@2: NonEmptyString
                model@3: NonEmptyString
                // absent when the node cannot read it
                memory_bytes@4: ?PositiveU64
            }
            laws value {
                devices_sorted_unique@1 {
                    prose "devices are in ascending order of kind and then id, and no kind and id are there twice."
                }
            }
        }
        // the release of the agent that runs
        agent@8: ?type RunningRelease {
            version@1: NonEmptyString
            // of the binary that runs
            sha256@2: [32]u8
        }
        reserve @9
    }
    reserve @6
    // the invite whose link the request of the node followed
    invite@7: ?NodeInvite.id
    software@8: ?type NodeSoftware {
        agent@1: type SoftwareRelease {
            version@1: NonEmptyString
            // of the release binary of the architecture of the node
            sha256@2: ?[32]u8
        }
        // The worker and the Go reconciler are installed as a single
        // version. The two hashes pin the pair for this architecture.
        reconciler@2: SoftwareRelease
    }
    profile@9: ?NodeProfile.id
    laws value {
        primary_not_drained@1 {
            forbid operator.roles.contains(Primary) && status in [MemberDraining, MemberEvicted]
        }
    }
    laws entity {
        node_name@2 {
            unique (operator.name)
        }
        node_identifier@3 {
            unique (reported.identifier)
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing or updating a Node requires the node to be visible: the author holds node.view, or the node access policies let a space that is visible to the author run on the node."
        }
        changes@2 on update {
            prose "Accepting or rejecting the enrolment request of a Node requires node.enrol. Evicting one requires node.evict. Any other update requires node.update. Changing its software also requires node.upgrade. Changing its profile also requires cluster.configure."
        }
    }
}
