// A service account is a principal that is no person: a workload acts on
// the cluster as it. See docs/engineering/auth.md, Service accounts.
//
// - An account is in no space. Its permissions are held for the cluster.
// - An account holds what the grants that select it give
//   (AuthzUserSelector.exact_service_accounts). A grant for every user does
//   not select it.
// - An account holds no credential. A deployment names the account it runs
//   as (DeploymentSpec.service_account), and the node that runs an instance
//   of it creates a session for the instance (InstanceSession).
// - An account that a deployment names, or that a grant selects, is not
//   deleted.
type ServiceAccount@R33 {
    id@1: u64 [key]
    name@2: Label
    laws entity {
        service_account_name@1 {
            unique (name)
        }
    }
    laws global {
        delete_needs_unused@2 on delete {
            prose "A ServiceAccount cannot be deleted while a Deployment runs as it, or an AuthzGrant or an AuthzGrantTemplate names it."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a ServiceAccount requires service_account.view. Creating one requires service_account.manage. Updating or deleting one requires both."
        }
    }
}
