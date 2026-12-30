/// A shared policy for signed links that let machines request enrolment.
/// See docs/engineering/api.md, Node enrolment.
///
/// - A user with node.enrol creates an invite. Each copy registers
/// a NodeInviteKey. All copies share this record's use limit.
/// The secret seed stays with the installer.
/// - A request for enrolment is the create of a node, authored by the invite.
/// The next primary event counts the use in the same block.
/// - An invite gives no membership. The node it creates waits for a user to
/// accept it.
/// - max_uses is the budget of the invite: it bounds the nodes a holder of
/// the link can create. A node that is rejected stays counted. A create
/// states 1 to 1000, as a rule of the create.
/// - max_uses, expires_at and status are checked by the rule that accepts
/// the create of a node, so every holder of core enforces them.
type NodeInvite@R29 {
    id@1: u64 [key]
    label@2: ?Label [redact]
    /// absent on an invite of a release up to v0.0.644
    max_uses@3: ?PositiveU32
    /// the nodes created with the invite
    uses@4: u32
    /// absent: until it is revoked
    expires_at@5: ?i64
    status@6: enum NodeInviteStatus@E10 {
        Active@1
        Revoked@2
        transitions {
            start -> Active
            Active -> Revoked
        }
    }
    laws value {
        uses_within_limit@1 {
            assert max_uses is absent || uses <= max_uses ?? 0
        }
    }
    laws instance {
        uses_only_grow@2 on update {
            assert before.uses <= after.uses
        }
        revoked_once@3 on update {
            assert before.status != Revoked || after.status == Revoked
        }
        never_deleted@4 on delete {
            forbid true
        }
        fixed_after_creation@5 on update {
            immutable (max_uses, expires_at)
        }
    }
    laws access {
        permissions@1 {
            prose "Creating a NodeInvite requires node.enrol. Viewing or revoking one requires node.view and node.enrol."
        }
    }
}
