// A session of an agent that acts for a user.
//
// Agreed on 2026-12-03 as the final form, and not written in the type below:
// an agent session exists to write, so it is a write session of core from
// its start, opened by the write that approves it. See user_session.dm.

type AgentSession@R18 {
    id@1: u64 [key]
    session_id@2: NonEmptyString
    user_id@3: User.id
    status@4: enum AgentSessionStatus@E2 {
        Pending@1
        Approved@2
        Rejected@3
        Revoked@4
        transitions {
            start -> Pending | Approved
            Pending -> Approved | Rejected
            Approved -> Rejected | Revoked
        }
    }
    approved_at@5: ?i64
    requesting_address@6: string
    approval_code@7: ?NonEmptyString
    token@8: ?type AgentToken {
        hash@1: ?NonEmptyBytes
        prefix@2: NonEmptyString
        expires_at@3: i64
    }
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
            immutable (session_id, user_id, requesting_address, approval_code)
        }
    }
    laws entity {
        agent_session_id@6 {
            unique (session_id)
        }
        one_pending_request@7 where status == Pending {
            unique (user_id)
        }
    }
}
