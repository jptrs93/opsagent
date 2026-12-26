import "entities/core"

/// What a node states of its reconciliation: how the machine stands against
/// the node entity, the release, the proxy and the profile the state holds for it. The
/// node writes it over its session, as a version of the statuses it stated,
/// through the operation of the status of a node.
///
/// - A node states a status once every part has an outcome: its agent runs
/// the wanted release, failed to install it or keeps an external install
/// (core.Node, reported.release.external_time), its proxy runs the wanted
/// release, crashed or could not be prepared, the profile is applied or a
/// section of it failed, and the machine holds what the capabilities of the
/// node run on or could not be given it. It states nothing while a part is
/// in progress, so the latest status is the last outcome. A node with no
/// containers capability has no proxy part.
/// - node_version is the version of core.Node the outcome is of. A write of
/// the node is applied once the latest status states the version of that
/// write and states no failure. A node reads the version from the entity of
/// its projection.
/// - failures states the cause of each part that failed. The status holds
/// no text and no time: the write of the status states when it was made.
/// - node_version covers the profile, shared or inline, since a write of a
/// shared profile updates every node that references it. The profile is
/// applied unless failures states a section of it.
/// - A node of a release up to v0.0.643 states none, and a node has none
/// until its first outcome.
type NodeReportedStatus@R31 {
    node_id@1: core.Node.id [key]
    node_version@2: core.PositiveU32
    /// the accounts the profile lists that the machine does not have; what
    /// the profile states of them is written and gives nothing until the
    /// account exists. A node states the first 256 of them.
    missing_accounts@3: []core.AccountName [redact]
    /// The parts that failed, each with its cause. A part that is absent
    /// did not fail. The cause Unknown stands for every other failure, and
    /// the log of the agent of the node holds its error.
    failures@4: type ReconcileFailures {
        /// the install of the wanted release
        release@1: ?enum ReleaseFailure {
            Unknown@1
            /// neither the release source of the node nor the published
            /// release holds a binary of the release for this architecture
            NotFound@2
            /// a binary could not be read from the release source or the
            /// published release
            DownloadFailed@3
            /// a binary does not have the hash the node states
            HashMismatch@4
            /// a binary does not run, or names another version
            VersionMismatch@5
            /// the release could not be written or made current on the
            /// machine
            InstallFailed@6
        }
        /// the proxy of the wanted release
        proxy@2: ?enum ProxyFailure {
            Unknown@1
            /// neither the release source of the node nor the published
            /// release holds the reconciler binary of the release for this
            /// architecture
            NotFound@2
            /// the binary could not be read from the release source or the
            /// published release
            DownloadFailed@3
            /// the binary does not have the hash the node states
            HashMismatch@4
            /// the binary could not be written to the machine
            InstallFailed@5
            /// the image of the proxy could not be prepared from the binary
            ImageFailed@6
            /// the proxy crashed
            Crashed@7
        }
        /// the SSH section of the profile
        profile_ssh@3: ?enum ProfileSshFailure {
            Unknown@1
            /// the machine has no main configuration of sshd
            NoMainConfig@2
            /// the main configuration of sshd does not include the
            /// directory of the drop-in
            NoInclude@3
            /// the files of the section could not be written or removed
            WriteFailed@4
            /// sshd refuses its configuration with the files of the section
            /// in place
            CheckFailed@5
            /// another configuration of sshd sets a keyword of the section
            /// before the drop-in is read
            Overridden@6
            /// sshd could not be reloaded
            ReloadFailed@7
        }
        /// the sudo section of the profile
        profile_sudo@4: ?enum ProfileSudoFailure {
            Unknown@1
            /// the machine has no main configuration of sudo
            NoMainConfig@2
            /// the main configuration of sudo does not include the
            /// directory of the drop-in
            NoInclude@3
            /// the file of the section could not be written or removed
            WriteFailed@4
            /// visudo refuses the file of the section
            CheckFailed@5
        }
        /// What a capability of the node runs on could not be installed on
        /// the machine: the container runtime of the containers capability.
        dependencies@5: ?enum DependenciesFailure {
            Unknown@1
            /// a runtime could not be downloaded
            DownloadFailed@2
            /// a download does not have the hash the release pins
            HashMismatch@3
            /// a runtime could not be written to the machine
            InstallFailed@4
            /// containerd did not start
            StartFailed@5
        }
    } [redact]
    /// the last status of the instance of the proxy, with the release it is
    /// of; absent on a node that is told no proxy release
    proxy@5: ?type ProxyStatus {
        version@1: core.SoftwareVersion
        preparer@2: ?InstanceStatus.PreparerStatus
        runner@3: ?InstanceStatus.RunnerStatus
    } [redact]
    /// The version of each runtime the machine has installed, absent for
    /// one it has not.
    runtime_versions@6: type RuntimeVersions {
        containerd@1: ?core.SoftwareVersion
        runc@2: ?core.SoftwareVersion
    } [redact]
    /// the version of the NVIDIA driver of the machine; absent on a machine
    /// that has none
    nvidia_driver_version@7: ?core.SoftwareVersion [redact]
    /// the version of the NVIDIA Container Toolkit of the machine; absent
    /// on a machine that has none
    nvidia_container_toolkit_version@8: ?core.SoftwareVersion [redact]
    laws value {
        missing_accounts_sorted_unique@1 {
            prose "missing_accounts are in ascending order and none is there twice."
        }
        missing_accounts_max@2 {
            assert missing_accounts.len() <= 256
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a NodeReportedStatus requires its node to be visible."
        }
    }
}
