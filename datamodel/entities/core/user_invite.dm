/// A link that whoever holds it follows to create a user. The user is locked
/// until a cluster admin approves it. See
/// docs/engineering/auth.md.
///
/// - An invite is created by a cluster admin, as an ordinary write.
/// - The create of a user who follows the invite is authored by the invite,
/// and the next primary event in the same block counts that use.
/// - max_uses and expires_at are checked by the rule that accepts the create
/// of a user, so every holder of core enforces them.
/// - grants is what the approver is offered for a user of the invite. It
/// gives nothing: the approval is the write that gives a grant. A
/// suggestion has the shape of a grant, with the same references. On an
/// invite a reference means less than on a grant: what it names exists
/// when the grants are written, and the invite does not hold it. A space,
/// a deployment, a service account or a grant template that a suggestion
/// names may be deleted or changed later, and no delete law lists an
/// invite. The suggestion is then not offered.
/// - The administrator signs a
/// UserInviteKey create for each copy. Registration records the create
/// without consuming a use. The private seed stays in the URL fragment.
/// - A create states a max_uses of 1 to 1000.
type UserInvite@R27 {
    id@1: u64 [key]
    label@2: ?Label [redact]
    /// absent on an invite of a release up to v0.0.644
    max_uses@3: ?PositiveU32
    /// the users created with the invite
    uses@4: u32
    expires_at@5: i64
    status@6: enum UserInviteStatus@E9 {
        Active@1
        Revoked@2
        transitions {
            start -> Active
            Active -> Revoked
        }
    }
    grants@7: []oneof { AuthzRules@1 | AuthzGrant.AuthzTemplateGrant@2 }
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
            prose "Only a cluster admin views, creates or revokes a UserInvite."
        }
    }
}
