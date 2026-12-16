/// A link the user it names follows once to set new credentials. The write is
/// authored by the recovery: it drops every credential and session the user
/// held and makes the user RecoveringLocked until a cluster admin approves.
/// The grants stay on the user throughout.
/// See docs/engineering/auth.md.
///
/// - A recovery is created by a cluster admin, as an ordinary write.
/// - For signed links link_key is empty. The administrator pre-signs a
/// UserRecoveryKey create for each copy. Registration records the create
/// without consuming a use. The private seed stays in the URL fragment.
type UserRecovery@R28 {
    id@1: u64 [key]
    user_id@2: User.id
    expires_at@3: i64
    revoked_at@4: ?i64
    /// one use
    redeemed_at@5: ?i64
    /// Legacy bearer. An empty value disables bearer redemption. Signed
    /// redemption proves possession of the corresponding UserRecoveryKey.
    link_key@6: string [redact]
    laws instance {
        revoked_once@1 on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        redeemed_once@2 on update {
            assert before.redeemed_at is absent || before.redeemed_at == after.redeemed_at
        }
        never_deleted@3 on delete {
            forbid true
        }
        fixed_after_creation@4 on update {
            immutable (user_id, link_key, expires_at)
        }
    }
    laws access {
        permissions@1 {
            prose "Only a cluster admin views, creates or revokes a UserRecovery."
        }
    }
}
