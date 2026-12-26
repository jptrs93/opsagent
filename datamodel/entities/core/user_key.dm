/// A permanent verification credential. Its ID and binding survive revocation.
/// A root or admission signature endorses the initial set.
/// On upgrade the accepted prefix supplies the live permanent keys.
/// Registering a further key requires a fresh proof by a live key of this user.
/// WebAuthn, Ed25519 and P-256 keys can authenticate a fresh session.
/// A signing phrase derives an Ed25519 key locally. Only the public key
/// is recorded. A public origin is required only for WebAuthn.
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
        type P256SigningKey {
            public_key@1: [65]u8
        }@3
    }
    status@4: enum UserKeyStatus@E5 {
        Active@1
        Revoked@2
        transitions {
            start -> Active
            Active -> Revoked
        }
    }
    /// A name the account page shows. No one types it.
    label@5: string
    laws instance {
        binding@1 on update {
            immutable (user_id, material, label)
        }
        revoke_once@3 on update {
            assert before.status == Active && after.status == Revoked
        }
        permanent@2 on delete { forbid true }
    }
    laws entity {
        /// A revoked key keeps its credential ID.
        credential_id@4 where material is WebAuthnKey k {
            unique (k.credential_id)
        }
    }
    laws global {
        retain_signing_key@5 {
            prose "In both modes, RevokeUserKey must leave at least one other active permanent UserKey for the author. Passkeys and native keys both count."
        }
    }
}
