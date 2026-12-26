/// Stored proof in WriteEvent.signature for an ordinary signed write.
/// The proposal header carries the eight-byte request nonce. The operation
/// and the pre-write state determine the permitted key and signature scheme.
type WriteProof {
    key_id@1: u64
    signature@2: oneof { Ed25519@1 | P256@2 | WebAuthnES256@3 | WebAuthnCompactV1@4 }
}

/// Both WebAuthn representations commit to identical cryptographic evidence.
/// This form is used only to compute the event hash.
type CanonicalWriteProof {
    key_id@1: u64
    signature@2: oneof {
        Ed25519@1
        P256@2
        WebAuthnCommitment@3
    }
}

type Ed25519 {
    signature@1: [64]u8
}

/// Fixed width big-endian r and s over the precomputed proposal digest.
type P256 {
    signature@1: [64]u8
}

type WebAuthnES256 {
    signature@1: bytes
    authenticator_data@2: [37]u8
    client_data_json@3: bytes
}

type WebAuthnCommitment {
    signature@1: bytes
    authenticator_data@2: [37]u8
    client_data_hash@3: [32]u8
}

/// Keep the commitment inputs available to a stream hasher without access
/// to the previous state. Verification reconstructs the original JSON bytes
/// and checks the cached hash against them before accepting this proof.
type WebAuthnCompactV1 {
    signature@1: bytes
    authenticator_data@2: [37]u8
    client_data_hash@3: [32]u8
    random@4: [16]u8
    suffix@5: bytes
}
