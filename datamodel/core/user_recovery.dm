// A link the user it names follows once to set new credentials. The write is
// authored by the recovery: it drops every credential and session the user
// held and makes the user RecoveringLocked until a cluster admin approves.
// The grants stay on the user throughout. Built on 2026-12-03 without keys.
// See docs/engineering/auth.md.
//
// - A recovery is created by a cluster admin, as an ordinary write.
// - With keys, token_hash becomes the public key the secret in the link
//   derives, and the redemption carries the new key of the user.
// - The fields are choices made while building and are not confirmed.

type UserRecovery@R29 {
    id@1: u64 [key]
    user_id@2: User.id
    token_hash@3: ?NonEmptyBytes
    expires_at@4: i64
    revoked_at@5: ?i64
    // one use
    redeemed_at@6: ?i64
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
            immutable (user_id, token_hash, expires_at)
        }
    }
}
