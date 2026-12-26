/// There is no space 0. What the cluster itself holds, the system secrets,
/// is in no space. Creation reserves the first pending CustodialKey
/// in the same block. An entitled custodian initiates its mint later. A
/// custody scope names the space by its number alone, so an entitlement of
/// the control state can name a space that is gone, and then covers nothing.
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
            prose "A Space cannot be deleted while a Deployment, Secret, PlainValue, VaultDirectory, Asset or AssetDirectory is in it, or while an address reference of a Deployment, a NetworkPolicy, a NodeAccessPolicy, a SpaceDomainPolicy, an AuthzGrant or an AuthzGrantTemplate names it."
        }
    }
    laws access {
        permissions@1 {
            prose "A Space is visible to a viewer if and only if the viewer holds space.manage or, after delegation and denies, holds at least one permission on an entity in that space. A permission covering future entities counts even when the space is empty. Visibility of the Space grants no access to its contents. Creating, updating or deleting a Space requires space.manage."
        }
    }
}
