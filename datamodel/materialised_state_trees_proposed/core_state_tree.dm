import "core"

// Proposed. Not built. See docs/future-work/entity-state-trees.md.
//
// One state tree for each stream of a tenant: CoreStateTree here,
// ReportedStateTree and SessionStateTree in the files beside it.
//
// This is a direct translation of the entities of the core module.
//
// - A leaf is one entity, or one version of a versioned entity, as the core
//   module defines it, in a wrapper that holds the metadata of the write that
//   produced it. The wrapper adds nothing to the entity.
// - The hash of a leaf is H(metadata, H(entity bytes)). The author signs the
//   entity bytes and the write the entity replaces. What the leader states
//   is outside that signature.
// - An entity is placed under its owner: the space or the user it names. An
//   entity that names neither is under cluster.
// - The path of a leaf is a function of the leaf alone. A version of a
//   deployment or a value is under the space that version names.
// - The hash and path conventions are those of the node projection tree. A
//   ...Branch holds further levels and a ...Leaf holds one value that is
//   hashed whole. Each carries hash@2, and its content starts at @4. An
//   element of an array has its key at @1.
//       [3, 7, 5, 32, 4]        spaces, space 7, deployments, deployment 32, version 4
//       [3, 7, 6, 90]           spaces, space 7, instances, instance 90
//       [4, 12, 5, 3]           users, user 12, grants, grant 3
//       [2, 5, 12]              cluster, nodes, node 12

// What is stated about the write that produced an entity. It is stored once
// in the block, in the event of the write, and is not part of the entity.
type WriteMetadata {
    // stated by the leader
    acceptance@1: type Acceptance {
        // the tenant block that wrote the entity
        block_seq@1: u64
        // the number of the write in the entity's stream
        write_seq@2: u64
        time@3: i64
    }
    // stated by the author
    authorship@2: type Authorship {
        // 0 = the primary, negative = the agent of user -author
        author@1: i64
        // the write_seq of the write this one replaced; absent on a create
        replaces@2: ?u64
        // over replaces and the entity bytes; absent until mutations are signed
        signature@3: ?bytes
    }
}

type DeploymentWrapper {
    metadata@1: WriteMetadata
    entity@2: core.Deployment
}

type SystemConfigWrapper {
    metadata@1: WriteMetadata
    entity@2: core.SystemConfig
}

type NodeWrapper {
    metadata@1: WriteMetadata
    entity@2: core.Node
}

type NetworkPolicyWrapper {
    metadata@1: WriteMetadata
    entity@2: core.NetworkPolicy
}

type SpaceDomainPolicyWrapper {
    metadata@1: WriteMetadata
    entity@2: core.SpaceDomainPolicy
}

type NodeAccessPolicyWrapper {
    metadata@1: WriteMetadata
    entity@2: core.NodeAccessPolicy
}

type AuthzGrantTemplateWrapper {
    metadata@1: WriteMetadata
    entity@2: core.AuthzGrantTemplate
}

type AuthzGlobalRuleWrapper {
    metadata@1: WriteMetadata
    entity@2: core.AuthzGlobalRule
}

type NixStoreResetWrapper {
    metadata@1: WriteMetadata
    entity@2: core.NixStoreReset
}

type SecretKeyslotWrapper {
    metadata@1: WriteMetadata
    entity@2: core.SecretKeyslot
}

type SpaceWrapper {
    metadata@1: WriteMetadata
    entity@2: core.Space
}

type ScheduledInstanceWrapper {
    metadata@1: WriteMetadata
    entity@2: core.ScheduledInstance
}

type SecretWrapper {
    metadata@1: WriteMetadata
    entity@2: core.Secret
}

type ConfigWrapper {
    metadata@1: WriteMetadata
    entity@2: core.Config
}

type ValueDirectoryWrapper {
    metadata@1: WriteMetadata
    entity@2: core.ValueDirectory
}

type AssetWrapper {
    metadata@1: WriteMetadata
    entity@2: core.Asset
}

type AssetDirectoryWrapper {
    metadata@1: WriteMetadata
    entity@2: core.AssetDirectory
}

type UserWrapper {
    metadata@1: WriteMetadata
    entity@2: core.User
}

type AuthzGrantWrapper {
    metadata@1: WriteMetadata
    entity@2: core.AuthzGrant
}

// One immutable version of a deployment.
type DeploymentVersionLeaf {
    version@1: u32 [min = 1]
    hash@2: [32]u8
    deployment@4: DeploymentWrapper
}

type CoreStateTree mat {
    // the state root of the core stream
    hash@1: [32]u8
    cluster@2: type ClusterBranch {
        hash@2: [32]u8
        system_config@4: type SystemConfigLeaf {
            hash@2: [32]u8
            system_config@4: SystemConfigWrapper
        }
        nodes@5: type NodesBranch {
            hash@2: [32]u8
            nodes@4: []type NodeLeaf {
                node_id@1: core.Node.id
                hash@2: [32]u8
                node@4: NodeWrapper
            }
        }
        network_policies@6: type NetworkPoliciesBranch {
            hash@2: [32]u8
            policies@4: []type NetworkPolicyLeaf {
                policy_id@1: core.NetworkPolicy.id
                hash@2: [32]u8
                policy@4: NetworkPolicyWrapper
            }
        }
        space_domain_policies@7: type SpaceDomainPoliciesBranch {
            hash@2: [32]u8
            policies@4: []type SpaceDomainPolicyLeaf {
                policy_id@1: core.SpaceDomainPolicy.id
                hash@2: [32]u8
                policy@4: SpaceDomainPolicyWrapper
            }
        }
        node_access_policies@8: type NodeAccessPoliciesBranch {
            hash@2: [32]u8
            policies@4: []type NodeAccessPolicyLeaf {
                policy_id@1: core.NodeAccessPolicy.id
                hash@2: [32]u8
                policy@4: NodeAccessPolicyWrapper
            }
        }
        grant_templates@9: type GrantTemplatesBranch {
            hash@2: [32]u8
            templates@4: []type GrantTemplateLeaf {
                template_id@1: core.AuthzGrantTemplate.id
                hash@2: [32]u8
                template@4: AuthzGrantTemplateWrapper
            }
        }
        global_rules@10: type GlobalRulesBranch {
            hash@2: [32]u8
            rules@4: []type GlobalRuleLeaf {
                rule_id@1: core.AuthzGlobalRule.id
                hash@2: [32]u8
                rule@4: AuthzGlobalRuleWrapper
            }
        }
        nix_store_resets@11: type NixStoreResetsBranch {
            hash@2: [32]u8
            resets@4: []type NixStoreResetLeaf {
                reset_id@1: core.NixStoreReset.id
                hash@2: [32]u8
                reset@4: NixStoreResetWrapper
            }
        }
        keyslots@12: type KeyslotsBranch {
            hash@2: [32]u8
            keyslots@4: []type KeyslotLeaf {
                keyslot_id@1: core.SecretKeyslot.id
                hash@2: [32]u8
                keyslot@4: SecretKeyslotWrapper
            }
        }
    }
    spaces@3: type SpacesBranch {
        hash@2: [32]u8
        spaces@4: []type SpaceBranch {
            space_id@1: core.Space.id
            hash@2: [32]u8
            space@4: type SpaceLeaf {
                hash@2: [32]u8
                space@4: SpaceWrapper
            }
            // a version is here while it is the current one or a retained instance pins it
            deployments@5: type DeploymentsBranch {
                hash@2: [32]u8
                deployments@4: []type DeploymentBranch {
                    deployment_id@1: core.Deployment.id
                    hash@2: [32]u8
                    versions@4: []DeploymentVersionLeaf
                }
            }
            // the retained instances
            instances@6: type InstancesBranch {
                hash@2: [32]u8
                instances@4: []type InstanceLeaf {
                    instance_id@1: core.ScheduledInstance.id
                    hash@2: [32]u8
                    instance@4: ScheduledInstanceWrapper
                }
            }
            // every version of a live secret
            secrets@7: type SecretsBranch {
                hash@2: [32]u8
                secrets@4: []type SecretBranch {
                    secret_id@1: core.Secret.id
                    hash@2: [32]u8
                    versions@4: []type SecretVersionLeaf {
                        version@1: u32 [min = 1]
                        hash@2: [32]u8
                        secret@4: SecretWrapper
                    }
                }
            }
            // every version of a live config
            configs@8: type ConfigsBranch {
                hash@2: [32]u8
                configs@4: []type ConfigBranch {
                    config_id@1: core.Config.id
                    hash@2: [32]u8
                    versions@4: []type ConfigVersionLeaf {
                        version@1: u32 [min = 1]
                        hash@2: [32]u8
                        config@4: ConfigWrapper
                    }
                }
            }
            value_directories@9: type ValueDirectoriesBranch {
                hash@2: [32]u8
                directories@4: []type ValueDirectoryLeaf {
                    directory_id@1: core.ValueDirectory.id
                    hash@2: [32]u8
                    directory@4: ValueDirectoryWrapper
                }
            }
            // every version of a live asset
            assets@10: type AssetsBranch {
                hash@2: [32]u8
                assets@4: []type AssetBranch {
                    asset_id@1: core.Asset.id
                    hash@2: [32]u8
                    versions@4: []type AssetVersionLeaf {
                        version@1: u32 [min = 1]
                        hash@2: [32]u8
                        asset@4: AssetWrapper
                    }
                }
            }
            asset_directories@11: type AssetDirectoriesBranch {
                hash@2: [32]u8
                directories@4: []type AssetDirectoryLeaf {
                    directory_id@1: core.AssetDirectory.id
                    hash@2: [32]u8
                    directory@4: AssetDirectoryWrapper
                }
            }
            // Every version of a deployment that named this space, kept when
            // the version is no longer retained and when the deployment is
            // deleted. Versions are added and never changed or removed.
            deployment_history@12: type DeploymentHistoryBranch {
                hash@2: [32]u8
                deployments@4: []type DeploymentHistoryOfBranch {
                    deployment_id@1: core.Deployment.id
                    hash@2: [32]u8
                    versions@4: []DeploymentVersionLeaf
                }
            }
        }
    }
    users@4: type UsersBranch {
        hash@2: [32]u8
        users@4: []type UserBranch {
            user_id@1: core.User.id
            hash@2: [32]u8
            user@4: type UserLeaf {
                hash@2: [32]u8
                user@4: UserWrapper
            }
            grants@5: type GrantsBranch {
                hash@2: [32]u8
                grants@4: []type GrantLeaf {
                    grant_id@1: core.AuthzGrant.id
                    hash@2: [32]u8
                    grant@4: AuthzGrantWrapper
                }
            }
        }
    }
}
