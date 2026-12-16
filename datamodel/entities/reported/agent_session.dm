import "entities/core"

/// A session of an agent that acts for a user.
///
/// - An agent requests a session with an agent session invite of the user:
/// the request is the create of a session in the status pending, authored
/// by the invite, and invite names it. A session a user creates for itself
/// is approved from its start and names no invite.
/// - A request can be approved for ten minutes, and an approved session can
/// be collected for fifteen. No write closes one that has expired: the
/// time of its write says so, and its status stays as it was written.
/// - The create of a request is taken while every other pending request of
/// its user has expired. This is a rule of the operation, since it
/// reads the time of the block.
type AgentSession@R17 {
    id@1: u64 [key]
    session_id@2: core.NonEmptyString
    user_id@3: core.User.id
    status@4: enum AgentSessionStatus@E2 {
        Pending@1
        Approved@2
        Rejected@3
        Revoked@4
        transitions {
            start -> Pending | Approved
            Pending -> Approved | Rejected
            Approved -> Revoked
        }
    }
    approved_at@5: ?i64
    requesting_address@6: string [redact]
    approval_code@7: ?core.NonEmptyString [redact]
    token@8: ?type AgentToken {
        hash@1: ?core.NonEmptyBytes [redact]
        prefix@2: core.NonEmptyString
        expires_at@3: i64
    }
    /// the invite the request followed
    invite@9: ?core.AgentSessionInvite.id
    /// Absent for requests without write access. The agent keeps the private key.
    requested_signing_key@10: ?[32]u8
    laws value {
        token_follows_approval@1 {
            assert token is absent || status == Approved || status == Revoked
        }
        approved_at_follows_status@2 {
            assert approved_at is absent || status != Pending
            assert approved_at is present || status == Pending || status == Rejected
        }
    }
    laws instance {
        token_minted_once@3 on update {
            assert before.token is absent || before.token == after.token
        }
        never_deleted@4 on delete {
            forbid true
        }
        fixed_after_creation@5 on update {
            immutable (session_id, user_id, requesting_address, approval_code, invite, requested_signing_key)
        }
    }
    laws entity {
        agent_session_id@6 {
            unique (session_id)
        }
    }
    laws access {
        owner@1 {
            prose "An AgentSession is owned by its user. Only that user (themselves and not their agent) views, approves, rejects or revokes it. The one exception is revocation: an agent session also revokes itself."
        }
    }
}
