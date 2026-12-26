import "entities/core"
import "entities/reported"
import "materialised"

/// Path schema for the disposable core viewer forest. Field tags and
/// element IDs identify paths in wire.BlockFrame. Every viewer receives
/// only its permitted subset, with private data stripped before delivery.
/// History membership in storage is independent of these paths.
/// A deployment exposes its current version and versions pinned by active
/// instances. A deleted deployment disappears with its last active instance.
/// Values expose the latest version and relevant pins. List descriptors
/// at deployment tags 2 and 3 count versions and instances, respectively.
/// Counts are administrative summaries, including information outside the view.
decorator Wrapper<T> {
    metadata@1: materialised.WriteMetadata
    value@2: T
}

type ViewerCore@M {
    cluster@1: type ClusterState {
        system_config@1: leaf Wrapper<core.SystemConfig>
        nodes@2: []leaf Wrapper<core.Node>
        network_policies@3: []leaf Wrapper<core.NetworkPolicy>
        space_domain_policies@4: []leaf Wrapper<core.SpaceDomainPolicy>
        node_access_policies@5: []leaf Wrapper<core.NodeAccessPolicy>
        grant_templates@6: []leaf Wrapper<core.AuthzGrantTemplate>
        grants@7: []leaf Wrapper<core.AuthzGrant>
        nix_store_generations@8: []leaf Wrapper<core.NixStoreGeneration>
        /// grouped by hostname, as in the node projection tree
        acme@9: []type AcmeHostnameState {
            hostname@1: leaf string
            attempts@2: []leaf Wrapper<core.AcmeIssuanceAttempt>
        }
        user_invites@10: []leaf Wrapper<core.UserInvite>
        user_recoveries@11: []leaf Wrapper<core.UserRecovery>
        node_invites@12: []leaf Wrapper<core.NodeInvite>
        node_profiles@13: []leaf Wrapper<core.NodeProfile>
        service_accounts@14: []leaf Wrapper<core.ServiceAccount>
        /// the secrets with no space, held for the cluster
        system_secrets@15: []SpaceState.SecretState
    }
    spaces@2: []type SpaceState {
        space@1: leaf Wrapper<core.Space>
        /// An active instance may outlive deletion.
        deployments@2: []type DeploymentState@C1 {
            id@1: leaf core.Deployment.id
            /// current and pinned versions, with a deletion if present
            /// as the last one. A delete is the next version of a
            /// deployment: its metadata, and no deployment.
            versions@2: []leaf Wrapper<?core.Deployment>
            /// non-final instances
            instances@3: []leaf Wrapper<core.Instance>
        }
        secrets@3: []type SecretState@C2 {
            id@1: leaf core.Secret.id
            versions@2: []leaf Wrapper<core.Secret>
        }
        plain_values@4: []type PlainValueState@C3 {
            id@1: leaf core.PlainValue.id
            versions@2: []leaf Wrapper<core.PlainValue>
        }
        vault_directories@5: []leaf Wrapper<core.VaultDirectory>
        assets@6: []type AssetState@C4 {
            id@1: leaf core.Asset.id
            versions@2: []leaf Wrapper<AssetView>
        }
        asset_directories@7: []leaf Wrapper<core.AssetDirectory>
        /// Current publications in the space derived from their targets.
        /// The viewer needs deployment.view on every target.
        ingress@9: []leaf Wrapper<core.Ingress>
    }
    users@3: []leaf Wrapper<core.User>
    sessions@4: []type UserSessions@C5 {
        user_id@1: leaf core.User.id
        agent_sessions@2: []leaf Wrapper<reported.AgentSession>
        user_sessions@3: []leaf Wrapper<reported.UserSession>
        agent_session_invites@4: []leaf Wrapper<core.AgentSessionInvite>
    }
    /// The counts of an entity type (docs/engineering/api.md, State trees).
    ///
    /// The projection classifies retained history independently of which
    /// leaves are visible. Total includes removed records. Deleted counts
    /// retained deletions and final instances of a deleted deployment.
    /// Pruned counts records retired by the retention rules. Rust currently
    /// retains the underlying versions even for logically retired records.
    /// Reconciling counts records used for reconciliation. Each version
    /// contributes to at most one class. The remainder is history.
    /// Count fields are numbered within CoreCounts.
    counts@5: type CoreCounts {
        /// Nothing is left of the total of the deployments. What is left of the
        /// total of the versions is history: a version of a deployment that is not
        /// deleted, which is not its current version and which no instance that is
        /// not final runs.
        deployments@1: leaf type DeploymentCounts {
            total@1: u64
            /// not deleted
            reconciling@2: u64
            deleted@3: u64
            pruned@4: u64
            versions_total@5: u64
            /// the current version of a deployment that is not deleted, and each
            /// version an instance that is not final runs
            versions_reconciling@6: u64
            /// any other version of a deleted deployment, the version that deleted
            /// it included
            versions_deleted@7: u64
            versions_pruned@8: u64
        }
        /// Nothing is left of the total.
        instances@2: leaf type InstanceCounts {
            total@1: u64
            /// not final. An instance of a deleted deployment that is not final is
            /// reconciling: a node still runs it.
            reconciling@2: u64
            /// final, of a deployment that is not deleted
            finalised@3: u64
            /// final, of a deleted deployment
            deleted@4: u64
            pruned@5: u64
        }
        /// Nothing is left of the total.
        nodes@3: leaf type NodeCounts {
            total@1: u64
            /// not evicted
            reconciling@2: u64
            evicted@3: u64
            pruned@4: u64
        }
        /// Deleting a secret, plain value or asset removes its versions
        /// from this view. These counts describe projection membership.
        /// Stored asset bytes and content records are retained.
        /// What is left of each total is
        /// unreferenced: a value no version of which is pinned, and a version that
        /// is not pinned, the latest included.
        secrets@4: leaf type ValueCounts {
            total@1: u64
            /// a version of it is pinned
            reconciling@2: u64
            pruned@3: u64
            versions_total@4: u64
            /// pinned: a deployment version counted in
            /// DeploymentCounts.versions_reconciling names it, or the cluster
            /// settings or a current Ingress do
            versions_reconciling@5: u64
            versions_pruned@6: u64
        }
        plain_values@5: leaf ValueCounts
        assets@6: leaf ValueCounts
        /// An entity that is reconciled against. The system config, a policy, a
        /// space and a store generation are reconciling whole while they are held, and
        /// nothing is left of their total. What is left of the grants is disabled:
        /// a grant that is switched off. What is left of the grant templates is
        /// unused: a template that no grant in force applies.
        network_policies@7: leaf type ReconcilingEntityCounts {
            total@1: u64
            reconciling@2: u64
            pruned@3: u64
        }
        spaces@8: leaf ReconcilingEntityCounts
        /// An entity nothing is reconciled against. Count it as pruned
        /// when System.Prune removes its last version.
        users@9: leaf type CoreEntityCounts {
            total@1: u64
            pruned@2: u64
        }
        vault_directories@10: leaf CoreEntityCounts
        asset_directories@11: leaf CoreEntityCounts
        grant_templates@12: leaf ReconcilingEntityCounts
        grants@13: leaf ReconcilingEntityCounts
        system_config@14: leaf ReconcilingEntityCounts
        agent_sessions@15: leaf CoreEntityCounts
        user_sessions@16: leaf CoreEntityCounts
        nix_store_generations@17: leaf ReconcilingEntityCounts
        guard_keys@18: leaf CoreEntityCounts
        space_domain_policies@19: leaf ReconcilingEntityCounts
        node_access_policies@20: leaf ReconcilingEntityCounts
        acme_attempts@21: leaf CoreEntityCounts
        user_invites@22: leaf CoreEntityCounts
        user_recoveries@23: leaf CoreEntityCounts
        node_invites@24: leaf CoreEntityCounts
        node_profiles@25: leaf CoreEntityCounts
        service_accounts@26: leaf CoreEntityCounts
        instance_sessions@27: leaf CoreEntityCounts
        guard_key_recoveries@28: leaf CoreEntityCounts
        agent_session_invites@29: leaf CoreEntityCounts
        custodial_keys@30: leaf CoreEntityCounts
        custodial_key_recoveries@31: leaf CoreEntityCounts
        custodian_pairs@33: leaf CoreEntityCounts
        custodian_contributions@34: leaf CoreEntityCounts
        ingress@36: leaf ReconcilingEntityCounts
        user_keys@37: leaf CoreEntityCounts
        user_signing_keys@38: leaf CoreEntityCounts
        agent_signing_keys@39: leaf CoreEntityCounts
        user_invite_keys@40: leaf CoreEntityCounts
        user_recovery_keys@41: leaf CoreEntityCounts
        node_invite_keys@42: leaf CoreEntityCounts
        agent_session_invite_keys@43: leaf CoreEntityCounts
        /// The one ControlWrite. Its versions are the control sequence.
        control_writes@44: leaf CoreEntityCounts
    }
}

/// The viewer can compare bytes without learning storage keys or upload sessions.
type AssetView {
    asset@1: core.Asset
    sha256@2: [32]u8
    size_bytes@3: u64
}
