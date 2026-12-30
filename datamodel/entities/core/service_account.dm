/// An instance acts as the account named by its pinned deployment
/// version. The account has no independent credential.
type SpaceServiceAccount@R32 {
    id@1: u64 [key]
    name@2: Label
    space_id@3: Space.id
    laws instance {
        fixed_space@3 on update {
            immutable (space_id)
        }
    }
    laws entity {
        service_account_name@1 {
            unique (space_id, name)
        }
    }
    laws global {
        delete_needs_unused@2 on delete {
            prose "No Deployment in use, SpaceGrant or local SpaceGrantTemplate names the account. Historical sessions do not prevent deletion."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing requires service_account.view. Creating requires service_account.manage. Updating or deleting requires both in the owning space. An account holds view and run_as on itself."
        }
    }
}

/// The two account types allocate IDs independently.
type ServiceAccountRef {
    account@1: oneof {
        SpaceServiceAccount.id@1
        ClusterServiceAccount.id@2
    }
}

type ClusterServiceAccount@R62 {
    id@1: u64 [key]
    name@2: Label
    laws entity {
        service_account_name@1 {
            unique (name)
        }
    }
    laws global {
        delete_needs_unused@2 on delete {
            prose "No Deployment in use, ClusterGrant, ClusterGrantTemplate or SpaceGrant names the account. Historical sessions do not prevent deletion."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing requires cluster_service_account.view. Creating requires cluster_service_account.manage. Updating or deleting requires both. An account can view itself. Running as the account always requires an explicit grant."
        }
    }
}
