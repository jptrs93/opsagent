// A link of a user that an agent which holds it follows to request an agent
// session of that user. Built on 2026-12-07 without keys. See
// docs/engineering/auth.md, Agent sessions.
//
// - A user creates an invite for itself, as an ordinary write, outside an
//   agent session. Its author makes the secret of the token and states the
//   hash. One invite serves many requests, until it expires, it is revoked
//   or it has made as many requests as it may.
// - A request for a session is the create of an agent session in the status
//   pending, authored by the invite. The primary counts the use in its own
//   event of the same block.
// - An invite gives no session. The session it creates waits for the user
//   to approve it.
// - max_uses is the budget of the invite: it bounds the requests a holder
//   of the link can open. A request that is rejected stays counted.
// - max_uses, expires_at and revoked_at are checked by the rule that accepts
//   the create of an agent session, so every holder of core enforces them.
// - The create of an invite states an expiry at most 366 days after the
//   time of its block. This is a rule of the create, since it reads that
//   time.
// - A recovery of the user revokes every invite of the user that is open,
//   in the write that replaces its credentials.
// - An invite is never deleted. A user that can be deleted, one that awaits
//   its first approval, creates no invite.
// - With keys, token_hash becomes the public key the secret in the link
//   derives, and the create of an agent session is signed with that key.
// - The fields are choices made while building and are not confirmed.

type AgentSessionInvite@R36 {
    id@1: u64 [key]
    label@2: string
    token_hash@3: ?NonEmptyBytes
    // absent: no limit
    max_uses@4: ?PositiveU32
    // the requests made with the invite
    uses@5: u32
    expires_at@6: i64
    revoked_at@7: ?i64
    // the user whose sessions the invite is for
    user_id@8: User.id
    laws value {
        uses_within_limit@1 {
            assert max_uses is absent || uses <= max_uses ?? 0
        }
        states_its_expiry@2 {
            forbid expires_at == 0
        }
    }
    laws instance {
        uses_only_grow@3 on update {
            assert before.uses <= after.uses
        }
        revoked_once@4 on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        fixed_after_creation@5 on update {
            immutable (user_id, token_hash, max_uses, expires_at)
        }
        never_deleted@6 on delete {
            forbid true
        }
    }
}
