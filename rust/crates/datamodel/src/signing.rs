//! Custody inputs and exchange digests. Write proofs use the common
//! challenge in authority, including for encrypted values.
use crate::{
    Record, block::*, block_codec, entities::core::*, operation_id::cluster,
    operations::EntityType as T, protocols::ProposedWrite,
};
use sha2::{Digest, Sha256};

pub fn part_hashes(key_id: u64, value: &[u8], wrap_hash: [u8; 32]) -> [[u8; 32]; 3] {
    [
        {
            let mut bytes = Vec::new();
            codec::put_varint(&mut bytes, key_id);
            Sha256::digest(bytes).into()
        },
        Sha256::digest(value).into(),
        wrap_hash,
    ]
}

/// Bind the encrypted payload to the original operation and placement.
/// The first mutation is still unassigned, with no plaintext or outer seal.
pub fn custody_origin(
    header: &EventHeader,
    first: &Mutation,
    second: Option<&Mutation>,
) -> [u8; 32] {
    let placement = second.filter(|m| m.header.entity_type == T::SecretPlacement as u32);
    custody_origin_from_hashes(
        header,
        block_codec::mutation_hash(first),
        placement.map(block_codec::mutation_hash),
    )
}

pub fn custody_origin_from_hashes(
    header: &EventHeader,
    secret: [u8; 32],
    placement: Option<[u8; 32]>,
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"OpenDeploy/custody-origin/v1");
    h.update(Sha256::digest(block_codec::encoded_header(header)));
    h.update(0u64.to_be_bytes());
    h.update(secret);
    if let Some(placement) = placement {
        h.update(1u64.to_be_bytes());
        h.update(placement);
    }
    h.finalize().into()
}

impl ProposedWrite {
    pub fn custody_origin(&self) -> Option<[u8; 32]> {
        Some(custody_origin(
            &self.header.clone().into(),
            self.mutations.first()?,
            self.mutations.get(1),
        ))
    }
}

impl MintTerms {
    pub fn digest(&self) -> [u8; 32] {
        Sha256::new()
            .chain_update(b"OpenDeploy/custody-mint/v2")
            .chain_update(self.encoded())
            .finalize()
            .into()
    }
}
impl ProposedWrite {
    pub fn node_digest(&self, tenant: &[u8; 32]) -> [u8; 32] {
        Sha256::new()
            .chain_update(b"OpenDeploy/node-write/v1")
            .chain_update(tenant)
            .chain_update(self.header.operation_id.to_be_bytes())
            .chain_update(self.node_write_v1())
            .finalize()
            .into()
    }
}

impl crate::protocols::MintConfirmation {
    pub fn evidence(&self) -> Option<CustodianContribution> {
        self.write.mint_contribution(&self.recovery)
    }
}
impl ProposedWrite {
    pub fn mint_contribution(&self, recovery: &SealedCopy) -> Option<CustodianContribution> {
        let [m] = self.mutations.as_slice() else {
            return None;
        };
        if self.header.operation_id != cluster::ACQUIRE_CUSTODY
            || self.header.author_kind != AuthorKind::ControlPrincipal
            || self.header.session.is_some()
            || m.header.entity_id != 0
            || m.header.kind != MutationKind::Create
            || m.header.entity_type != T::CustodianContribution as u32
            || m.header.version != 1
            || m.header.source_id != 0
        {
            return None;
        }
        let c = CustodianContribution::decode(m.body.payload.as_deref()?).ok()?;
        (c.id == 0 && c.recovery_hash == <[u8; 32]>::from(Sha256::digest(recovery.encoded())))
            .then_some(c)
    }
}
impl CustodianContribution {
    pub fn confirmation(&self) -> crate::protocols::JoinConfirmation {
        crate::protocols::JoinConfirmation {
            join_id: self.offer.terms.attempt,
            custodian: crate::protocols::ShareProof {
                point: self.custodian_point,
                proof: self.proof.clone(),
            },
        }
    }
}

impl crate::protocols::KeyRequest {
    pub fn digest(&self, cluster: &[u8; 32]) -> [u8; 32] {
        let mut unsigned = self.clone();
        unsigned.signature = [0; 64];
        Sha256::new()
            .chain_update(b"OpenDeploy/key-request/v2")
            .chain_update(cluster)
            .chain_update(unsigned.encoded())
            .finalize()
            .into()
    }
}
impl crate::protocols::KeyTransfer {
    pub fn digest(&self) -> [u8; 32] {
        let mut unsigned = self.clone();
        unsigned.signature = None;
        Sha256::new()
            .chain_update(b"OpenDeploy/key-transfer/v2")
            .chain_update(unsigned.encoded())
            .finalize()
            .into()
    }
}

pub fn input_digest(input: &ContainerSource) -> [u8; 32] {
    Sha256::digest(input.encoded()).into()
}

/// Ed25519 signs this digest. The definition pin selects the accepted keys.
/// Runtime arguments, placement and credentials can change independently.
pub fn source_input(
    cluster: [u8; 32],
    definition: &SourceRef,
    input_digest: [u8; 32],
    artifact: Option<[u8; 32]>,
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"OpenDeploy/source-input/v1");
    h.update(cluster);
    h.update(Sha256::digest(definition.encoded()));
    h.update(input_digest);
    h.update([u8::from(artifact.is_some())]);
    if let Some(digest) = artifact {
        h.update(digest);
    }
    h.finalize().into()
}
