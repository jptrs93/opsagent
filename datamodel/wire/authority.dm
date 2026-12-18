/// Encoded in WriteEvent.signature for ordinary signed core writes.
/// The challenge binds the tenant, core stream tag, key ID, nonce,
/// event header, optional admission digest and ordered authored core
/// mutations. See WriteProof::challenge in rust/crates/datamodel/src/authority.rs.
type WriteProof {
    /// Resolve against the state before this write. The operation, mutations
    /// and session select UserKey, UserSigningKey, AgentSigningKey, an instance
    /// session or a committed link copy key. Nodes and roots use their ID.
    key_id@1: u64
    nonce@2: [32]u8
    /// Ed25519 over the challenge, or the ES256 signature of the
    /// WebAuthn assertion carrying that challenge.
    signature@3: bytes
    assertion@4: ?WebAuthnAssertion
}

type WebAuthnAssertion {
    authenticator_data@1: bytes
    client_data_json@2: bytes
}
