// A link that a machine which holds it follows to request enrolment. Built on
// 2026-12-06 without keys. See docs/engineering/api.md, Node enrolment.
//
// - An invite is created by a user who may create nodes, as an ordinary
//   write. Its author makes the key of the link and states it. One invite
//   serves many machines, up to its limit: it lasts until it is revoked,
//   unless it states an expiry.
// - link_key is the key of the link, in the clear. The token of the link
//   is the kind, the id, a dot and the key, so whoever is sent the entity
//   reads the link again. Stated by the user on 2026-12-07: a link is made
//   to be shared, the log is held by the primary alone, and whoever made a
//   link revokes it when they want another. Field 3 held the SHA-256 of the
//   secret of the token up to v0.0.644. An entity of such a release holds
//   no key, cannot be followed, and was revoked by v0.0.645.
// - A request for enrolment is the create of a node, authored by the invite.
//   The primary counts the use in the same event.
// - An invite gives no membership. The node it creates waits for a user to
//   accept it.
// - max_uses is the budget of the invite: it bounds the nodes a holder of
//   the link can create. A node that is rejected stays counted. A create
//   states 1 to 1000, as a rule of the create.
// - max_uses, expires_at and revoked_at are checked by the rule that accepts
//   the create of a node, so every holder of core enforces them.
// - The fields are choices made while building and are not confirmed.

type NodeInvite@R30 {
    id@1: u64 [key]
    label@2: string
    // absent on an invite of a release up to v0.0.644
    max_uses@4: ?PositiveU32
    // the nodes created with the invite
    uses@5: u32
    // absent: until it is revoked
    expires_at@6: ?i64
    revoked_at@7: ?i64
    link_key@8: string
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
            immutable (link_key, max_uses, expires_at)
        }
    }
    laws access {
        permissions@1 {
            prose "Creating a NodeInvite requires node.enrol. Viewing or revoking one requires node.view and node.enrol."
        }
    }
}
