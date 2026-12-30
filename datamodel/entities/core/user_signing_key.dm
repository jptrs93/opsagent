/// Temporary Ed25519 write authority. The authorising proof travels on
/// the create. The lifetime is independent of read access.
/// Revoking the parent invalidates every child immediately.
type UserSigningKey@R45 {
    id@1: u64 [key]
    user_id@2: User.id
    user_key_id@3: UserKey.id
    public_key@5: [32]u8
    lifetime@6: i64
    status@7: enum UserSigningKeyStatus@E6 {
        Active@1
        Revoked@2
        transitions {
            start -> Active
            Active -> Revoked
        }
    }
    laws value {
        lifetime_bound@4 { assert lifetime > 0 && lifetime <= 43200000 }
    }
    laws instance {
        binding@1 on update {
            immutable (user_id, user_key_id, public_key, lifetime)
        }
        revoke_once@3 on update {
            assert before.status == Active && after.status == Revoked
        }
        permanent@2 on delete { forbid true }
    }
}
