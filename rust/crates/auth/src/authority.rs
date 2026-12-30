//! Client-side authority proofs over the complete ordered proposal.
use crate::credentials::Credential;
use base64ct::{Base64UrlUnpadded, Encoding};
use datamodel::{
    Record,
    authority::{CopyKey, ProofScheme, WriteProof},
    block::WriteEvent,
    entities::core::{NonEmptyBytes, RootSignature, RootWriteProof},
    operation_id::client,
    protocols::{
        AgentAccessIntent, AgentAccessRequest, AgentPickup, ProposedWrite, SessionInfo,
        SessionKind, SignedLinkCheck,
    },
    wire::CoreEvent,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use zeroize::Zeroizing;

pub fn unsigned(key_id: u64) -> WriteProof {
    WriteProof {
        key_id,
        scheme: ProofScheme::Ed25519,
        signature: vec![],
    }
}

pub fn sign(
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    key_id: u64,
    key: &Ed25519KeyPair,
    context: Option<[u8; 32]>,
) -> Result<(), datamodel::codec::Malformed> {
    event
        .header
        .nonce
        .get_or_insert_with(ProposedWrite::fresh_nonce);
    attach(tenant, event, key, unsigned(key_id), context)
}

fn root_proof(
    existing: Option<&NonEmptyBytes>,
    control_seq: u32,
    author: u64,
    challenge: Option<[u8; 32]>,
    signer: &crate::vault::RootSigner,
) -> Option<NonEmptyBytes> {
    let mut proof = match existing {
        Some(encoded) => RootWriteProof::decode(&encoded.0).ok()?,
        None => RootWriteProof { signatures: vec![] },
    };
    if author != u64::from(control_seq) || proof.signatures.iter().any(|s| s.signer_id == signer.id)
    {
        return None;
    }
    proof.signatures.push(RootSignature {
        signer_id: signer.id,
        signature: signer.sign(&challenge?),
    });
    proof.signatures.sort_by_key(|s| s.signer_id);
    Some(NonEmptyBytes(proof.encoded()))
}

/// Add the signature of one signer of the root to a write of the root.
/// The write names the control head whose root signers approve it: its
/// author is the `control_seq` of that head. The proof keeps its
/// signatures by increasing signer ID.
pub fn sign_root(
    cluster: &[u8; 32],
    control_seq: u32,
    control_head: &[u8; 32],
    event: &mut WriteEvent,
    context: Option<[u8; 32]>,
    signer: &crate::vault::RootSigner,
) -> Option<()> {
    let challenge =
        RootWriteProof::challenge(cluster, control_head, &CoreEvent::from_full(event), context)
            .ok();
    event.signature = Some(root_proof(
        event.signature.as_ref(),
        control_seq,
        event.header.author,
        challenge,
        signer,
    )?);
    Some(())
}

/// The same signature on a write that the root proposes to the leader.
pub fn sign_root_proposal(
    cluster: &[u8; 32],
    control_seq: u32,
    control_head: &[u8; 32],
    write: &mut ProposedWrite,
    signer: &crate::vault::RootSigner,
) -> Option<()> {
    let challenge = write.signing_event(None).ok().and_then(|event| {
        RootWriteProof::challenge(cluster, control_head, &event, write.signing_context_hint).ok()
    });
    write.signature = Some(root_proof(
        write.signature.as_ref(),
        control_seq,
        write.header.author,
        challenge,
        signer,
    )?);
    Some(())
}

/// The native signer hashes this input with SHA-256 and returns fixed-width
/// r || s. A prehashed signing API can use WriteProof::challenge directly.
pub fn sign_p256(
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    key_id: u64,
    context: Option<[u8; 32]>,
    signer: impl FnOnce(&[u8]) -> Option<[u8; 64]>,
) -> Option<()> {
    event
        .header
        .nonce
        .get_or_insert_with(ProposedWrite::fresh_nonce);
    let mut proof = WriteProof {
        key_id,
        scheme: ProofScheme::P256,
        signature: Vec::new(),
    };
    let input = proof
        .challenge_input(tenant, &CoreEvent::from_full(event), context)
        .ok()?;
    proof.signature = signer(&input)?.to_vec();
    event.signature = Some(NonEmptyBytes(proof.encoded()));
    Some(())
}

fn attach(
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    key: &Ed25519KeyPair,
    mut proof: WriteProof,
    context: Option<[u8; 32]>,
) -> Result<(), datamodel::codec::Malformed> {
    let challenge = proof.challenge(tenant, &CoreEvent::from_full(event), context)?;
    proof.signature = key.sign(&challenge).as_ref().to_vec();
    event.signature = Some(NonEmptyBytes(proof.encoded()));
    Ok(())
}

/// Submit the signed create before building the URL with its assigned ID.
#[derive(Debug)]
pub struct PreparedLink {
    pub create: ProposedWrite,
    tenant: [u8; 32],
    seed: Credential,
}

impl PreparedLink {
    pub fn fragment(&self, key_id: u64) -> Credential {
        let copy = CopyKey::from_create(&self.create).expect("prepared link");
        let mut bytes = Zeroizing::new(Vec::with_capacity(80));
        bytes.extend(self.tenant);
        if matches!(copy, CopyKey::Node(_) | CopyKey::Agent(_)) {
            bytes.extend(copy.parent_id().to_be_bytes());
        }
        bytes.extend(key_id.to_be_bytes());
        bytes.extend(&self.seed.0);
        Credential(Base64UrlUnpadded::encode_string(&bytes).into_bytes())
    }
}

pub fn copy_agent_link(
    tenant: &[u8; 32],
    issuer: &Ed25519KeyPair,
    signing_key: &datamodel::entities::core::UserSigningKey,
    at: i64,
    invite: u64,
) -> Result<PreparedLink, getrandom::Error> {
    copy(tenant, issuer, signing_key, |public| {
        CopyKey::agent_proposal(signing_key, at, invite, public)
    })
}

pub fn copy_link(
    tenant: &[u8; 32],
    issuer: &Ed25519KeyPair,
    signing_key: &datamodel::entities::core::UserSigningKey,
    at: i64,
    parent_id: u64,
    target_user_id: u64,
) -> Result<PreparedLink, getrandom::Error> {
    copy(tenant, issuer, signing_key, |public| {
        CopyKey::proposal(signing_key, at, parent_id, target_user_id, public)
    })
}

pub fn copy_node_link(
    tenant: &[u8; 32],
    issuer: &Ed25519KeyPair,
    signing_key: &datamodel::entities::core::UserSigningKey,
    at: i64,
    invite: u64,
) -> Result<PreparedLink, getrandom::Error> {
    copy(tenant, issuer, signing_key, |public| {
        CopyKey::node_proposal(signing_key, at, invite, public)
    })
}

fn copy(
    tenant: &[u8; 32],
    issuer: &Ed25519KeyPair,
    signing_key: &datamodel::entities::core::UserSigningKey,
    proposal: impl FnOnce([u8; 32]) -> ProposedWrite,
) -> Result<PreparedLink, getrandom::Error> {
    let seed = Credential::generate()?;
    let key = Ed25519KeyPair::from_seed_unchecked(&seed.0).unwrap();
    let mut create = proposal(key.public_key().as_ref().try_into().unwrap());
    let mut proof = unsigned(signing_key.id);
    let event = create.signing_event(None).unwrap();
    let hash = proof.challenge(tenant, &event, None).unwrap();
    proof.signature = issuer.sign(&hash).as_ref().to_vec();
    create.signature = Some(NonEmptyBytes(proof.encoded()));
    Ok(PreparedLink {
        create,
        tenant: *tenant,
        seed,
    })
}

struct Link {
    tenant: [u8; 32],
    parent: Option<u64>,
    id: u64,
    key: Ed25519KeyPair,
}

fn parse_link(fragment: &Credential, operation: u32) -> Option<Link> {
    let bytes =
        Zeroizing::new(Base64UrlUnpadded::decode_vec(std::str::from_utf8(&fragment.0).ok()?).ok()?);
    let (tenant, rest) = bytes.split_at_checked(32)?;
    let (parent, rest) = match operation {
        client::ENROLLMENT_REQUEST | client::REQUEST_AGENT_SESSION => {
            let (id, rest) = rest.split_at_checked(8)?;
            let id = u64::from_be_bytes(id.try_into().ok()?);
            if id == 0 {
                return None;
            }
            (Some(id), rest)
        }
        client::ACCEPT_INVITE | client::REDEEM_RECOVERY => (None, rest),
        _ => return None,
    };
    let (id, rest) = rest.split_at_checked(8)?;
    let id = u64::from_be_bytes(id.try_into().ok()?);
    if id == 0 {
        return None;
    }
    let seed: &[u8; 32] = rest.try_into().ok()?;
    Some(Link {
        tenant: tenant.try_into().ok()?,
        parent,
        id,
        key: Ed25519KeyPair::from_seed_unchecked(seed).ok()?,
    })
}

pub fn node_link(fragment: &Credential) -> Option<([u8; 32], u64, u64)> {
    let link = parse_link(fragment, client::ENROLLMENT_REQUEST)?;
    Some((link.tenant, link.parent?, link.id))
}

pub fn signed_link_check(fragment: &Credential, operation_id: u32) -> Option<SignedLinkCheck> {
    let link = parse_link(fragment, operation_id)?;
    let proof = link
        .key
        .sign(&SignedLinkCheck::digest(operation_id, link.id));
    Some(SignedLinkCheck {
        operation_id,
        key_id: link.id,
        proof: proof.as_ref().try_into().unwrap(),
    })
}

/// Check the registered copy and local cluster pin before signing redemption.
pub fn redeem(
    tenant: &[u8; 32],
    copy: &CopyKey,
    fragment: &Credential,
    event: &mut WriteEvent,
) -> Option<()> {
    let link = parse_link(fragment, event.header.operation_id)?;
    if link.tenant != *tenant
        || copy.id() != link.id
        || copy.operation_id() != event.header.operation_id
        || copy.parent_id() != event.header.author
        || link.parent.is_some_and(|id| id != copy.parent_id())
        || link.key.public_key().as_ref() != copy.public_key()
    {
        return None;
    }
    sign(tenant, event, link.id, &link.key, None).ok()
}

fn agent_request_message(cluster: &[u8; 32], intent: &AgentAccessIntent) -> Vec<u8> {
    [
        b"OpenDeploy/agent-request/v1".as_slice(),
        cluster,
        &intent.encoded(),
    ]
    .concat()
}

/// Bind both the invitation and its registered copy to the requested agent key.
pub fn agent_request(
    cluster: &[u8; 32],
    invite: u64,
    key_id: u64,
    link_key: &Ed25519KeyPair,
    signing_key: [u8; 32],
    author_time: i64,
) -> AgentAccessRequest {
    let intent = AgentAccessIntent {
        invite,
        key_id,
        signing_key,
        author_time,
        nonce: ProposedWrite::fresh_nonce(),
    };
    let signature = link_key
        .sign(&agent_request_message(cluster, &intent))
        .as_ref()
        .try_into()
        .unwrap();
    AgentAccessRequest { intent, signature }
}

pub fn verify_agent_request(
    cluster: &[u8; 32],
    public: &[u8; 32],
    request: &AgentAccessRequest,
) -> bool {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public)
        .verify(
            &agent_request_message(cluster, &request.intent),
            &request.signature,
        )
        .is_ok()
}

/// Prepare the activation inside CollectAgentSession. The caller pins the
/// cluster and owner, and retains this approval for explicit key revocation.
pub fn activate_agent(
    tenant: &[u8; 32],
    owner: u64,
    pickup: &AgentPickup,
    key: &Ed25519KeyPair,
) -> Option<ProposedWrite> {
    agent_transition(tenant, owner, pickup, key, None)
}

/// Revoke the agent's signing authority. Read access can be closed
/// independently with RevokeAgentSession.
pub fn revoke_agent_signing_key(
    session: &SessionInfo,
    approval: &AgentPickup,
    now: i64,
    key: &Ed25519KeyPair,
) -> Option<ProposedWrite> {
    if session.kind != SessionKind::Agent || now >= session.expires_at {
        return None;
    }
    agent_transition(
        &session.cluster,
        session.principal_id,
        approval,
        key,
        Some(now),
    )
}

fn agent_transition(
    tenant: &[u8; 32],
    owner: u64,
    approval: &AgentPickup,
    key: &Ed25519KeyPair,
    revoke_at: Option<i64>,
) -> Option<ProposedWrite> {
    use datamodel::{
        authority::MAX_AGENT_LIFETIME,
        block::AuthorKind,
        entities::{core::AgentSigningKeyStatus, reported::AgentSessionStatus},
        operations::Mutation,
        protocols::ProposalHeader,
    };
    let mut binding = approval.pending_key.clone()?;
    if approval.cluster != *tenant
        || approval.status != AgentSessionStatus::Approved
        || binding.id == 0
        || owner == 0
        || binding.user_id != owner
        || binding.public_key != key.public_key().as_ref()
        || binding.status != AgentSigningKeyStatus::AwaitingCollection
        || matches!(binding.user_key_id, None | Some(0))
        || !(1..=MAX_AGENT_LIFETIME).contains(&binding.lifetime)
    {
        return None;
    }
    let (operation_id, version) = if revoke_at.is_some() {
        binding.status = AgentSigningKeyStatus::Revoked;
        (client::REVOKE_AGENT_SIGNING_KEY, 3)
    } else {
        binding.status = AgentSigningKeyStatus::Active;
        (client::COLLECT_AGENT_SESSION, 2)
    };
    let key_id = binding.id;
    let mut write = ProposedWrite {
        signing_context_hint: None,
        header: ProposalHeader {
            author_kind: AuthorKind::Agent,
            author: owner,
            session: None,
            author_time: revoke_at.unwrap_or(approval.issued_at),
            operation_id,
            nonce: ProposedWrite::fresh_nonce(),
        },
        mutations: vec![
            Mutation::Update {
                entity: binding.into(),
                version,
            }
            .into(),
        ],
        signature: None,
    };
    let mut proof = unsigned(key_id);
    let event = write.signing_event(None).ok()?;
    let digest = proof.challenge(tenant, &event, None).ok()?;
    proof.signature = key.sign(&digest).as_ref().to_vec();
    write.signature = Some(NonEmptyBytes(proof.encoded()));
    Some(write)
}

/// A worker with a pinned tenant signs core reports locally. The
/// reconciler supplies facts and never receives the signing key.
#[derive(Debug)]
pub struct NodeSigner {
    pub tenant: [u8; 32],
    key: Ed25519KeyPair,
}

impl NodeSigner {
    pub fn local(tenant: [u8; 32], node_keys: &crate::vault::NodeKeys) -> Self {
        Self::new(tenant, node_keys.machine_keys())
    }

    pub fn new(tenant: [u8; 32], machine_keys: &crate::node::MachineKeys) -> Self {
        Self {
            tenant,
            key: machine_keys.signer(),
        }
    }

    pub fn public_key(&self) -> &[u8] {
        self.key.public_key().as_ref()
    }

    /// A node signs only the fresh runtime request built for its own pin.
    pub fn sign_release(&self, request: &mut datamodel::protocols::ReleaseRequest) -> Option<()> {
        use datamodel::protocols::{ReleasePurpose, Requester};
        if request.context.cluster != self.tenant
            || request.context.requester != Requester::Node
            || match request.context.purpose {
                ReleasePurpose::RuntimeInput => request.context.instance_id.is_some(),
                ReleasePurpose::SourceFetch => !matches!(request.context.instance_id, Some(1..)),
                ReleasePurpose::SessionReveal => true,
            }
        {
            return None;
        }
        request.signature = self.key.sign(&request.digest()).as_ref().try_into().ok()?;
        Some(())
    }

    pub fn sign(
        &self,
        write: &mut ProposedWrite,
        parts: Option<&datamodel::protocols::CustodialWriteParts>,
    ) -> Option<()> {
        if !matches!(
            write.header.author_kind,
            datamodel::block::AuthorKind::Node | datamodel::block::AuthorKind::ControlPrincipal
        ) || write.header.session.is_some()
        {
            return None;
        }
        let mut proof = unsigned(write.header.author);
        let event = write.signing_event(parts).ok()?;
        let hash = proof.challenge(&self.tenant, &event, None).ok()?;
        proof.signature = self.key.sign(&hash).as_ref().to_vec();
        write.signature = Some(NonEmptyBytes(proof.encoded()));
        Some(())
    }
}

#[test]
fn link_keys_only_authorise_the_registration_operation() {
    let key = Ed25519KeyPair::from_seed_unchecked(&[3; 32]).unwrap();
    let issuer = datamodel::entities::core::UserSigningKey {
        id: 1,
        user_id: 2,
        user_key_id: 3,
        public_key: key.public_key().as_ref().try_into().unwrap(),
        lifetime: 500,
        status: datamodel::entities::core::UserSigningKeyStatus::Active,
    };
    let link = copy_link(&[1; 32], &key, &issuer, 10, 1, 0).unwrap();
    let mut proposal = link.create;
    assert_eq!(proposal.header.operation_id, client::REGISTER_LINK_KEY);
    assert!(proposal.header.session.is_none());
    proposal.header.operation_id = client::ENTITY_WRITES;
    assert!(CopyKey::from_create(&proposal).is_err());
}

#[test]
fn a_write_of_the_root_names_its_control_head_and_keeps_its_signers_in_order() {
    use crate::vault::{RootSigner, verify_control_key};
    use datamodel::entities::core::{ExternalSigningKey, UserKeyMaterial};
    let (cluster, head) = ([1; 32], [2; 32]);
    let [a, b, c] = [1, 2, 3].map(|id| {
        let key = Ed25519KeyPair::from_seed_unchecked(&[id as u8; 32]).unwrap();
        RootSigner::new(id, key)
    });
    let material = UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
        public_key: [5; 32],
    });
    let mut write =
        datamodel::authority::admin_proposal(7, 100, [9; 8], "admin".into(), vec![1], material);
    assert!(sign_root_proposal(&cluster, 7, &head, &mut write, &b).is_none());
    write.signing_context_hint = Some([6; 32]);
    assert!(sign_root_proposal(&cluster, 8, &head, &mut write, &b).is_none());
    assert!(write.signature.is_none());
    sign_root_proposal(&cluster, 7, &head, &mut write, &c).unwrap();
    sign_root_proposal(&cluster, 7, &head, &mut write, &a).unwrap();
    assert!(sign_root_proposal(&cluster, 7, &head, &mut write, &a).is_none());
    let proof = RootWriteProof::decode(&write.signature.as_ref().unwrap().0).unwrap();
    let event = write.signing_event(None).unwrap();
    let challenge =
        RootWriteProof::challenge(&cluster, &head, &event, write.signing_context_hint).unwrap();
    assert_eq!(proof.signatures.len(), 2);
    for (signature, signer) in proof.signatures.iter().zip([&a, &c]) {
        assert_eq!(signature.signer_id, signer.id);
        let key = signer.public().keys.signing_key;
        assert!(verify_control_key(&key, &challenge, &signature.signature));
        for (cluster, head) in [([3; 32], head), (cluster, [3; 32])] {
            let other =
                RootWriteProof::challenge(&cluster, &head, &event, write.signing_context_hint)
                    .unwrap();
            assert!(!verify_control_key(&key, &other, &signature.signature));
        }
    }
}

#[test]
fn python_agent_request_matches_the_invitation_and_cluster() {
    // AgentAccessRequest in the published encoding guide.
    let bytes = data_encoding::HEXLOWER
        .decode(
            concat!(
                "0a3708031220ed4928c628d1c2c6eae90338905995612959273a5c63f93636c14614ac8737d1",
                "1880a0abfef9622208010203040506070828051240",
                "1aefef90d9f6dd76475f06053e1f69a3c7cc767ba053ffe6a6c71ebb935eafe1",
                "2b68bb1c40d482fec6e3fadb89ec05d65b16b3df7827611b4701c5cde62aeb0f",
            )
            .as_bytes(),
        )
        .unwrap();
    let mut request = AgentAccessRequest::decode(&bytes).unwrap();
    let seed = std::array::from_fn::<_, 32, _>(|i| i as u8);
    let issuer = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let public = issuer.public_key().as_ref().try_into().unwrap();
    assert!(verify_agent_request(&[8; 32], public, &request));
    assert!(!verify_agent_request(&[9; 32], public, &request));
    assert_eq!(request.intent.key_id, 5);
    request.intent.key_id = 8;
    assert!(!verify_agent_request(&[8; 32], public, &request));
    request.intent.key_id = 5;
    request.intent.signing_key[0] ^= 1;
    assert!(!verify_agent_request(&[8; 32], public, &request));
}

#[test]
fn python_agent_signs_the_reviewed_space_history() {
    // opendeploy.py, updating SpaceServiceAccount(1) in space 7.
    let bytes = data_encoding::HEXLOWER
        .decode(
            concat!(
                "0a150809100220c801289c8004320801020304050607081218170a080820100218012002",
                "120b0a0908011203626f7418071a48080112440a420a40",
                "2911b75fc208553b6e6ef4580f65a47c879520184a5ef5d82ea551b644be2717",
                "8ed3f42724ef714d68e906e155689b54c94d9c017563e925d20290c6cd28a10f",
                "2220c728dfd8ac5d3cc67e39e5142bd6546e47e1debea94c7b5cd75f226b4bc939c5",
            )
            .as_bytes(),
        )
        .unwrap();
    let mut write = ProposedWrite::decode(&bytes).unwrap();
    assert_eq!(write.encoded(), bytes);
    let cluster = std::array::from_fn(|i| i as u8);
    let previous = std::collections::BTreeMap::from([(7, [1; 32])]);
    let context = datamodel::authorisation::predecessors(&cluster, &previous);
    assert_eq!(write.signing_context_hint.take(), context);
    let proof = WriteProof::decode(&write.signature.as_ref().unwrap().0).unwrap();
    let event = write.signing_event(None).unwrap();
    let signer = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
    let public =
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, signer.public_key());
    let digest = proof.challenge(&cluster, &event, context).unwrap();
    public.verify(&digest, &proof.signature).unwrap();
    let unbound = proof.challenge(&cluster, &event, None).unwrap();
    assert!(public.verify(&unbound, &proof.signature).is_err());
}

#[test]
fn agent_proposals_bind_the_key_independently_of_read_sessions() {
    use datamodel::{
        block::AuthorKind,
        control::WriteTrust,
        entities::{
            core::{AgentSigningKey, AgentSigningKeyStatus},
            reported::AgentSessionStatus,
        },
    };
    let signer = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
    for trust in [WriteTrust::TrustedLeader, WriteTrust::VerifiedWrites] {
        let mut offer = AgentPickup {
            status: AgentSessionStatus::Approved,
            issued_at: 100,
            cluster: [1; 32],
            pending_key: Some(AgentSigningKey {
                id: 1,
                user_id: 2,
                user_key_id: Some(3),
                public_key: signer.public_key().as_ref().try_into().unwrap(),
                lifetime: 500,
                status: AgentSigningKeyStatus::AwaitingCollection,
            }),
        };
        let session = SessionInfo {
            session_id: 4,
            principal_id: 2,
            cluster: offer.cluster,
            kind: SessionKind::Agent,
            write_trust: trust,
            observed_block: 1,
            expires_at: 700,
        };
        let activate = |offer: &AgentPickup| activate_agent(&session.cluster, 2, offer, &signer);
        let revoke = |s: &SessionInfo| revoke_agent_signing_key(s, &offer, 200, &signer);
        for (mut write, op, version, status) in [
            (
                activate(&offer).unwrap(),
                client::COLLECT_AGENT_SESSION,
                2,
                AgentSigningKeyStatus::Active,
            ),
            (
                revoke(&session).unwrap(),
                client::REVOKE_AGENT_SIGNING_KEY,
                3,
                AgentSigningKeyStatus::Revoked,
            ),
        ] {
            assert_eq!(write.header.operation_id, op);
            assert_eq!(write.header.author_kind, AuthorKind::Agent);
            assert_eq!(write.header.author, 2);
            assert!(write.header.session.is_none());
            let [mutation] = write.mutations.as_slice() else {
                panic!("expected one key update")
            };
            assert_eq!(mutation.header.version, version);
            let binding =
                AgentSigningKey::decode(mutation.body.payload.as_deref().unwrap()).unwrap();
            assert_eq!(binding.status, status);
            let sig = write.signature.as_ref().unwrap();
            let proof = WriteProof::decode(&sig.0).unwrap();
            let verify = |w: &ProposedWrite| {
                let public = ring::signature::UnparsedPublicKey::new(
                    &ring::signature::ED25519,
                    signer.public_key(),
                );
                proof
                    .challenge(&session.cluster, &w.signing_event(None).unwrap(), None)
                    .is_ok_and(|digest| public.verify(&digest, &proof.signature).is_ok())
            };
            assert!(verify(&write));
            write.header.author_kind = AuthorKind::User;
            assert!(!verify(&write));
        }
        assert!(
            revoke(&SessionInfo {
                session_id: 8,
                ..session.clone()
            })
            .is_some()
        );
        assert!(
            revoke(&SessionInfo {
                kind: SessionKind::User,
                ..session.clone()
            })
            .is_none()
        );
        assert!(activate_agent(&[2; 32], 2, &offer, &signer).is_none());
        assert!(activate_agent(&session.cluster, 3, &offer, &signer).is_none());
        let mut invalid = offer.clone();
        invalid.pending_key.as_mut().unwrap().id = 0;
        assert!(activate(&invalid).is_none());
        let mut invalid = offer.clone();
        invalid.pending_key.as_mut().unwrap().user_key_id = None;
        assert!(activate(&invalid).is_none());
        offer.status = AgentSessionStatus::Active;
        assert!(activate(&offer).is_none());
        offer.status = AgentSessionStatus::Approved;
        offer.pending_key.as_mut().unwrap().status = AgentSigningKeyStatus::Revoked;
        assert!(activate(&offer).is_none());
    }
}
