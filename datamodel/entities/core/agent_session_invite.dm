/// A link of a user that an agent which holds it follows to request an agent
/// session of that user. See
/// docs/engineering/auth.md, Agent sessions.
///
/// - A user creates an invite for itself, as an ordinary write, outside an
/// agent session. Each copy registers
/// an AgentSessionInviteKey. All copies share the invitation's limits.
/// The holder signs a request for a separate agent key. Approval is required.
/// - A request for a session is the create of an agent session in the status
/// pending, authored by the invite. The primary counts the use in its own
/// event of the same block.
/// - An invite gives no session. The session it creates waits for the user
/// to approve it.
/// - max_uses is the budget of the invite: it bounds the requests a holder
/// of the link can open. A request that is rejected stays counted. A
/// create states 1 to 1000, as a rule of the create.
/// - max_uses, expires_at and status are checked by the rule that accepts
/// the create of an agent session, so every holder of core enforces them.
/// - The create of an invite states an expiry at most 366 days after the
/// time of its block. This is a rule of the create, since it reads that
/// time.
/// - On recovery the leader revokes every open invite of the user through
/// System.EndSessions immediately after the credential replacement.
/// - An invite is never deleted. A user that can be deleted, one that awaits
/// its first approval, creates no invite.
type AgentSessionInvite@R35 {
    id@1: u64 [key]
    label@2: ?Label [redact]
    /// absent on an invite of a release up to v0.0.644
    max_uses@3: ?PositiveU32
    /// the requests made with the invite
    uses@4: u32
    expires_at@5: i64
    status@6: enum AgentSessionInviteStatus@E11 {
        Active@1
        Revoked@2
        transitions {
            start -> Active
            Active -> Revoked
        }
    }
    /// the user whose sessions the invite is for
    user_id@7: User.id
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
            assert before.status != Revoked || after.status == Revoked
        }
        fixed_after_creation@5 on update {
            immutable (user_id, max_uses, expires_at)
        }
        never_deleted@6 on delete {
            forbid true
        }
    }
    laws access {
        owner@1 {
            prose "An AgentSessionInvite is owned by the user who creates it. Only that user (themselves and not their agent) views, creates or revokes it."
        }
    }
}
