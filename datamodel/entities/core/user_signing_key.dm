/// Temporary Ed25519 write authority. The authorising proof travels on
/// the create. A session ID is an association, independent of read access.
/// Revoking the parent invalidates every child immediately.
type UserSigningKey@R45 {
    id@1: u64 [key]
    user_id@2: User.id
    user_key_id@3: UserKey.id
    session_id@4: u64
    public_key@5: [32]u8
    expires_at@6: i64
    revoked_at@7: ?i64
    laws instance {
        binding@1 on update {
            immutable (user_id, user_key_id, session_id, public_key, expires_at)
        }
        revoke_once@3 on update {
            assert before.revoked_at is absent && after.revoked_at is present
        }
        permanent@2 on delete { forbid true }
    }
}
