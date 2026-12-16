import "entities/core"

/// What a node states of its reconciliation: how the machine stands against
/// the node entity, the software and the profile the state holds for it. The
/// node writes it over its session, as a version of the statuses it stated,
/// through the operation of the status of a node.
///
/// - A node states a status once every part has an outcome: its agent runs
/// the wanted release or failed to install it, its proxy runs the wanted
/// release, crashed or could not be prepared, and the profile is applied
/// or a section of it failed. It states nothing while a part is in
/// progress, so the latest status is the last outcome.
/// - node_version is the version of core.Node the outcome is of. A write of
/// the node is applied once the latest status states the version of that
/// write and lists no failure. A node reads the version from the entity of
/// its projection.
/// - A failure names the part that failed. The status holds no time: the
/// write of the status states when it was made.
/// - profile is the profile the outcome is of, with its version, since a
/// write of a profile leaves the version of the node as it was. It is
/// applied unless failures lists its SSH section. The profile may be
/// deleted since, so the id is no reference.
/// - A node of a release up to v0.0.643 states none, and a node has none
/// until its first outcome.
type NodeReportedStatus@R31 {
    node_id@1: core.Node.id [key]
    node_version@2: core.PositiveU32
    profile@3: ?type AppliedProfile {
        profile_id@1: u64
        version@2: u64
        /// the accounts the profile lists that the machine does not have;
        /// what the profile states of them is written and gives nothing
        /// until the account exists
        missing_accounts@3: []string [redact]
    }
    failures@4: []type ReconcileFailure {
        part@1: enum ReconcilePart {
            /// the install of the wanted release of the agent
            Agent@1
            /// the proxy crashed, or its image could not be prepared
            Proxy@2
            /// the SSH section of the profile
            ProfileSsh@3
            /// the sudo section of the profile
            ProfileSudo@4
        }
        reason@2: string
    } [redact]
    /// the last status of the instance of the proxy, with the release it is
    /// of; absent on a node that is told no software
    proxy@5: ?type ProxyStatus {
        version@1: string
        preparer@2: ?InstanceStatus.PreparerStatus
        runner@3: ?InstanceStatus.RunnerStatus
    } [redact]
    /// the versions of the runtimes the machine has installed
    runtime_versions@6: string [redact]
    laws access {
        permissions@1 {
            prose "Viewing a NodeReportedStatus requires its node to be visible."
        }
    }
}
