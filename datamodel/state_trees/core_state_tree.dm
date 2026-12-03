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
// - Not settled: how the path of a write is resolved, what is hashed, and
//   what is sent when a leaf changes.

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

type CoreStateTree mat {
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
        deployments@2: []type DeploymentState {
            id@1: leaf core.Deployment.id
            // the current version and each version a retained instance pins
            live_versions@2: leaf []u32
            versions@3: []leaf DeploymentWrapper
            instances@4: []leaf InstanceWrapper
        }
        secrets@3: []type SecretState {
            id@1: leaf core.Secret.id
            versions@2: []leaf SecretWrapper
        }
        plain_values@4: []type PlainValueState {
            id@1: leaf core.PlainValue.id
            versions@2: []leaf PlainValueWrapper
        }
        vault_directories@5: []leaf VaultDirectoryWrapper
        assets@6: []type AssetState {
            id@1: leaf core.Asset.id
            versions@2: []leaf AssetWrapper
        }
        asset_directories@7: []leaf AssetDirectoryWrapper
    }
    users@3: []leaf UserWrapper
    sessions@4: []type UserSessions {
        user_id@1: leaf core.User.id
        agent_sessions@2: []leaf AgentSessionWrapper
        user_sessions@3: []leaf UserSessionWrapper
    }
}
