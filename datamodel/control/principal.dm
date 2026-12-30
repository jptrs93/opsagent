/// A stable identity in control. Assignments, entitlements, grants and
/// root signing name it by ID. References survive independent rotations of
/// the signing and transport keys.
type ControlPrincipal@R1001 {
    id@1: u32 [key]
    keys@2: ParticipantKeys
}

/// The transport pin is SHA-256 over the DER SubjectPublicKeyInfo.
type ParticipantKeys {
    signing_key@1: SigningKey
    tls_key_fingerprint@2: ?[32]u8
}

type SigningKey@C1 {
    scheme@1: enum SignatureScheme { Ed25519@1 | EcdsaP256@2 }
    public_key@2: bytes
    laws value {
        key_length@1 {
            assert scheme == Ed25519 && public_key.len() == 32 || scheme == EcdsaP256 && public_key.len() == 65
        }
        uncompressed_point@2 where scheme == EcdsaP256 {
            prose "The first byte of public_key is 4."
        }
    }
}
