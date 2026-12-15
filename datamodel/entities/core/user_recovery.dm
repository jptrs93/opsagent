/// A link the user it names follows once to set new credentials. The write is
/// authored by the recovery: it drops every credential and session the user
/// held and makes the user RecoveringLocked until a cluster admin approves.
/// The grants stay on the user throughout. Built on 2026-12-03 without keys.
/// See docs/engineering/auth.md.
///
/// - A recovery is created by a cluster admin, as an ordinary write.
/// - link_key is the key of the link, in the clear. The token of the link
/// is the kind, the id, a dot and the key, so whoever is sent the entity
/// reads the link again. Stated by the user on 2026-12-07: a link is made
/// to be shared, the log is held by the primary alone, and whoever made a
/// link revokes it when they want another. Field 3 held the SHA-256 of the
/// secret of the token up to v0.0.644. An entity of such a release holds
/// no key, cannot be followed, and was revoked by v0.0.645.
/// - The fields are choices made while building and are not confirmed.
type UserRecovery@R29 {
    id@1: u64 [key]
    user_id@2: User.id
    expires_at@4: i64
    revoked_at@5: ?i64
    /// one use
    redeemed_at@6: ?i64
    link_key@7: string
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
