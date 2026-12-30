// @generated from datamodel/entities/core/root_bundle.dm. Do not edit.

use super::NonEmptyBytes;

use crate::generated::control;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootBundle {
    pub signers: Vec<control::ControlPrincipal>,
    pub threshold: u64,
    pub custody: control::WrappingRecipient,
    pub guard: control::WrappingRecipient,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootBundleFile {
    pub bundle: RootBundle,
    pub signatures: Vec<RootSignature>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootWriteProof {
    pub signatures: Vec<RootSignature>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SealedCopy {
    pub encapsulation: NonEmptyBytes,
    pub nonce: NonEmptyBytes,
    pub ciphertext: NonEmptyBytes,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WrappingKeyRef {
    pub recipient_id: u32,
    pub version: control::EntityVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RootSignature {
    pub signer_id: u32,
    pub signature: [u8; 64],
}
