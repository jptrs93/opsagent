// A session of an agent that acts for a user.
//
// Agreed on 2026-12-03 as the final form, and not written in the type below:
// an agent session exists to write, so it is a write session of core from
// its start, opened by the write that approves it. See user_session.dm.

type AgentSession@18 root {
    id@1: u64 [key]
    session_id@2: string [min_length = 1, mutable = false]
    user_id@3: User.id [mutable = false]
    status@4: enum AgentSessionStatus {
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
    requesting_address@6: string [mutable = false]
    approval_code@7: ?string [min_length = 1, mutable = false]
    token@8: ?type AgentToken {
        hash@1: ?bytes [min_length = 1]
        prefix@2: string [min_length = 1]
        expires_at@3: i64
    }
    laws {
        agent_session_id {
            unique (session_id)
        }
        token_follows_approval {
            assert token is absent || status == Approved || status == Revoked
        }
        approved_at_follows_status {
            assert approved_at is absent || status != Pending
            assert approved_at is present || status == Pending || status == Rejected
        }
        one_pending_request where status == Pending {
            unique (user_id)
        }
        token_minted_once on update {
            assert before.token is absent || before.token == after.token
        }
        never_deleted on delete {
            forbid true
        }
    }
}
