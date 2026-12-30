/// There is no space 0. Cluster resources are in no space. Creation reserves the first pending CustodialKey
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
            prose "Deletion requires the removal of local grants, templates, service accounts, sources, deployments, publications, network policies, files and directories. No DomainAllocation, NodeAccessPolicy or cluster Source may still select this space by ID. An external connectivity reference does not prevent deletion."
        }
    }
    laws access {
        permissions@1 {
            prose "A Space is visible to a viewer if and only if the viewer holds space.manage, holds space_administration.recover as a person or, after delegation and denies, holds at least one permission on an entity in that space. A permission covering future entities counts even when the space is empty. Visibility of the Space grants no access to its contents. The space register belongs to the cluster. Creating, updating or deleting a Space requires space.manage. The first administrator is appointed by a separate SpaceGrant."
        }
    }
}
