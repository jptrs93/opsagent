/// Encoded in the event signature field for independently signed writes.
/// A challenge includes tenant, signer reference, nonce, operation header,
/// admission commitment and the ordered mutation commitments. The concrete
/// digest functions are in rust/crates/datamodel/src/authority.rs.
type WriteProof {
    /// The signing record ID. Root and machine proofs use the
    /// corresponding author ID. A link proof names its committed copy key.
    key_id@1: u64
    nonce@2: [32]u8
    signature@3: bytes
    assertion@4: ?WebAuthnAssertion
}

type WebAuthnAssertion {
    authenticator_data@1: bytes
    client_data_json@2: bytes
}
