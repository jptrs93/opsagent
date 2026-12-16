/// There is no space 0. What the cluster itself holds, the system secrets,
/// is in no space. Creation reserves the first pending CustodialKey
/// in the same block. An assigned custodian initiates its mint later.
type Space@R8 {
    id@1: SpaceNumber [key]
    name@2: Label
    laws instance {
        builtin_space_not_updated@1 on update {
            prose "The default space (1) cannot be updated."
        }
        builtin_space_undeletable@2 on delete {
            prose "The default space (1) cannot be deleted."
        }
    }
    laws entity {
        space_name@3 {
            unique (name)
        }
    }
    laws global {
        delete_needs_unused@4 on delete {
            prose "A Space cannot be deleted while a Deployment, Secret, PlainValue, VaultDirectory, Asset or AssetDirectory is in it, or while an address reference of a Deployment, a NetworkPolicy, a NodeAccessPolicy, a SpaceDomainPolicy, an AuthzGrant, an AuthzGrantTemplate or an explicit space list in a CustodyAssignment names it."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a Space requires it to be visible. Creating, updating or deleting one requires space.manage."
        }
    }
}
