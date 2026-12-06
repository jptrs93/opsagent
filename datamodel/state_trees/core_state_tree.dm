import "core"

// Built without hashes, signatures or scope by interest; the built trees are
// in docs/engineering/api.md and what remains in
// docs/future-work/entity-state-trees.md.
//
// One state tree for each stream of a tenant: CoreStateTree here and
// ReportedStateTree in the file beside it. The node
// projection tree, which is derived from core, is in node_projection_tree.dm.
//
// This is a direct translation of the entities of the core module.
//
// - The definition states the structure: the nesting and where a leaf is. A
//   field marked leaf is held whole.
// - An entity is held in a wrapper with the metadata of the write that
//   produced it. WriteMetadata is in write_metadata.dm.
// - An entity is placed under its owner: the space it names. An entity that
//   names none is under cluster. An instance is under its deployment. A
//   grant selects users and is under cluster.
// - A session is an entity of core. It is under the user it names, in a
//   branch beside the users, and every session names one.
// - An invite and a recovery name no space and are under cluster.
// - An entity belongs to one space for its whole lifetime, so every version
//   of it is under that space. A move to another space deletes it and
//   creates a clone in the new space.
// - An element of a list is identified by the id of its entity. A version is
//   identified by metadata.authorship.version.
// - A tree holds every entity that is not pruned. An entity is pruned when a
//   rule of the protocol removes it from the tree. No rule prunes a version
//   of a deployment, an instance or a deleted deployment. A delete prunes an
//   entity of every other kind, with its versions.
// - A frame for a viewer carries the view state of a list and a descriptor
//   of the list in place of the rest. The frame and the descriptor are
//   BlockFrame and ListDescriptor of the wire module (wire/block_frame.dm)
//   and are not part of this definition. Tags 2 and 5 of DeploymentState
//   are the descriptors of its versions and its instances in a frame.
// - A tree holds the counts of each entity type of its stream, at its root
//   (CoreCounts below, ReportedCounts in reported_state_tree.dm). The
//   counts are at the root so that an entity keeps its count when it leaves
//   a branch. A scope gives them to a cluster admin alone.
// - Not settled: how the path of a write is resolved, what is hashed, and
//   what is sent when a leaf changes.

// The counts of an entity type (docs/engineering/api.md, State trees).
//
// - total is how many were ever written: those the tree holds and those
//   that were pruned. It never falls, and it is computed from the two.
// - Each other field is one class and counts what is in it. An entity, or a
//   version of one, is in at most one class. Where two apply, deleted is
//   the one: a final instance of a deleted deployment is deleted.
// - reconciling is what the cluster is reconciled against: what the node
//   projections are derived from. A type that nothing is reconciled against
//   has no such field.
// - deleted is held by the tree and deleted. pruned is gone from the tree
//   by a prune rule. A reader that draws the counts adds the two: both are
//   deleted for it.
// - pruned is state of its own, since the tree does not hold what it
//   counts: a table that the transaction of a prune adds to, and that a
//   replay of the log builds again.
// - What the fields leave of the total is not stated. It is one more class,
//   named with each type below, and a reader computes it:
//   total - every other field.
// - The classes and the prune rules are part of the protocol. Each type has
//   the classes its rules need, so two types need not have the same fields.
// - A type whose entities have versions the tree holds counts the versions
//   beside the entities, in the fields named versions_.
// - A type with one version in the tree counts its entities alone. A write
//   that replaces the entity is not counted as a pruned version.
// - The counts of a type are one leaf. A write that changes the counts of
//   one type sends that leaf.

// An entity nothing is reconciled against, held until its delete prunes
// it. What is left of the total is held.
type EntityCounts {
    total@1: u64
    pruned@2: u64
}

// An entity that is reconciled against. The system config, a policy, a
// space and a store reset are reconciling whole while they are held, and
// nothing is left of their total. What is left of the grants is disabled:
// a grant that is switched off. What is left of the grant templates is
// unused: a template that no grant in force applies.
type ReconcilingEntityCounts {
    total@1: u64
    reconciling@2: u64
    pruned@3: u64
}

// Nothing is left of the total of the deployments. What is left of the
// total of the versions is history: a version of a deployment that is not
// deleted, which is not its current version and which no instance that is
// not final runs.
type DeploymentCounts {
    total@1: u64
    // not deleted
    reconciling@2: u64
    deleted@3: u64
    pruned@4: u64
    versions_total@5: u64
    // the current version of a deployment that is not deleted, and each
    // version an instance that is not final runs
    versions_reconciling@6: u64
    // any other version of a deleted deployment, the version that deleted
    // it included
    versions_deleted@7: u64
    versions_pruned@8: u64
}

// Nothing is left of the total.
type InstanceCounts {
    total@1: u64
    // not final. An instance of a deleted deployment that is not final is
    // reconciling: a node still runs it.
    reconciling@2: u64
    // final, of a deployment that is not deleted
    finalised@3: u64
    // final, of a deleted deployment
    deleted@4: u64
    pruned@5: u64
}

// Nothing is left of the total.
type NodeCounts {
    total@1: u64
    // not evicted
    reconciling@2: u64
    evicted@3: u64
    pruned@4: u64
}

// A secret, a plain value or an asset. Its delete prunes it with its
// versions, so it has no field deleted. What is left of each total is
// unreferenced: a value no version of which is pinned, and a version that
// is not pinned, the latest included.
type ValueCounts {
    total@1: u64
    // a version of it is pinned
    reconciling@2: u64
    pruned@3: u64
    versions_total@4: u64
    // pinned: a deployment version counted in
    // DeploymentCounts.versions_reconciling names it, or the cluster
    // settings do
    versions_reconciling@5: u64
    versions_pruned@6: u64
}

type SystemConfigWrapper {
    metadata@1: WriteMetadata
    system_config@2: core.SystemConfig
}

type NodeWrapper {
    metadata@1: WriteMetadata
    node@2: core.Node
}

type NetworkPolicyWrapper {
    metadata@1: WriteMetadata
    network_policy@2: core.NetworkPolicy
}

type SpaceDomainPolicyWrapper {
    metadata@1: WriteMetadata
    space_domain_policy@2: core.SpaceDomainPolicy
}

type NodeAccessPolicyWrapper {
    metadata@1: WriteMetadata
    node_access_policy@2: core.NodeAccessPolicy
}

type AuthzGrantTemplateWrapper {
    metadata@1: WriteMetadata
    grant_template@2: core.AuthzGrantTemplate
}

type NixStoreResetWrapper {
    metadata@1: WriteMetadata
    nix_store_reset@2: core.NixStoreReset
}

type SecretKeyslotWrapper {
    metadata@1: WriteMetadata
    keyslot@2: core.SecretKeyslot
}

type SpaceWrapper {
    metadata@1: WriteMetadata
    space@2: core.Space
}

// A delete is the next version of a deployment: its metadata, and no
// deployment.
type DeploymentWrapper {
    metadata@1: WriteMetadata
    deployment@2: ?core.Deployment
}

type InstanceWrapper {
    metadata@1: WriteMetadata
    instance@2: core.Instance
}

type SecretWrapper {
    metadata@1: WriteMetadata
    secret@2: core.Secret
}

type PlainValueWrapper {
    metadata@1: WriteMetadata
    plain_value@2: core.PlainValue
}

type VaultDirectoryWrapper {
    metadata@1: WriteMetadata
    vault_directory@2: core.VaultDirectory
}

type AssetWrapper {
    metadata@1: WriteMetadata
    asset@2: core.Asset
}

type AssetDirectoryWrapper {
    metadata@1: WriteMetadata
    asset_directory@2: core.AssetDirectory
}

type UserWrapper {
    metadata@1: WriteMetadata
    user@2: core.User
}

type AuthzGrantWrapper {
    metadata@1: WriteMetadata
    grant@2: core.AuthzGrant
}

type RootKeyWrapper {
    metadata@1: WriteMetadata
    root_key@2: core.RootKey
}

type AcmeIssuanceAttemptWrapper {
    metadata@1: WriteMetadata
    attempt@2: core.AcmeIssuanceAttempt
}

type UserInviteWrapper {
    metadata@1: WriteMetadata
    invite@2: core.UserInvite
}

type UserRecoveryWrapper {
    metadata@1: WriteMetadata
    recovery@2: core.UserRecovery
}

type AgentSessionWrapper {
    metadata@1: WriteMetadata
    session@2: core.AgentSession
}

type UserSessionWrapper {
    metadata@1: WriteMetadata
    session@2: core.UserSession
}

type CoreStateTree@M {
    cluster@1: type Cluster {
        system_config@1: leaf SystemConfigWrapper
        nodes@2: []leaf NodeWrapper
        network_policies@3: []leaf NetworkPolicyWrapper
        space_domain_policies@4: []leaf SpaceDomainPolicyWrapper
        node_access_policies@5: []leaf NodeAccessPolicyWrapper
        grant_templates@6: []leaf AuthzGrantTemplateWrapper
        grants@7: []leaf AuthzGrantWrapper
        nix_store_resets@8: []leaf NixStoreResetWrapper
        keyslots@9: []leaf SecretKeyslotWrapper
        root_keys@10: []leaf RootKeyWrapper
        // grouped by hostname, as in the node projection tree
        acme@11: []type AcmeHostnameState {
            hostname@1: leaf string
            attempts@2: []leaf AcmeIssuanceAttemptWrapper
        }
        user_invites@12: []leaf UserInviteWrapper
        user_recoveries@13: []leaf UserRecoveryWrapper
    }
    spaces@2: []type SpaceState {
        space@1: leaf SpaceWrapper
        // An element stays when its deployment is deleted.
        deployments@2: []type DeploymentState@C1 {
            id@1: leaf core.Deployment.id
            reserve @2
            // every version, with the version that deleted the deployment
            // as the last one
            versions@3: []leaf DeploymentWrapper
            // every instance the deployment had
            instances@4: []leaf InstanceWrapper
            reserve @5
        }
        secrets@3: []type SecretState@C2 {
            id@1: leaf core.Secret.id
            versions@2: []leaf SecretWrapper
        }
        plain_values@4: []type PlainValueState@C3 {
            id@1: leaf core.PlainValue.id
            versions@2: []leaf PlainValueWrapper
        }
        vault_directories@5: []leaf VaultDirectoryWrapper
        assets@6: []type AssetState@C4 {
            id@1: leaf core.Asset.id
            versions@2: []leaf AssetWrapper
        }
        asset_directories@7: []leaf AssetDirectoryWrapper
    }
    users@3: []leaf UserWrapper
    sessions@4: []type UserSessions@C5 {
        user_id@1: leaf core.User.id
        agent_sessions@2: []leaf AgentSessionWrapper
        user_sessions@3: []leaf UserSessionWrapper
    }
    reserve @5
    // The tag of a field is the number of its entity type on the wire.
    counts@6: type CoreCounts {
        deployments@1: leaf DeploymentCounts
        instances@2: leaf InstanceCounts
        nodes@3: leaf NodeCounts
        secrets@4: leaf ValueCounts
        plain_values@5: leaf ValueCounts
        assets@6: leaf ValueCounts
        network_policies@7: leaf ReconcilingEntityCounts
        spaces@8: leaf ReconcilingEntityCounts
        users@9: leaf EntityCounts
        vault_directories@10: leaf EntityCounts
        asset_directories@11: leaf EntityCounts
        grant_templates@12: leaf ReconcilingEntityCounts
        grants@13: leaf ReconcilingEntityCounts
        system_config@15: leaf ReconcilingEntityCounts
        agent_sessions@18: leaf EntityCounts
        user_sessions@19: leaf EntityCounts
        nix_store_resets@20: leaf ReconcilingEntityCounts
        keyslots@21: leaf EntityCounts
        space_domain_policies@22: leaf ReconcilingEntityCounts
        node_access_policies@23: leaf ReconcilingEntityCounts
        acme_attempts@27: leaf EntityCounts
        user_invites@28: leaf EntityCounts
        user_recoveries@29: leaf EntityCounts
        // The root key has no number on the wire yet.
        root_keys@30: leaf EntityCounts
    }
}
