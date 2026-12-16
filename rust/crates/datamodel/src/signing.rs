//! Canonical custody write digest. The author commits the encrypted value
//! and inner wrap. The leader's block additionally commits the keeper seal.
use crate::{
    Record,
    block::*,
    block_codec,
    entities::core::*,
    operation_id::{client, cluster},
    operations::EntityType as T,
    protocols::{AuthoredWrite, CustodialWriteParts},
    wire::{CoreEvent, CoreMutation},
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
pub fn custody_origin(header: &EventHeader, first: &Mutation) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"OpenDeploy/custody-origin/v1");
    h.update(Sha256::digest(block_codec::encoded_header(header)));
    h.update(0u64.to_be_bytes());
    h.update(block_codec::mutation_hash(first));
    h.finalize().into()
}

impl AuthoredWrite {
    fn event_header(&self, operation_id: u32) -> EventHeader {
        EventHeader {
            author_kind: self.author_kind,
            author: self.author,
            session: self.session.clone(),
            author_time: self.author_time,
            operation_id,
        }
    }
    pub fn custody_origin(&self, operation_id: u32) -> Option<[u8; 32]> {
        Some(custody_origin(
            &self.event_header(operation_id),
            self.mutations.first()?,
        ))
    }
    /// Call after encryption, before submitting the unsigned request.
    pub fn custodial_digest(
        &self,
        operation_id: u32,
        parts: &CustodialWriteParts,
    ) -> Option<[u8; 32]> {
        let header = self.event_header(operation_id);
        let hashes = part_hashes(
            parts.custody.key.id,
            &parts.encrypted_value.0,
            Sha256::digest(parts.wrap.encoded()).into(),
        );

        let (first, rest) = self.mutations.split_first()?;
        let secret = Secret::decode(first.body.payload.as_deref()?).ok()?;
        if secret.redacted.sealed.is_some() || secret.redacted.value.is_some() {
            return None;
        }
        intent(
            &header,
            &first.header,
            &secret.unredacted.encoded(),
            hashes,
            rest.iter().map(CoreMutation::from_full),
        )
    }
}

impl WriteEvent {
    pub fn custodial_digest(&self) -> Option<[u8; 32]> {
        CoreEvent::from_full(self).custodial_digest()
    }
}

impl CoreEvent {
    pub fn custodial_digest(&self) -> Option<[u8; 32]> {
        let (first, rest) = self.mutations.split_first()?;
        let &[_private, key, value, wrap] = first.parts.as_slice() else {
            return None;
        };
        intent(
            &self.header,
            &first.header,
            first.payload.as_deref()?,
            [key, value, wrap],
            rest.iter().cloned(),
        )
    }
}

fn intent(
    header: &EventHeader,
    first: &MutationHeader,
    payload: &[u8],
    parts: [[u8; 32]; 3],
    rest: impl Iterator<Item = CoreMutation>,
) -> Option<[u8; 32]> {
    if !matches!(
        header.operation_id,
        client::SECRET_VALUE | client::SECRET_MOVE | cluster::ACME_ATTEMPT_CERTIFICATE
    ) || first.entity_type != T::Secret as u32
    {
        return None;
    }
    let mut h = first.clone();
    let mut secret = crate::partitions::unredacted::Secret::decode(payload).ok()?;
    // Every protected operation has one secret at position zero.
    let assigned =
        matches!(h.kind, MutationKind::Create | MutationKind::Clone).then_some(h.entity_id);
    if assigned.is_some() {
        secret.id = 0;
        h.entity_id = 0;
    }
    let body = MutationBody {
        payload: Some(secret.encoded()),
    };
    let mut digest = Sha256::new();
    digest.update(b"OpenDeploy/custodial-write/v1");
    digest.update(Sha256::digest(block_codec::encoded_header(header)));
    digest.update(block_codec::committed_mutation(
        &h,
        crate::redacted::commitment(&body, &parts),
    ));
    for mut change in rest {
        if let Some(id) = assigned.filter(|id| *id != 0)
            && change.header.kind != MutationKind::Delete
        {
            restore_placeholder(&mut change, id)?;
        }
        digest.update(change.mutation_hash());
    }
    Some(digest.finalize().into())
}

fn restore_placeholder(m: &mut CoreMutation, id: u64) -> Option<()> {
    let replace = |pin: &mut SecretRef| {
        if pin.secret_id == id {
            pin.secret_id = 1 << 52
        }
    };
    let bytes = m.payload.as_mut()?;
    if m.header.entity_type == T::AcmeIssuanceAttempt as u32 {
        let mut a = AcmeIssuanceAttempt::decode(bytes).ok()?;
        replace(&mut a.certificate.as_mut()?.secret);
        *bytes = a.encoded();
    } else if m.header.entity_type == T::Ingress as u32 {
        let mut i = Ingress::decode(bytes).ok()?;
        if let IngressConfig::HttpsConfig(h) = &mut i.config
            && let Some(HttpsConfigCertSource::SecretCertSource(s)) = &mut h.cert_source
        {
            replace(&mut s.secret);
        }
        *bytes = i.encoded();
    } else if m.header.entity_type == T::Deployment as u32 {
        // The signed private indexes do not change during ID assignment.
        if m.parts.len() != 1 {
            return None;
        }
        let mut d = crate::partitions::unredacted::Deployment::decode(bytes).ok()?;
        for pin in &mut d.dependencies.secrets {
            replace(pin);
        }
        *bytes = d.encoded();
    }
    Some(())
}

impl ControlStatement {
    pub fn digest(&self) -> [u8; 32] {
        Sha256::new()
            .chain_update(b"OpenDeploy/control/v1")
            .chain_update(self.encoded())
            .finalize()
            .into()
    }
}
impl MintTerms {
    pub fn digest(&self) -> [u8; 32] {
        Sha256::new()
            .chain_update(b"OpenDeploy/custody-mint/v1")
            .chain_update(self.encoded())
            .finalize()
            .into()
    }
}
impl AuthoredWrite {
    pub fn node_digest(&self, tenant: &[u8; 32], operation: u32) -> [u8; 32] {
        let mut unsigned = self.clone();
        unsigned.signature = None;
        Sha256::new()
            .chain_update(b"OpenDeploy/node-write/v1")
            .chain_update(tenant)
            .chain_update(operation.to_be_bytes())
            .chain_update(unsigned.encoded())
            .finalize()
            .into()
    }
}

impl crate::protocols::MintConfirmation {
    pub fn evidence(&self) -> Option<CustodianContribution> {
        self.write.mint_contribution(&self.recovery)
    }
}
impl AuthoredWrite {
    pub fn mint_contribution(&self, recovery: &AsymmetricWrap) -> Option<CustodianContribution> {
        let [m] = self.mutations.as_slice() else {
            return None;
        };
        if self.author_kind != AuthorKind::Node
            || self.session.is_some()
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

impl crate::protocols::PrimaryMaterialRequest {
    pub fn digest(&self, id: &[u8; 32], leader: u64, standby: u64) -> [u8; 32] {
        let mut unsigned = self.clone();
        unsigned.signature = None;
        Sha256::new()
            .chain_update(b"OpenDeploy/primary-request/v1")
            .chain_update(id)
            .chain_update(leader.to_be_bytes())
            .chain_update(standby.to_be_bytes())
            .chain_update(unsigned.encoded())
            .finalize()
            .into()
    }
}
impl crate::protocols::PrimaryMaterialTransfer {
    pub fn digest(&self) -> [u8; 32] {
        Sha256::new()
            .chain_update(b"OpenDeploy/primary-transfer/v1")
            .chain_update(self.request_hash)
            .chain_update(self.ephemeral)
            .chain_update(&self.ciphertext.0)
            .finalize()
            .into()
    }
}
