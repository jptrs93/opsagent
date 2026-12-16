/// The owner approves the exact agent key. The agent proves possession
/// at activation. The numeric public association is independent of the
/// reported bearer. Revocation and activation are visible in core.
type AgentSigningKey@R46 {
    id@1: u64 [key]
    agent_session_id@2: u64
    user_key_id@3: UserKey.id
    public_key@4: [32]u8
    expires_at@5: i64
    user_id@6: User.id
    activated_at@7: ?i64
    revoked_at@8: ?i64
    laws instance {
        binding@1 on update {
            immutable (agent_session_id, user_key_id, public_key, expires_at, user_id)
        }
        permanent@2 on delete { forbid true }
        pending@3 on create {
            assert after.activated_at is absent && after.revoked_at is absent
        }
        transition@4 on update {
            prose "Activate once within fifteen minutes of approval, or revoke. Revocation is final."
        }
    }
    laws entity {
        one_key@5 { unique (agent_session_id) }
    }
}
