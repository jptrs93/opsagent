/// The owner approves the exact agent key. The agent proves possession
/// at activation in both modes. Both events are independent of read access.
type AgentSigningKey@R46 {
    id@1: u64 [key]
    /// Permanent parent of the approving signing key. Older trusted records may omit it.
    user_key_id@3: ?UserKey.id
    public_key@4: [32]u8
    /// Milliseconds from acceptance of activation.
    lifetime@5: i64
    user_id@6: User.id
    status@7: enum AgentSigningKeyStatus@E7 {
        AwaitingCollection@1
        Active@2
        Revoked@3
        transitions {
            start -> AwaitingCollection
            AwaitingCollection -> Active | Revoked
            Active -> Revoked
        }
    }
    laws value {
        lifetime_bound@6 {
            assert lifetime > 0 && lifetime <= 21600000
        }
    }
    laws instance {
        binding@1 on update {
            immutable (user_key_id, public_key, lifetime, user_id)
        }
        permanent@2 on delete { forbid true }
        pending@3 on create {
            assert after.status == AwaitingCollection
        }
        transition@4 on update {
            prose "Activate once within fifteen minutes of approval, or revoke. Revocation is final."
        }
    }
    laws entity {
        one_key@5 { prose "Each agent public key can be approved only once." }
    }
}
