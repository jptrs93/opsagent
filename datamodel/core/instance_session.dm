// A session of a service account that an instance holds.
//
// - The node of the instance creates it, on the request of the container,
//   through the operation group of the session of an instance. The engine
//   takes the write when the state holds the instance on that node, not
//   final, and the version of the deployment it runs names the account.
// - The container makes the secret of its token and states its SHA-256. No
//   node and no primary holds the secret. The bearer token is
//   "s_<id>.<secret>".
// - A session is valid for 12 hours from its creation, on the clock of the
//   primary, and only while the state still holds what its create was
//   taken for: the instance on the node, not final, on a version of its
//   deployment that names the account. Nothing writes the end of a session.
// - The ids are numbers and no references: the instance, its node and the
//   account may be deleted, which ends the session.
// - No viewer receives a session.
type InstanceSession@R34 {
    id@1: u64 [key]
    service_account_id@2: u64
    instance_id@3: u64
    node_id@4: u64
    secret_hash@5: [32]u8
    laws value {
        names_its_parts@1 {
            forbid service_account_id == 0 || instance_id == 0 || node_id == 0
        }
    }
    laws instance {
        never_updated@2 on update {
            forbid true
        }
        never_deleted@3 on delete {
            forbid true
        }
    }
}
