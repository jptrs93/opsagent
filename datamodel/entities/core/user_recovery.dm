/// A single-use recovery link for one account. Signed redemption replaces
/// the user's permanent keys and sets RecoveringLocked until approval.
/// The leader closes sessions and revokes open agent
/// invites through System.EndSessions in the same block. Grants survive.
/// See docs/engineering/auth.md.
///
/// - A recovery is created by a cluster admin, as an ordinary write.
/// - The administrator signs a
/// UserRecoveryKey create for each copy. Registration records the create
/// without consuming a use. The private seed stays in the URL fragment.
type UserRecovery@R28 {
    id@1: u64 [key]
    user_id@2: User.id
    expires_at@3: i64
    status@4: enum UserRecoveryStatus@E12 {
        Active@1
        Revoked@2
        Redeemed@3
        transitions {
            start -> Active
            Active -> Revoked | Redeemed
        }
    }
    laws instance {
        revoked_once@1 on update {
            assert before.status != Revoked || after.status == Revoked
        }
        redeemed_once@2 on update {
            assert before.status != Redeemed || after.status == Redeemed
        }
        never_deleted@3 on delete {
            forbid true
        }
        fixed_after_creation@4 on update {
            immutable (user_id, expires_at)
        }
    }
    laws access {
        permissions@1 {
            prose "Only a cluster admin views, creates or revokes a UserRecovery."
        }
    }
}
