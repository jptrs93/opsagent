// A service account is a principal that is no person: a workload acts on
// the cluster as it. See docs/engineering/auth.md, Service accounts.
//
// - An account is in no space. It is checked in space 0, as a user is, and a
//   cluster admin writes it.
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
}
