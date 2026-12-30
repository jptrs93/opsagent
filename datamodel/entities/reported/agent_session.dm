import "entities/core"

/// A session of an agent that acts for a user.
///
/// - An agent requests a session with an agent session invite of the user:
/// the request is the create of a session in the status pending, authored
/// by the invite, and invite names it. Only historical sessions can
/// start active without an invite.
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
        Active@5
        transitions {
            start -> Pending | Active
            Pending -> Approved | Rejected
            Approved -> Active | Revoked
            Active -> Revoked
        }
    }
    requesting_address@6: string [redact]
    approval_code@7: ?core.NonEmptyString [redact]
    /// Prepared at request time, usable only while Active. Older uncollected
    /// sessions can lack a token and must be requested again.
    token@8: ?type AgentToken {
        hash@1: ?core.NonEmptyBytes [redact]
        prefix@2: core.NonEmptyString
        /// Milliseconds from acceptance of the transition to Active.
        lifetime@3: i64
    }
    /// the invite the request followed
    invite@9: ?core.AgentSessionInvite.id
    /// Required on new requests. Older sessions can lack this field.
    requested_signing_key@10: ?[32]u8
    /// Set on approval. A read-side association for collection and display only.
    signing_key_id@11: ?core.AgentSigningKey.id
    laws value {
        token_lifetime@1 where token is present {
            assert (token?.lifetime ?? 0) > 0 && (token?.lifetime ?? 0) <= 21600000
        }
        active_has_token@2 {
            assert status != Active || token is present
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
            prose "An AgentSession is owned by its user. That user in person may view, approve, reject or revoke it. An agent may also view and revoke its own session."
        }
    }
}
