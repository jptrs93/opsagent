// A link that a machine which holds it follows to request enrolment. Built on
// 2026-12-06 without keys. See docs/engineering/api.md, Node enrolment.
//
// - An invite is created by a user who may create nodes, as an ordinary
//   write. Its author makes the secret of the token and states the hash.
//   One invite serves many machines: it lasts until it is revoked, unless
//   it states an expiry or a limit.
// - A request for enrolment is the create of a node, authored by the invite.
//   The primary counts the use in the same event.
// - An invite gives no membership. The node it creates waits for a user to
//   accept it.
// - max_uses is the budget of the invite: it bounds the nodes a holder of
//   the link can create. A node that is rejected stays counted.
// - max_uses, expires_at and revoked_at are checked by the rule that accepts
//   the create of a node, so every holder of core enforces them.
// - With keys, token_hash becomes the public key the secret in the link
//   derives, and the create of a node is signed with that key.
// - The fields are choices made while building and are not confirmed.

type NodeInvite@R30 {
    id@1: u64 [key]
    label@2: string
    token_hash@3: ?NonEmptyBytes
    // absent: no limit
    max_uses@4: ?PositiveU32
    // the nodes created with the invite
    uses@5: u32
    // absent: until it is revoked
    expires_at@6: ?i64
    revoked_at@7: ?i64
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
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        never_deleted@4 on delete {
            forbid true
        }
        fixed_after_creation@5 on update {
            immutable (token_hash, max_uses, expires_at)
        }
    }
}
