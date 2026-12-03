// A link that whoever holds it follows to create a user. The user is locked
// until a cluster admin approves it. Built on 2026-12-03 without keys. See
// docs/future-work/user-invites-approval-and-recovery.md.
//
// - An invite is created by a cluster admin, as an ordinary write.
// - The create of a user who follows the invite is authored by the invite,
//   and counts the use in the same write.
// - max_uses and expires_at are checked by the rule that accepts the create
//   of a user, so every holder of core enforces them.
// - grants is what the approver is offered for a user of the invite. It
//   gives nothing: the approval is the write that gives a grant.
// - With keys, token_hash becomes the public key the secret in the link
//   derives, and the create of a user is signed with that key.
// - The fields are choices made while building and are not confirmed.

type UserInvite@28 root {
    id@1: u64 [key]
    label@2: string
    token_hash@3: ?bytes [min_length = 1, mutable = false]
    // absent: no limit
    max_uses@4: ?u32 [min = 1, mutable = false]
    // the users created with the invite
    uses@5: u32
    expires_at@6: i64 [mutable = false]
    revoked_at@7: ?i64
    grants@8: [](AuthzRule@1 | AuthzGrant.AuthzTemplateGrant@2)
    laws {
        uses_within_limit {
            assert max_uses is absent || uses <= max_uses ?? 0
        }
        uses_only_grow on update {
            assert before.uses <= after.uses
        }
        revoked_once on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        never_deleted on delete {
            forbid true
        }
    }
}
