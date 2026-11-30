import "core"

// Proposed. Not built. See docs/future-work/entity-state-trees.md.
//
// One state tree for each stream of a tenant: CoreStateTree here,
// ReportedStateTree and SessionStateTree in the files beside it.
//
// This is a direct translation of the entities of the core module.
//
// - The definition states the structure: the nesting and where a leaf is. A
//   field marked leaf is held whole.
// - An entity is held in a wrapper with the metadata of the write that
//   produced it.
// - An entity is placed under its owner: the space it names. An entity that
//   names none is under cluster. An instance is under its deployment. A
//   grant selects users and is under cluster.
// - An entity belongs to one space for its whole lifetime, so every version
//   of it is under that space. A move to another space deletes it and
//   creates a clone in the new space.
// - An element of a list is identified by the id of its entity. A version is
//   identified by metadata.authorship.version.
// - Not settled: how the path of a write is resolved, what is hashed, and
//   what is sent when a leaf changes.

// What is stated about the write that produced an entity. It is stored once
// in the block, in the event of the write, and is not part of the entity.
type WriteMetadata {
    // stated by the leader
    acceptance@1: type Acceptance {
        block_seq@1: u64
        // the number of the write in the entity's stream
        write_seq@2: u64
        // the leader's clock
        time@3: i64
    }
    // stated and signed by the author
    authorship@2: type Authorship {
        // 0 = the primary, negative = the agent of user -author
        author@1: i64
        // Counts the writes of the entity. Version 1 is the create. A write
        // of version n is accepted only when the current version is n - 1.
        version@2: u32 [min = 1]
        // the author's clock at the write; acceptance.time minus this is the
        // lag of the write
        time@3: i64
        // over version, time and the canonical encoding of the entity, with
        // the fields the prune rules of the protocol name left out: the id
        // at version 1. Absent until mutations are signed
        signature@4: ?bytes
    }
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

type DeploymentWrapper {
    metadata@1: WriteMetadata
    deployment@2: core.Deployment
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
}
