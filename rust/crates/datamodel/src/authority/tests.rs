use super::*;
use crate::{
    block::AuthorKind,
    entities::reported::*,
    operations::Mutation,
    protocols::{ProposalHeader, ProposedWrite},
};

const TENANT: [u8; 32] = [7; 32];
const PROOF: WriteProof = WriteProof {
    key_id: 9,
    scheme: ProofScheme::Ed25519,
    signature: Vec::new(),
};

fn proposal(op: u32, changes: Vec<Mutation>) -> ProposedWrite {
    ProposedWrite {
        header: ProposalHeader {
            author_kind: AuthorKind::User,
            author: 2,
            session: None,
            author_time: 10,
            operation_id: op,
            nonce: [8; 8],
        },
        mutations: changes.into_iter().map(Into::into).collect(),
        signature: None,
    }
}

fn digest(event: &CoreEvent) -> [u8; 32] {
    PROOF.challenge(&TENANT, event, None).unwrap()
}

fn session(id: u64) -> UserSession {
    UserSession::from(LogicalUserSession {
        id,
        user_id: 2,
        session_id: NonEmptyString("browser".into()),
        lifetime: 200,
        status: UserSessionStatus::Active,
        requesting_address: String::new(),
        user_agent: String::new(),
        token_hash: Some(NonEmptyBytes(vec![8; 32])),
        user_key_id: Some(9),
    })
}

#[test]
fn digest_covers_both_partitions_in_order_and_survives_id_assignment() {
    // Synthetic mixed proposal for the digest layer. Actual login and
    // key creation are separate operations.
    let mixed = |session_id, key_id| {
        proposal(
            client::PASSKEY_LOGIN,
            vec![
                Mutation::Create(session(session_id).into()),
                Mutation::Create(
                    UserSigningKey {
                        id: key_id,
                        user_id: 2,
                        user_key_id: 9,
                        public_key: [6; 32],
                        lifetime: 100,
                        status: UserSigningKeyStatus::Active,
                    }
                    .into(),
                ),
            ],
        )
    };
    let proposal = mixed(0, 0);
    let event = proposal.signing_event(None).unwrap();
    let expected = [
        b"OpenDeploy/authored-write/v3".as_slice(),
        &TENANT,
        &9u64.to_be_bytes(),
        &Sha256::digest(block_codec::encoded_header(&event.header)),
        &[0, 0],
        &2u32.to_be_bytes(),
        &block_codec::mutation_hash(&proposal.mutations[0]),
        &block_codec::mutation_hash(&proposal.mutations[1]),
    ]
    .concat();
    assert_eq!(
        PROOF.challenge_input(&TENANT, &event, None).unwrap(),
        expected
    );
    let accepted = mixed(3, 4).signing_event(None).unwrap();
    assert_eq!(digest(&event), digest(&accepted));
    let mut changed = accepted.clone();
    changed.mutations[0].commitments[0][0] ^= 1;
    assert_ne!(digest(&event), digest(&changed));
    let mut reordered = accepted;
    reordered.mutations.swap(0, 1);
    assert_ne!(digest(&event), digest(&reordered));
}

#[test]
fn existing_instance_identity_is_signed_on_the_first_status() {
    let status = |instance_id| {
        let mut write = proposal(
            cluster::INSTANCE_STATUSES,
            vec![Mutation::Create(
                InstanceStatus::from(LogicalInstanceStatus {
                    instance_id,
                    updated_at: 10,
                    preparer: None,
                    runner: None,
                })
                .into(),
            )],
        );
        write.header.author_kind = AuthorKind::Node;
        write.header.session = None;
        write.signing_event(None).unwrap()
    };
    assert_ne!(digest(&status(7)), digest(&status(8)));
}

fn agent(token: Option<AgentToken>) -> AgentSession {
    AgentSession::from(LogicalAgentSession {
        id: 5,
        session_id: NonEmptyString("agent".into()),
        user_id: 2,
        status: if token.is_some() {
            AgentSessionStatus::Active
        } else {
            AgentSessionStatus::Approved
        },
        requesting_address: String::new(),
        approval_code: None,
        token,
        invite: Some(1),
        requested_signing_key: Some([4; 32]),
        signing_key_id: Some(6),
    })
}

fn token() -> AgentToken {
    AgentToken {
        hash: Some(NonEmptyBytes(vec![5; 32])),
        prefix: NonEmptyString("a".into()),
        lifetime: 200,
    }
}

fn update(value: impl Into<Entity>) -> Mutation {
    Mutation::Update {
        entity: value.into(),
        version: 2,
    }
}

#[test]
fn account_decisions_bind_the_complete_profile() {
    for (op, status) in [
        (client::USER_APPROVAL, UserStatus::Active),
        (client::REDEEM_RECOVERY, UserStatus::RecoveringLocked),
    ] {
        let user = User::from(LogicalUser {
            id: 3,
            name: Some(NonEmptyString("Alice".into())),
            email: Some(NonEmptyString("alice@example.org".into())),
            web_authn_id: vec![8; 32],
            status,
            invite: Some(1),
        });
        let challenge = |user| {
            let event = proposal(op, vec![update(user)])
                .signing_event(None)
                .unwrap();
            let admission = (op == client::USER_APPROVAL).then_some([9; 32]);
            PROOF.challenge(&TENANT, &event, admission).unwrap()
        };
        let signed = challenge(user.clone());
        let mut edited = user.clone();
        edited.redacted.email = None;
        assert_ne!(signed, challenge(edited));
        let mut edited = user;
        edited.redacted.web_authn_id.clear();
        assert_ne!(signed, challenge(edited));
    }
}

#[test]
fn only_agent_authored_collection_requires_a_nonce() {
    let mut header: crate::block::EventHeader = proposal(client::COLLECT_AGENT_SESSION, vec![])
        .header
        .into();
    header.author_kind = AuthorKind::Agent;
    assert!(header.requires_nonce());
    header.author_kind = AuthorKind::Node;
    assert!(!header.requires_nonce());
}

#[test]
fn key_changes_have_no_implicit_session_mutations() {
    let mut key = AgentSigningKey {
        id: 6,
        user_id: 2,
        user_key_id: Some(9),
        public_key: [4; 32],
        lifetime: 100,
        status: AgentSigningKeyStatus::AwaitingCollection,
    };
    for (op, status) in [
        (
            client::APPROVE_AGENT_KEY,
            AgentSigningKeyStatus::AwaitingCollection,
        ),
        (client::COLLECT_AGENT_SESSION, AgentSigningKeyStatus::Active),
        (
            client::REVOKE_AGENT_SIGNING_KEY,
            AgentSigningKeyStatus::Revoked,
        ),
    ] {
        key.status = status;
        let change = if op == client::APPROVE_AGENT_KEY {
            Mutation::Create(key.clone().into())
        } else {
            update(key.clone())
        };
        let mut write = proposal(op, vec![change]);
        if op == client::COLLECT_AGENT_SESSION {
            write.header.author_kind = AuthorKind::Agent;
        }
        let signed = write.signing_event(None).unwrap();
        assert!(signed.header.session.is_none());
        let mut changed = signed.clone();
        changed.mutations[0].header.version += 1;
        assert_ne!(digest(&signed), digest(&changed));
        write.mutations.push(update(agent(Some(token()))).into());
        assert_ne!(digest(&signed), digest(&write.signing_event(None).unwrap()));
    }
}
