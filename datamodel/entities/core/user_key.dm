/// A permanent verification credential. Its ID and binding survive revocation.
/// The initial set is endorsed by the root or by an admission signature.
/// Registering a further key requires a fresh proof by a live key of this user.
type UserKey@R44 {
    id@1: u64 [key]
    user_id@2: User.id
    material@3: oneof {
        type WebAuthnKey {
            credential_id@1: NonEmptyBytes
            /// Uncompressed SEC1 point for ES256.
            public_key@2: NonEmptyBytes
        }@1
        type ExternalSigningKey {
            public_key@1: [32]u8
        }@2
    }
    revoked_at@4: ?i64
    laws instance {
        binding@1 on update {
            immutable (user_id, material)
        }
        revoke_once@3 on update {
            assert before.revoked_at is absent && after.revoked_at is present
        }
        permanent@2 on delete { forbid true }
    }
}
