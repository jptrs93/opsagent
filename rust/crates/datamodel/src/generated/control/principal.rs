// @generated from datamodel/control/principal.dm. Do not edit.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlPrincipal {
    pub id: u32,
    pub keys: ParticipantKeys,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParticipantKeys {
    pub signing_key: SigningKey,
    pub tls_key_fingerprint: Option<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SigningKey {
    pub scheme: SignatureScheme,
    pub public_key: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum SignatureScheme {
    Ed25519 = 1,
    EcdsaP256 = 2,
}
