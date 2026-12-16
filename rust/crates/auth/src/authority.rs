//! Client-side authority proofs. Read credentials never enter a signature.
use crate::credentials::Credential;
use base64ct::{Base64UrlUnpadded, Encoding};
use datamodel::{
    Record,
    authority::{CopyKey, WriteProof},
    block::WriteEvent,
    entities::core::NonEmptyBytes,
    operation_id::client,
    protocols::AuthoredWrite,
    wire::CoreEvent,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use zeroize::Zeroizing;

/// The client generates a new challenge nonce for every operation.
/// A passkey client puts the challenge in navigator.credentials.get,
/// and fills assertion and signature from the response.
pub fn unsigned(key_id: u64) -> Result<WriteProof, getrandom::Error> {
    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce)?;
    Ok(WriteProof {
        key_id,
        nonce,
        signature: vec![],
        assertion: None,
    })
}

pub fn sign(
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    key_id: u64,
    key: &Ed25519KeyPair,
    admitted: Option<[u8; 32]>,
) -> Result<(), datamodel::codec::Malformed> {
    attach(
        tenant,
        event,
        key,
        unsigned(key_id).map_err(|_| datamodel::codec::Malformed)?,
        admitted,
    )
}

fn attach(
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    key: &Ed25519KeyPair,
    mut proof: WriteProof,
    admitted: Option<[u8; 32]>,
) -> Result<(), datamodel::codec::Malformed> {
    let challenge = proof.challenge(tenant, &CoreEvent::from_full(event), admitted)?;
    proof.signature = key.sign(&challenge).as_ref().to_vec();
    event.signature = Some(NonEmptyBytes(proof.encoded()));
    Ok(())
}

/// Copy writes nothing. Only the fragment contains the single-copy secret.
/// The returned credential is ASCII and clears its bytes on drop.
pub fn copy_link(
    tenant: &[u8; 32],
    issuer: &Ed25519KeyPair,
    signing_key: &datamodel::entities::core::UserSigningKey,
    at: i64,
    parent_id: u64,
    target_user_id: u64,
) -> Result<Credential, getrandom::Error> {
    let seed = Credential::generate()?;
    let key = Ed25519KeyPair::from_seed_unchecked(&seed.0).unwrap();
    let mut create = CopyKey::proposal(
        signing_key,
        at,
        parent_id,
        target_user_id,
        key.public_key().as_ref().try_into().unwrap(),
    );
    let mut proof = unsigned(signing_key.id)?;
    let event = create.signing_event(client::ENTITY_WRITES, None).unwrap();
    let hash = proof.challenge(tenant, &event, None).unwrap();
    proof.signature = issuer.sign(&hash).as_ref().to_vec();
    create.signature = Some(NonEmptyBytes(proof.encoded()));
    let bytes = Zeroizing::new([seed.0.as_slice(), &create.encoded()].concat());
    Ok(Credential(
        Base64UrlUnpadded::encode_string(&bytes).into_bytes(),
    ))
}

pub fn key_create(fragment: &Credential) -> Option<AuthoredWrite> {
    let bytes =
        Zeroizing::new(Base64UrlUnpadded::decode_vec(std::str::from_utf8(&fragment.0).ok()?).ok()?);
    let (seed, evidence) = bytes.split_at_checked(32)?;
    let create = AuthoredWrite::decode(evidence).ok()?;
    let copy = CopyKey::from_create(&create).ok()?;
    Ed25519KeyPair::from_seed_and_public_key(seed, copy.public_key()).ok()?;
    Some(create)
}

/// Verify the ordinary signed key create locally before using the seed.
pub fn redeem(
    tenant: &[u8; 32],
    issuer_public_key: &[u8; 32],
    fragment: &Credential,
    key_id: u64,
    event: &mut WriteEvent,
) -> Option<()> {
    let bytes =
        Zeroizing::new(Base64UrlUnpadded::decode_vec(std::str::from_utf8(&fragment.0).ok()?).ok()?);
    let (seed, evidence) = bytes.split_at_checked(32)?;
    let create = AuthoredWrite::decode(evidence).ok()?;
    let c = CopyKey::from_create(&create).ok()?;
    let proof = WriteProof::decode(&create.signature.as_ref()?.0).ok()?;
    if proof.key_id != c.issuer_id()
        || proof.assertion.is_some()
        || c.operation_id() != event.header.operation_id
        || c.parent_id() != event.header.author
    {
        return None;
    }
    let proposal = create.signing_event(client::ENTITY_WRITES, None).ok()?;
    let challenge = proof.challenge(tenant, &proposal, None).ok()?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, issuer_public_key)
        .verify(&challenge, &proof.signature)
        .ok()?;
    let key = Ed25519KeyPair::from_seed_and_public_key(seed, c.public_key()).ok()?;
    sign(tenant, event, key_id, &key, None).ok()
}

/// A separate proof of possession for the long-lived worker key. Only
/// the invite signature goes into the log as the author of the write.
fn enrollment_message(tenant: &[u8; 32], event: &WriteEvent) -> Option<Vec<u8>> {
    let proof = WriteProof::decode(&event.signature.as_ref()?.0).ok()?;
    let digest = proof
        .challenge(tenant, &CoreEvent::from_full(event), None)
        .ok()?;
    Some([b"OpenDeploy worker enrollment v1".as_slice(), &digest].concat())
}

pub fn sign_enrollment(
    tenant: &[u8; 32],
    event: &WriteEvent,
    seed: &Credential,
) -> Option<Vec<u8>> {
    let message = enrollment_message(tenant, event)?;
    Some(
        crate::vault::node_signer(seed)
            .sign(&message)
            .as_ref()
            .to_vec(),
    )
}

pub fn verify_enrollment(
    tenant: &[u8; 32],
    event: &WriteEvent,
    public: &[u8],
    signature: &[u8],
) -> Option<()> {
    let message = enrollment_message(tenant, event)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public)
        .verify(&message, signature)
        .ok()
}

/// After polling with the pickup secret, prove possession of the exact
/// approved key. The caller pins the tenant and checks the expected owner.
pub fn activate_agent(
    tenant: &[u8; 32],
    owner: u64,
    pickup: &datamodel::protocols::AgentPickup,
    key: &Ed25519KeyPair,
) -> Option<datamodel::protocols::AuthoredWrite> {
    use datamodel::{
        operation_id::client,
        operations::Mutation,
        protocols::{SessionInfo, SessionKind},
    };
    let mut k = pickup.pending_key.clone()?;
    if k.user_id != owner
        || k.public_key != key.public_key().as_ref()
        || k.activated_at.is_some()
        || k.revoked_at.is_some()
        || k.expires_at <= pickup.issued_at
    {
        return None;
    }
    let session = SessionInfo {
        session_id: k.agent_session_id,
        principal_id: k.user_id,
        kind: SessionKind::Agent,
        expires_at: k.expires_at,
    };
    let mut proof = unsigned(k.id).ok()?;
    k.activated_at = Some(pickup.issued_at);
    let mut write = session.write(
        pickup.issued_at,
        [Mutation::Update {
            entity: k.into(),
            version: 2,
        }],
    );
    let event = write
        .signing_event(client::COLLECT_AGENT_SESSION, None)
        .ok()?;
    let digest = proof.challenge(tenant, &event, None).ok()?;
    proof.signature = key.sign(&digest).as_ref().to_vec();
    write.signature = Some(NonEmptyBytes(proof.encoded()));
    Some(write)
}

/// A worker with a pinned tenant signs core reports locally. The
/// reconciler supplies facts and never receives the node's private key.
#[derive(Debug)]
pub struct NodeSigner {
    pub tenant: [u8; 32],
    key: Ed25519KeyPair,
}

impl NodeSigner {
    pub fn local(tenant: [u8; 32], master: &crate::vault::Master) -> Self {
        Self {
            tenant,
            key: master.signer(),
        }
    }

    pub fn new(tenant: [u8; 32], seed: Credential) -> Self {
        Self {
            tenant,
            key: crate::vault::node_signer(&seed),
        }
    }

    pub fn public_key(&self) -> &[u8] {
        self.key.public_key().as_ref()
    }

    pub fn sign(
        &self,
        op: u32,
        write: &mut datamodel::protocols::AuthoredWrite,
        parts: Option<&datamodel::protocols::CustodialWriteParts>,
    ) -> Option<()> {
        if write.author_kind != datamodel::block::AuthorKind::Node || write.session.is_some() {
            return None;
        }
        let mut proof = unsigned(write.author).ok()?;
        let event = write.signing_event(op, parts).ok()?;
        let hash = proof.challenge(&self.tenant, &event, None).ok()?;
        proof.signature = self.key.sign(&hash).as_ref().to_vec();
        write.signature = Some(NonEmptyBytes(proof.encoded()));
        Some(())
    }
}
