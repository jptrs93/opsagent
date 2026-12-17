/// A permanent verification credential. Its ID and binding survive revocation.
/// VerifiedWrites endorses the initial set by root or admission signature.
/// On upgrade the accepted prefix supplies the live permanent keys.
/// Registering a further key requires a fresh proof by a live key of this user.
/// A WebAuthnKey is a passkey of the user and also signs the user in.
/// Under TrustedPrimary the primary creates and revokes a key on the word of
/// a session, an invite or a recovery.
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
    /// A name the account page shows. No one types it.
    label@5: string
    laws instance {
        binding@1 on update {
            immutable (user_id, material, label)
        }
        revoke_once@3 on update {
            assert before.revoked_at is absent && after.revoked_at is present
        }
        permanent@2 on delete { forbid true }
    }
    laws entity {
        /// A revoked key keeps its credential ID.
        credential_id@4 where material is WebAuthnKey k {
            unique (k.credential_id)
        }
    }
}
