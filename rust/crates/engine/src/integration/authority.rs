//! Exercise signed history through the same serialised frames workers see.
//! Reseal bad events as the legitimate leader to isolate author checks.
use super::*;
use crate::{
    operations::system,
    verifier::{AuthorityPolicy, CoreVerifier},
};
use AuthorKind as Kind;
use EventHeaderSession::*;
use Mutation::*;
use auth::authority::{copy_link, key_create, redeem, sign};
use datamodel::{
    Record,
    authority::admission,
    block::{StreamHead, WriteEvent},
    operation_id::client::*,
    wire::{CoreEvent, CoreStreamFrame},
};
use datamodel::{authority::CopyKey, protocols::AuthoredWrite};
use ring::signature::{Ed25519KeyPair, KeyPair};

fn pair(n: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[n; 32]).unwrap()
}
fn pk(n: u8) -> [u8; 32] {
    pair(n).public_key().as_ref().try_into().unwrap()
}
fn issuer_key() -> UserSigningKey {
    UserSigningKey {
        id: 1,
        user_key_id: 1,
        user_id: 1,
        session_id: 1,
        public_key: pk(5),
        expires_at: 999,
        revoked_at: None,
    }
}

fn assigned_create(create: AuthoredWrite, id: u64) -> WriteEvent {
    let key = CopyKey::from_create(&create).unwrap();
    let header = create.signing_event(ENTITY_WRITES, None).unwrap().header;
    WriteEvent {
        header,
        signature: create.signature,
        mutations: vec![Mutation::Create(key.assigned(id)).into()],
    }
}

fn credential(id: u64, user_id: u64, seed: u8) -> UserKey {
    UserKey {
        id,
        user_id,
        material: UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
            public_key: pk(seed),
        }),
        revoked_at: None,
        label: String::new(),
    }
}
fn event(op: u32, kind: Kind, id: u64, changes: Vec<Mutation>) -> WriteEvent {
    WriteEvent {
        header: EventHeader {
            author_kind: kind,
            author: id,
            session: None,
            author_time: 23,
            operation_id: op,
        },
        mutations: changes.into_iter().map(Into::into).collect(),
        signature: None,
    }
}
fn create(v: impl Into<Entity>) -> Mutation {
    Create(v.into())
}
fn update(v: impl Into<Entity>, version: u32) -> Mutation {
    Update {
        entity: v.into(),
        version,
    }
}

struct Chain {
    tenant: [u8; 32],
    verifier: CoreVerifier,
    head: StreamHead,
    seq: u64,
}

pub(super) fn trusted_genesis() -> Result<(ControlRecord, Node, RootKey)> {
    let (_, events) = genesis();
    let payload = |i: usize, j: usize| events[i].mutations[j].body.payload.as_deref().unwrap();
    let mut founding = ControlRecord::decode(payload(0, 0))?;
    founding.statement.policy.write_trust = WriteTrust::TrustedPrimary;
    founding.signatures.clear();
    Ok((
        founding,
        Node::decode(payload(0, 1))?,
        RootKey::decode(payload(1, 0))?,
    ))
}

fn genesis() -> (Chain, Vec<WriteEvent>) {
    let root = RootKey {
        id: 1,
        signing_public_key: pk(3),
        kdf_salt: NonEmptyBytes(vec![1; 16]),
        revoked_at: None,
        recovery_public_key: WrapKey {
            scheme: RecoveryScheme::HpkeX25519,
            public_key: NonEmptyBytes(vec![1; 32]),
        },
        smk_recovery: SmkRecovery::Symmetric,
    };
    let mut primary = node();
    primary.unredacted.signing_public_key = NonEmptyBytes(pk(2).to_vec());
    let statement = ControlStatement {
        sequence: PositiveU64(1),
        parent: ControlStatementParent::ControlGenesis(ControlGenesis {
            nonce: [4; 32],
            root_commitment: root.initial_commitment(),
        }),
        leader: ControlMember {
            node_id: 1,
            signing_public_key: primary.unredacted.signing_public_key.clone(),
        },
        standbys: vec![],
        policy: ControlPolicy {
            write_trust: datamodel::entities::core::WriteTrust::VerifiedWrites,
            root_signing_public_key: NonEmptyBytes(pk(1).to_vec()),
            authorities: vec![],
            promotion_quorum: None,
        },
    };
    let tenant = statement.digest();
    let control = ControlRecord {
        id: 1,
        statement,
        signatures: vec![ControlSignature {
            signer: ControlSignatureSigner::ControlRootSigner(ControlRootSigner {}),
            signature: NonEmptyBytes(pair(1).sign(&tenant).as_ref().to_vec()),
        }],
    };
    let chain = Chain {
        tenant,
        verifier: CoreVerifier::authenticated(AuthorityPolicy {
            tenant,
            rp_id: "example.org".into(),
            origin: "https://example.org".into(),
            allow_external_keys: true,
            verify_invites: false,
        }),
        head: StreamHead {
            hash: [0; 32],
            state_root: [0; 32],
            write_seq: 0,
        },
        seq: 0,
    };
    let events = vec![
        event(
            crate::control::APPLY_CONTROL,
            Kind::RootKey,
            0,
            vec![create(control), create(primary)],
        ),
        event(
            system::BOOTSTRAP_ACCESS,
            Kind::RootKey,
            0,
            vec![create(root)],
        ),
        event(
            system::BOOTSTRAP_CLUSTER,
            Kind::Node,
            1,
            builtin::templates().into_iter().map(create).collect(),
        ),
    ];
    (chain, events)
}

impl Chain {
    fn frame(&self, writes: &[WriteEvent]) -> CoreStreamFrame {
        let mut f = CoreStreamFrame {
            time: 23,
            epoch: 1,
            block_seq: self.seq + 1,
            signature: vec![],
            reported_head_hash: [5; 32],
            core_head: StreamHead {
                write_seq: self.head.write_seq + writes.len() as u64,
                ..self.head.clone()
            },
            events: writes.iter().map(CoreEvent::from_full).collect(),
        };
        f.core_head.hash = f.stream_hash(&self.head.hash);
        f.signature = pair(2).sign(&f.seal_digest(&self.tenant)).as_ref().to_vec();
        CoreStreamFrame::decode(&f.encoded()).unwrap()
    }

    fn push(&mut self, writes: &[WriteEvent]) -> Result<()> {
        let f = self.frame(writes);
        self.verifier.apply(&f)?;
        self.head = f.core_head;
        self.seq = f.block_seq;
        Ok(())
    }

    fn signed(&self, op: u32, changes: Vec<Mutation>, seed: u8) -> WriteEvent {
        let mut e = event(op, Kind::User, 1, changes);
        e.header.session = Some(UserSessionId(1));
        sign(&self.tenant, &mut e, 1, &pair(seed), None).unwrap();
        e
    }
}

fn admin() -> User {
    let mut u = invites::invited("admin");
    u.unredacted.id = 1;
    u.unredacted.status = UserStatus::Active;
    u.unredacted.invite = None;
    u.redacted.password_hash = None;
    u
}

fn start() -> Result<Chain> {
    start_with(false)
}

fn start_with(verify_invites: bool) -> Result<Chain> {
    let (mut c, genesis) = genesis();
    c.verifier = CoreVerifier::authenticated(AuthorityPolicy {
        tenant: c.tenant,
        origin: "https://example.org".into(),
        rp_id: "example.org".into(),
        verify_invites,
        allow_external_keys: true,
    });
    c.push(&genesis)?;
    let mut grant = permissions::admin_grant(1, 1);
    grant.grant = AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
        template_id: 1,
        args: vec![],
    });
    let mut create_admin = event(
        CREATE_ROOT_ADMIN,
        Kind::RootKey,
        1,
        vec![create(admin()), create(grant), create(credential(1, 1, 4))],
    );
    sign(&c.tenant, &mut create_admin, 1, &pair(3), None).unwrap();
    let key = UserSigningKey {
        id: 1,
        user_key_id: 1,
        user_id: 1,
        session_id: 1,
        public_key: pk(5),
        expires_at: 999,
        revoked_at: None,
    };
    let enable = c.signed(PASSKEY_LOGIN, vec![create(key)], 4);
    c.push(&[create_admin, enable])?;
    Ok(c)
}

#[test]
fn genesis_and_leader_are_pinned_before_authority_is_accepted() -> Result<()> {
    let (mut c, events) = genesis();
    let mut frame = c.frame(&events);
    frame.signature[0] ^= 1;
    assert!(c.verifier.apply(&frame).is_err());
    let mut wrong = events.clone();
    *wrong[1].mutations[0]
        .body
        .payload
        .as_mut()
        .unwrap()
        .last_mut()
        .unwrap() ^= 1;
    assert!(c.push(&wrong).is_err());
    let mut wrong = events.clone();
    wrong.push(event(
        system::BOOTSTRAP_CLUSTER,
        Kind::Node,
        1,
        vec![create(permissions::admin_grant(1, 1))],
    ));
    assert!(c.push(&wrong).is_err());
    c.push(&events)
}

#[test]
fn leader_cannot_forge_writes_or_use_revoked_ancestors() -> Result<()> {
    let mut c = start()?;
    let write = c.signed(ENTITY_WRITES, vec![create(space(1, "one"))], 5);
    let mut forged = write.clone();
    forged.mutations[0] = create(space(1, "two")).into();
    assert!(c.push(&[forged]).is_err());
    let mut unsigned = write.clone();
    unsigned.signature = None;
    assert!(c.push(&[unsigned]).is_err());
    let register = vec![create(credential(2, 1, 6))];
    assert!(
        c.push(&[c.signed(PASSKEY_REGISTER, register.clone(), 5)])
            .is_err()
    );
    c.push(&[c.signed(PASSKEY_REGISTER, register, 4)])?;
    let mut old = credential(1, 1, 4);
    old.revoked_at = Some(23);
    let revoke = c.signed(DELETE_PASSKEY, vec![update(old, 2)], 4);
    assert!(c.push(&[revoke.clone(), write.clone()]).is_err());
    c.push(&[write, revoke])?;
    assert!(
        c.push(&[c.signed(ENTITY_WRITES, vec![create(space(2, "two"))], 5)])
            .is_err()
    );
    Ok(())
}

#[test]
fn grant_and_template_changes_require_the_user_key_for_the_whole_write() -> Result<()> {
    let mut c = start()?;
    let mut template = AuthzGrantTemplate {
        id: 3,
        name: Identifier("delegate".into()),
        builtin: false,
        spec: AuthzGrantTemplateSpec {
            arguments: vec![],
            rules: vec![permissions::template_rule()],
        },
    };
    let mut grant = permissions::space_grant(1);
    grant.id = 2;
    let mixed = vec![create(space(1, "team")), create(template.clone())];
    template.name = Identifier("delegated".into());
    let add_grant = vec![create(grant.clone())];
    grant.disabled = true;
    for changes in [
        mixed,
        vec![update(template, 2)],
        add_grant,
        vec![update(grant, 2)],
        vec![Delete {
            entity_type: EntityType::AuthzGrant,
            id: 2,
            version: 3,
        }],
        vec![Delete {
            entity_type: EntityType::AuthzGrantTemplate,
            id: 3,
            version: 3,
        }],
    ] {
        assert!(
            c.push(&[c.signed(ENTITY_WRITES, changes.clone(), 5)])
                .is_err()
        );
        c.push(&[c.signed(ENTITY_WRITES, changes, 4)])?;
    }
    Ok(())
}

#[test]
fn only_service_account_creation_requires_a_user_key() -> Result<()> {
    let mut c = start()?;
    let mut account = ServiceAccount {
        id: 1,
        name: Label("builder".into()),
    };
    let changes = vec![create(space(1, "team")), create(account.clone())];
    assert!(
        c.push(&[c.signed(ENTITY_WRITES, changes.clone(), 5)])
            .is_err()
    );
    c.push(&[c.signed(ENTITY_WRITES, changes, 4)])?;

    account.name = Label("runner".into());
    c.push(&[c.signed(ENTITY_WRITES, vec![update(account, 2)], 5)])?;
    let delete = Delete {
        entity_type: EntityType::ServiceAccount,
        id: 1,
        version: 3,
    };
    c.push(&[c.signed(ENTITY_WRITES, vec![delete], 5)])
}

#[test]
fn pending_branch_requires_an_independent_admission_of_exact_keys() -> Result<()> {
    let mut c = start()?;
    let mut invite = invites::user_link();
    invite.unredacted.id = 1;
    let open = c.signed(CREATE_INVITE, vec![create(invite.clone())], 5);
    let mut u = invites::invited("guest");
    u.unredacted.id = 2;
    let key = credential(2, 2, 6);
    let accept = event(
        ACCEPT_INVITE,
        Kind::UserInvite,
        1,
        vec![create(u.clone()), create(key.clone())],
    );
    invite.unredacted.uses = 1;
    let consume = event(
        system::CONSUME_USER_INVITE,
        Kind::Node,
        1,
        vec![update(invite, 2)],
    );
    assert!(c.push(&[open.clone(), accept.clone()]).is_err());
    let mut strict = start_with(true)?;
    assert!(
        strict
            .push(&[open.clone(), accept.clone(), consume.clone()])
            .is_err()
    );
    // Only the deferred create may be older than the ordinary five-minute window.
    let fragment = copy_link(&c.tenant, &pair(5), &issuer_key(), 23 - 300_001, 1, 0).unwrap();
    let mut signed = accept.clone();
    redeem(&c.tenant, &pk(5), &fragment, 1, &mut signed).unwrap();
    let issue = assigned_create(key_create(&fragment).unwrap(), 1);
    let mut stale = signed.clone();
    stale.header.author_time -= 300_001;
    redeem(&c.tenant, &pk(5), &fragment, 1, &mut stale).unwrap();
    assert!(
        strict
            .push(&[open.clone(), issue.clone(), stale, consume.clone()])
            .is_err()
    );
    assert!(
        strict
            .push(&[open.clone(), signed.clone(), consume.clone()])
            .is_err()
    );
    strict.push(&[open.clone()])?;
    strict.push(&[issue])?;
    // A primary cannot replay the same deferred signature under another ID.
    let duplicate = assigned_create(key_create(&fragment).unwrap(), 2);
    assert!(strict.push(&[duplicate]).is_err());
    strict.push(&[signed, consume.clone()])?;
    c.push(&[open, accept, consume])?;
    u.unredacted.status = UserStatus::Active;
    let mut rejected = u.clone();
    rejected.unredacted.status = UserStatus::Rejected;
    let mut reject = strict.signed(USER_APPROVAL, vec![update(rejected, 2)], 5);
    sign(
        &strict.tenant,
        &mut reject,
        1,
        &pair(5),
        Some(admission([&key])),
    )?;
    strict.push(&[reject])?;

    let mut approve = c.signed(USER_APPROVAL, vec![update(u, 2)], 4);
    assert!(c.push(&[approve.clone()]).is_err());
    sign(
        &c.tenant,
        &mut approve,
        1,
        &pair(4),
        Some(admission([&credential(2, 2, 7)])),
    )
    .unwrap();
    assert!(c.push(&[approve.clone()]).is_err());
    sign(
        &c.tenant,
        &mut approve,
        1,
        &pair(5),
        Some(admission([&key])),
    )
    .unwrap();
    // Even a valid session signature over the exact pending keys is insufficient.
    assert!(c.push(&[approve.clone()]).is_err());
    sign(
        &c.tenant,
        &mut approve,
        1,
        &pair(4),
        Some(admission([&key])),
    )?;
    c.push(&[approve])?;
    // The newly admitted user has an independent permanent credential.
    let mut old = credential(1, 1, 4);
    old.revoked_at = Some(23);
    c.push(&[c.signed(REVOKE_USER_KEY, vec![update(old, 2)], 4)])?;
    let mut enable = event(
        ENABLE_WRITES,
        Kind::User,
        2,
        vec![create(UserSigningKey {
            id: 2,
            user_id: 2,
            user_key_id: 2,
            session_id: 8,
            public_key: pk(9),
            expires_at: 999,
            revoked_at: None,
        })],
    );
    enable.header.session = Some(UserSessionId(8));
    sign(&c.tenant, &mut enable, 2, &pair(6), None).unwrap();
    c.push(&[enable])
}

#[test]
fn worker_possession_proof_is_bound_to_the_enrollment_challenge() {
    use auth::authority::{sign_enrollment, verify_enrollment};
    let seed = auth::credentials::Credential(vec![7; 32]);
    let public = auth::vault::node_public_key(&seed);
    let mut node = invites::enrollment("worker");
    node.unredacted.signing_public_key = public.clone();
    let mut request = event(ENROLLMENT_REQUEST, Kind::NodeInvite, 1, vec![create(node)]);
    let tenant = [3; 32];
    sign(&tenant, &mut request, 1, &pair(6), None).unwrap();
    let proof = sign_enrollment(&tenant, &request, &seed).unwrap();
    verify_enrollment(&tenant, &request, &public.0, &proof).unwrap();
    assert!(verify_enrollment(&tenant, &request, &pk(6), &proof).is_none());
    assert!(verify_enrollment(&[2; 32], &request, &public.0, &proof).is_none());
    request.header.author += 1;
    assert!(verify_enrollment(&tenant, &request, &public.0, &proof).is_none());
}

#[test]
fn node_invites_require_a_live_copy_and_bind_the_pending_machine() -> Result<()> {
    // The optional user invitation branch does not exempt nodes.
    let mut c = start_with(false)?;
    let mut invite = NodeInvite::from(LogicalNodeInvite {
        id: 1,
        label: None,
        link_key: String::new(),
        max_uses: Some(PositiveU32(2)),
        uses: 0,
        revoked_at: None,
        expires_at: Some(200),
    });
    c.push(&[c.signed(ENTITY_WRITES, vec![create(invite.clone())], 5)])?;
    let mut proposal = CopyKey::node_proposal(&issuer_key(), 23, 1, [8; 32], pk(6));
    let mut issue = event(ENTITY_WRITES, Kind::User, 1, vec![]);
    issue.header.session = Some(UserSessionId(1));
    issue.mutations = proposal.mutations.clone();
    sign(&c.tenant, &mut issue, 1, &pair(5), None)?;
    proposal.signature = issue.signature;
    let mut forged = CopyKey::node_proposal(&issuer_key(), 23, 1, [9; 32], pk(6));
    forged.signature = proposal.signature.clone();
    assert!(c.push(&[assigned_create(forged, 1)]).is_err());
    c.push(&[assigned_create(proposal.clone(), 1)])?;
    assert!(c.push(&[assigned_create(proposal, 2)]).is_err());

    let mut node = invites::enrollment("worker");
    node.unredacted.id = 2;
    node.unredacted.signing_public_key = NonEmptyBytes(pk(7).to_vec());
    let mut request = event(
        ENROLLMENT_REQUEST,
        Kind::NodeInvite,
        1,
        vec![create(node.clone())],
    );
    invite.unredacted.uses = 1;
    let consume = event(
        system::CONSUME_NODE_INVITE,
        Kind::Node,
        1,
        vec![update(invite.clone(), 2)],
    );
    assert!(c.push(&[request.clone(), consume.clone()]).is_err());
    sign(&c.tenant, &mut request, 1, &pair(6), None)?;
    assert!(c.push(&[request.clone()]).is_err());
    let mut altered = request.clone();
    node.unredacted.signing_public_key = NonEmptyBytes(pk(8).to_vec());
    altered.mutations = vec![create(node.clone()).into()];
    assert!(c.push(&[altered, consume.clone()]).is_err());
    c.push(&[request, consume])?;

    node.unredacted.signing_public_key = NonEmptyBytes(pk(7).to_vec());
    let mut active = node.clone();
    active.unredacted.status = NodeLifecycleStatus::MemberActive;
    active.unredacted.operator.enrolled_time = Some(23);
    let accept = update(active.clone(), 2);
    assert!(
        c.push(&[c.signed(ENTITY_WRITES, vec![accept.clone()], 5)])
            .is_err()
    );
    c.push(&[c.signed(ENTITY_WRITES, vec![accept], 4)])?;
    active.unredacted.operator.name = Label("renamed".into());
    c.push(&[c.signed(ENTITY_WRITES, vec![update(active, 3)], 5)])?;

    let mut issuer = issuer_key();
    issuer.revoked_at = Some(23);
    c.push(&[c.signed(REVOKE_SIGNING_SESSION, vec![update(issuer, 2)], 5)])?;
    node.unredacted.id = 3;
    node.unredacted.reported.identifier = "other".into();
    node.unredacted.operator.name = Label("other".into());
    let mut other = event(ENROLLMENT_REQUEST, Kind::NodeInvite, 1, vec![create(node)]);
    sign(&c.tenant, &mut other, 1, &pair(6), None)?;
    invite.unredacted.uses = 2;
    let consume = event(
        system::CONSUME_NODE_INVITE,
        Kind::Node,
        1,
        vec![update(invite, 3)],
    );
    assert!(c.push(&[other, consume]).is_err());
    Ok(())
}

#[test]
fn a_registered_invite_copy_still_requires_its_issuer() -> Result<()> {
    let mut c = start_with(true)?;
    let mut invite = invites::user_link();
    invite.unredacted.id = 1;
    invite.redacted.link_key.clear();
    c.push(&[c.signed(CREATE_INVITE, vec![create(invite.clone())], 5)])?;
    let fragment = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, 0).unwrap();
    c.push(&[assigned_create(key_create(&fragment).unwrap(), 1)])?;
    let mut issuer = issuer_key();
    issuer.revoked_at = Some(23);
    c.push(&[c.signed(REVOKE_SIGNING_SESSION, vec![update(issuer, 2)], 5)])?;
    let mut user = invites::invited("guest");
    user.unredacted.id = 2;
    let mut accept = event(
        ACCEPT_INVITE,
        Kind::UserInvite,
        1,
        vec![create(user), create(credential(2, 2, 6))],
    );
    redeem(&c.tenant, &pk(5), &fragment, 1, &mut accept).unwrap();
    invite.unredacted.uses = 1;
    let consume = event(
        system::CONSUME_USER_INVITE,
        Kind::Node,
        1,
        vec![update(invite, 2)],
    );
    assert!(c.push(&[accept, consume]).is_err());
    Ok(())
}

#[test]
fn recovery_always_verifies_both_proofs_and_requires_complete_replacement() -> Result<()> {
    let mut c = start()?;
    let mut recovery = UserRecovery::from(LogicalUserRecovery {
        id: 1,
        user_id: 1,
        expires_at: 100,
        revoked_at: None,
        redeemed_at: None,
        link_key: String::new(),
    });
    c.push(&[c.signed(CREATE_RECOVERY, vec![create(recovery.clone())], 5)])?;
    let fragment = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, 1).unwrap();
    let mut u = admin();
    u.unredacted.status = UserStatus::RecoveringLocked;
    recovery.unredacted.redeemed_at = Some(23);
    let mut use_link = event(
        REDEEM_RECOVERY,
        Kind::UserRecovery,
        1,
        vec![
            update(u, 2),
            update(recovery, 2),
            create(credential(2, 1, 6)),
        ],
    );
    redeem(&c.tenant, &pk(5), &fragment, 1, &mut use_link).unwrap();
    let issue = assigned_create(key_create(&fragment).unwrap(), 1);
    assert!(c.push(&[issue.clone(), use_link.clone()]).is_err());
    let mut old = credential(1, 1, 4);
    old.revoked_at = Some(23);
    use_link.mutations.push(update(old, 2).into());
    assert!(c.push(&[issue.clone(), use_link.clone()]).is_err());
    let fake = copy_link(&c.tenant, &pair(7), &issuer_key(), 23, 1, 1).unwrap();
    redeem(&c.tenant, &pk(7), &fake, 1, &mut use_link).unwrap();
    let forged = assigned_create(key_create(&fake).unwrap(), 1);
    assert!(c.push(&[forged, use_link.clone()]).is_err());
    assert!(c.push(&[issue.clone(), use_link.clone()]).is_err());
    redeem(&c.tenant, &pk(5), &fragment, 1, &mut use_link).unwrap();
    assert!(c.push(&[use_link.clone()]).is_err());
    let wrong = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, 2).unwrap();
    assert!(
        c.push(&[assigned_create(key_create(&wrong).unwrap(), 1)])
            .is_err()
    );
    c.push(&[issue])?;
    c.push(&[use_link.clone()])?;
    assert!(c.push(&[use_link]).is_err());
    assert!(
        c.push(&[c.signed(ENTITY_WRITES, vec![create(space(1, "one"))], 5)])
            .is_err()
    );
    Ok(())
}

#[test]
fn approval_binds_agent_key_and_pickup_proves_possession() -> Result<()> {
    let mut c = start()?;
    let mut key = AgentSigningKey {
        id: 1,
        agent_session_id: 9,
        user_id: 1,
        user_key_id: 1,
        public_key: pk(7),
        expires_at: 500,
        activated_at: None,
        revoked_at: None,
    };
    let good = c.signed(VIEWED_UPDATES, vec![create(key.clone())], 5);
    let mut bad = good.clone();
    let mut other = key.clone();
    other.public_key = pk(6);
    bad.mutations = vec![create(other).into()];
    assert!(c.push(&[bad]).is_err());
    c.push(&[good])?;
    let tenant = c.tenant;
    let agent = |op, changes, seed| {
        let mut e = event(op, Kind::User, 1, changes);
        e.header.session = Some(AgentSessionId(9));
        sign(&tenant, &mut e, 1, &pair(seed), None).unwrap();
        e
    };
    key.activated_at = Some(23);
    let pickup = |seed| agent(COLLECT_AGENT_SESSION, vec![update(key.clone(), 2)], seed);
    assert!(c.push(&[pickup(6)]).is_err());
    c.push(&[pickup(7)])?;
    assert!(c.push(&[pickup(7)]).is_err());
    key.revoked_at = Some(23);
    let revoke = agent(REVOKE_AGENT_SESSION, vec![update(key, 3)], 7);
    let mut old = credential(1, 1, 4);
    old.revoked_at = Some(23);
    let remove = c.signed(DELETE_PASSKEY, vec![update(old, 2)], 4);
    assert!(c.push(&[remove, revoke.clone()]).is_err());
    c.push(&[revoke])
}

struct SignedLog([u8; 32], Vec<Block>);
impl BlockLog for SignedLog {
    fn sign(&mut self, p: &Proposal) -> io::Result<NonEmptyBytes> {
        Ok(NonEmptyBytes(
            pair(2).sign(&p.seal_digest(&self.0)).as_ref().to_vec(),
        ))
    }
    fn append(&mut self, b: &Block) -> io::Result<()> {
        self.1.push(b.clone());
        Ok(())
    }
}

fn webauthn(
    key: &ring::signature::EcdsaKeyPair,
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    origin: &str,
) {
    webauthn_proof(key, tenant, event, origin, None);
}

fn webauthn_proof(
    key: &ring::signature::EcdsaKeyPair,
    tenant: &[u8; 32],
    event: &mut WriteEvent,
    origin: &str,
    admitted: Option<[u8; 32]>,
) -> [u8; 32] {
    use base64ct::{Base64UrlUnpadded, Encoding};
    use datamodel::authority::WebAuthnAssertion;
    use sha2::{Digest, Sha256};
    let rng = ring::rand::SystemRandom::new();
    let mut proof = auth::authority::unsigned(1).unwrap();
    let challenge = proof
        .challenge(tenant, &CoreEvent::from_full(event), admitted)
        .unwrap();
    let json=serde_json::to_vec(&serde_json::json!({
        "type":"webauthn.get","origin":origin,"challenge":Base64UrlUnpadded::encode_string(&challenge),"crossOrigin":false,
    })).unwrap();
    let mut data = Sha256::digest(b"example.org").to_vec();
    data.extend_from_slice(&[5, 0, 0, 0, 1]);
    let signed = [data.as_slice(), &Sha256::digest(&json)].concat();
    proof.signature = key.sign(&rng, &signed).unwrap().as_ref().to_vec();
    proof.assertion = Some(WebAuthnAssertion {
        authenticator_data: data,
        client_data_json: json,
    });
    event.signature = Some(NonEmptyBytes(proof.encoded()));
    proof.nonce
}

#[test]
fn native_signed_writes_replay_under_a_worker_policy() -> Result<()> {
    signed_flow(false)
}

#[test]
fn browser_admission_read_login_agent_pickup_and_logout_replay() -> Result<()> {
    signed_flow(true)
}

fn submit(e: WriteEvent) -> Operation {
    Operation {
        header: e.header,
        signature: e.signature,
        changes: e
            .mutations
            .into_iter()
            .map(|m| m.try_into().unwrap())
            .collect(),
    }
}

fn test_passkey() -> (ring::signature::EcdsaKeyPair, UserKey) {
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = ring::signature::EcdsaKeyPair::generate_pkcs8(
        &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING,
        &rng,
    )
    .unwrap();
    let passkey = ring::signature::EcdsaKeyPair::from_pkcs8(
        &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING,
        pkcs8.as_ref(),
        &ring::rand::SystemRandom::new(),
    )
    .unwrap();
    let credential = UserKey {
        id: 1,
        user_id: 1,
        material: UserKeyMaterial::WebAuthnKey(WebAuthnKey {
            public_key: NonEmptyBytes(passkey.public_key().as_ref().to_vec()),
            credential_id: NonEmptyBytes(vec![2; 32]),
        }),
        revoked_at: None,
        label: String::new(),
    };
    (passkey, credential)
}

fn signed_flow(browser: bool) -> Result<()> {
    let (_file, mut engine) = File::create(if browser {
        "signed-browser"
    } else {
        "signed-writes"
    });
    let (c, events) = genesis();
    let mut log = SignedLog(c.tenant, vec![]);
    let value = |i: usize, j: usize| events[i].mutations[j].body.payload.as_deref().unwrap();
    engine.apply_control(
        23,
        &c.tenant,
        ControlRecord::decode(value(0, 0))?,
        vec![Node::decode(value(0, 1))?],
    )?;
    engine.bootstrap_access(23, vec![RootKey::decode(value(1, 0))?.into()])?;
    engine.provision_defaults(23)?;
    engine.commit(&mut log)?;
    let policy = AuthorityPolicy {
        tenant: c.tenant,
        rp_id: "example.org".into(),
        origin: "https://example.org".into(),
        allow_external_keys: false,
        verify_invites: false,
    };
    let mut verifier = CoreVerifier::authenticated(policy.clone());
    verifier.apply(&CoreStreamFrame::from_block(&log.1[0]))?;
    let mut grant = permissions::admin_grant(2, 1);
    grant.grant = AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
        template_id: 1,
        args: vec![],
    });
    let (passkey, credential) = test_passkey();
    if browser {
        let UserKeyMaterial::WebAuthnKey(material) = credential.material else {
            unreachable!()
        };
        let proposal =
            datamodel::authority::admin_proposal(23, "admin".into(), vec![9; 32], material);
        let mut root = event(ADMIT_ADMIN, Kind::RootKey, 1, vec![]);
        root.mutations = proposal.mutations;
        sign(&c.tenant, &mut root, 1, &pair(4), None).unwrap();
        assert!(
            engine
                .admit_admin(23, c.tenant, submit(root.clone()))
                .is_err()
        );
        sign(&c.tenant, &mut root, 1, &pair(3), None).unwrap();
        engine.admit_admin(23, c.tenant, submit(root.clone()))?;
        assert!(engine.admit_admin(23, c.tenant, submit(root)).is_err());
        engine.commit(&mut log)?;
        let record = engine.passkey_record(vec![2; 32])?;
        engine.issue_session(23, record.revision, "browser".into(), [8; 32], Some(1))?;
        engine.commit(&mut log)?;
        assert!(
            CoreStreamFrame::from_block(log.1.last().unwrap())
                .events
                .is_empty()
        );
        let caller = Caller::UserSession(1);
        let key = UserSigningKey {
            id: 0,
            user_key_id: 1,
            user_id: 1,
            session_id: 1,
            public_key: pk(5),
            expires_at: 999,
            revoked_at: None,
        };
        let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(key.clone())]);
        enable.header.session = Some(UserSessionId(1));
        webauthn(&passkey, &c.tenant, &mut enable, &policy.origin);
        let nonce =
            datamodel::authority::WriteProof::decode(&enable.signature.as_ref().unwrap().0)?.nonce;
        engine.credential_write(23, caller, &policy, nonce, submit(enable))?;
        engine.commit(&mut log)?;
        live_agent(&mut engine, &c, &mut log)?;
        live_links(&mut engine, &c, &mut log, &passkey, &policy)?;
        let mut key = key;
        key.id = 1;
        key.revoked_at = Some(23);
        let revoke = c.signed(REVOKE_SIGNING_SESSION, vec![update(key, 2)], 5);
        engine.submit(23, caller, submit(revoke))?;
        assert!(
            engine
                .submit(
                    23,
                    caller,
                    submit(c.signed(ENTITY_WRITES, vec![create(space(0, "blocked"))], 5))
                )
                .is_err()
        );
        engine.commit(&mut log)?;
        assert!(engine.session_identity(caller, 23).is_err());
        let mut worker = CoreVerifier::authenticated(AuthorityPolicy {
            verify_invites: true,
            ..policy.clone()
        });
        for b in &log.1 {
            let f = CoreStreamFrame::from_block(b);
            worker.apply(&f).unwrap_or_else(|err| {
                panic!(
                    "failed at block {} with operations {:?}: {err:?}",
                    f.block_seq,
                    f.events
                        .iter()
                        .map(|e| e.header.operation_id)
                        .collect::<Vec<_>>()
                )
            });
        }
        return Ok(());
    }
    let mut root = event(
        CREATE_ROOT_ADMIN,
        Kind::RootKey,
        1,
        vec![create(admin()), create(grant), create(credential.clone())],
    );
    sign(&c.tenant, &mut root, 1, &pair(3), None).unwrap();
    verifier.commit_signed(&mut engine, 23, root, &mut log)?;
    let session = UserSession::from(LogicalUserSession {
        user_key_id: None,
        id: 1,
        user_id: 1,
        expires_at: 1000,
        session_id: NonEmptyString("test".into()),
        token_hash: Some(NonEmptyBytes(vec![1; 32])),
        revoked_at: None,
        requesting_address: String::new(),
        user_agent: String::new(),
    });
    let key = UserSigningKey {
        id: 1,
        user_key_id: 1,
        user_id: 1,
        session_id: 1,
        public_key: pk(5),
        expires_at: 999,
        revoked_at: None,
    };
    let mut login = event(
        PASSKEY_LOGIN,
        Kind::User,
        1,
        vec![create(session), create(key)],
    );
    login.header.session = Some(UserSessionId(1));
    webauthn(&passkey, &c.tenant, &mut login, "https://wrong.example.org");
    assert!(
        verifier
            .commit_signed(&mut engine, 23, login.clone(), &mut log)
            .is_err()
    );
    assert!(!engine.has_pending_writes());
    assert_eq!(log.1.len(), 2);
    webauthn(&passkey, &c.tenant, &mut login, &policy.origin);
    verifier.commit_signed(&mut engine, 23, login, &mut log)?;
    let write = c.signed(ENTITY_WRITES, vec![create(space(2, "team"))], 5);
    verifier.commit_signed(&mut engine, 23, write, &mut log)?;
    assert_eq!(
        engine
            .session_identity(Caller::UserSession(1), 23)?
            .principal_id,
        1
    );
    live_workload(&mut engine, &c, &mut log, &mut verifier, &passkey, &policy)?;
    // The live writer accepts several independent requests before sealing.
    // A failed proof neither dirties the block nor consumes the nonce.
    let caller = Caller::UserSession(1);

    let key = UserSigningKey {
        id: 0,
        user_key_id: 1,
        user_id: 1,
        session_id: 1,
        public_key: pk(6),
        expires_at: 998,
        revoked_at: None,
    };
    let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(key)]);
    enable.header.session = Some(UserSessionId(1));
    webauthn(&passkey, &c.tenant, &mut enable, &policy.origin);
    let nonce =
        datamodel::authority::WriteProof::decode(&enable.signature.as_ref().unwrap().0)?.nonce;
    assert!(
        engine
            .credential_write(23, caller, &policy, [0; 32], submit(enable.clone()))
            .is_err()
    );
    assert!(!engine.has_pending_writes());
    engine.credential_write(23, caller, &policy, nonce, submit(enable.clone()))?;
    assert!(
        engine
            .credential_write(23, caller, &policy, nonce, submit(enable))
            .is_err()
    );
    let mut write = c.signed(ENTITY_WRITES, vec![create(space(0, "new"))], 5);
    sign(&c.tenant, &mut write, 2, &pair(6), None).unwrap();
    let mut bad = write.clone();
    bad.signature = None;
    assert!(engine.submit(23, caller, submit(bad)).is_err());
    let mut bad = write.clone();
    bad.header.author_time = 22;
    assert!(engine.submit(23, caller, submit(bad)).is_err());
    engine.submit(23, caller, submit(write.clone()))?;
    assert!(engine.submit(23, caller, submit(write)).is_err());
    engine.commit(&mut log)?;
    verifier.apply(&CoreStreamFrame::from_block(log.1.last().unwrap()))?;
    assert_eq!(
        engine
            .signing_context(1, 23, "example.org", nonce)?
            .unwrap()
            .signing_keys
            .len(),
        2
    );
    let mut revoke_key = credential;
    revoke_key.revoked_at = Some(24);
    let mut revoke = event(REVOKE_USER_KEY, Kind::User, 1, vec![update(revoke_key, 2)]);
    revoke.header.session = Some(UserSessionId(1));
    webauthn(&passkey, &c.tenant, &mut revoke, &policy.origin);
    let nonce =
        datamodel::authority::WriteProof::decode(&revoke.signature.as_ref().unwrap().0)?.nonce;
    engine.credential_write(24, caller, &policy, nonce, submit(revoke))?;
    assert!(
        engine
            .submit(
                24,
                caller,
                submit(c.signed(ENTITY_WRITES, vec![create(space(0, "blocked"))], 5))
            )
            .is_err()
    );
    engine.commit(&mut log)?;
    verifier.apply(&CoreStreamFrame::from_block(log.1.last().unwrap()))?;
    assert!(
        engine
            .signing_context(1, 24, "example.org", nonce)?
            .unwrap()
            .signing_keys
            .is_empty()
    );
    assert!(engine.session_identity(Caller::UserSession(1), 24).is_ok());
    let write = c.signed(ENTITY_WRITES, vec![create(space(4, "denied"))], 5);
    assert!(
        verifier
            .commit_signed(&mut engine, 24, write, &mut log)
            .is_err()
    );
    let mut worker = CoreVerifier::authenticated(policy);
    for b in &log.1 {
        worker.apply(&CoreStreamFrame::from_block(b))?;
    }
    Ok(())
}

#[test]
fn a_live_signature_needs_the_right_session_tenant_time_and_grant() -> Result<()> {
    let mut c = start()?;
    let write = c.signed(ENTITY_WRITES, vec![create(space(1, "team"))], 5);
    let mut changed = write.clone();
    sign(&[7; 32], &mut changed, 1, &pair(5), None).unwrap();
    assert!(c.push(&[changed.clone()]).is_err());
    changed.header.session = Some(UserSessionId(2));
    sign(&c.tenant, &mut changed, 1, &pair(5), None).unwrap();
    assert!(c.push(&[changed]).is_err());
    let mut late = c.frame(std::slice::from_ref(&write));
    late.time = 999;
    late.core_head.hash = late.stream_hash(&c.head.hash);
    late.signature = pair(2).sign(&late.seal_digest(&c.tenant)).as_ref().to_vec();
    assert!(c.verifier.apply(&late).is_err());
    let remove = c.signed(
        ENTITY_WRITES,
        vec![Mutation::Delete {
            entity_type: EntityType::AuthzGrant,
            id: 1,
            version: 2,
        }],
        5,
    );
    assert!(c.push(&[remove.clone()]).is_err());
    let mut remove = remove;
    sign(&c.tenant, &mut remove, 1, &pair(4), None)?;
    c.push(&[remove])?;
    assert!(c.push(&[write]).is_err());
    Ok(())
}

fn live_workload(
    engine: &mut Engine,
    c: &Chain,
    log: &mut SignedLog,
    verifier: &mut CoreVerifier,
    passkey: &ring::signature::EcdsaKeyPair,
    policy: &AuthorityPolicy,
) -> Result<()> {
    let user = Caller::UserSession(1);
    let account = ServiceAccount {
        id: 0,
        name: Label("builder".into()),
    };
    let mut grant = permissions::space_grant(1);
    grant.users = AuthzGrantUsers::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
        service_accounts: vec![1],
    });
    let mut deployment = crate::tests::deployment(0, 1, 1);
    deployment
        .unredacted
        .spec
        .as_container_mut()
        .service_account = Some(1);
    let mut another = deployment.clone();
    another.unredacted.name = DeploymentName("other".into());
    for change in [create(account), create(grant)] {
        let mut write = c.signed(ENTITY_WRITES, vec![change], 5);
        assert!(!submit(write.clone()).needs_challenge());
        assert!(engine.submit(23, user, submit(write.clone())).is_err());
        let nonce = webauthn_proof(passkey, &c.tenant, &mut write, &policy.origin, None);
        assert!(submit(write.clone()).needs_challenge());
        engine.credential_write(23, user, policy, nonce, submit(write))?;
    }
    for change in [create(deployment), create(another)] {
        engine.submit(23, user, submit(c.signed(ENTITY_WRITES, vec![change], 5)))?;
    }
    engine.commit(log)?;
    verifier.apply(&CoreStreamFrame::from_block(log.1.last().unwrap()))?;

    // Replace a key after the node signed the session. Even a valid
    // leader seal cannot make that substitution an authorised node write.
    let instances = engine.records::<Instance>()?;
    assert_eq!(instances.len(), 2);
    let session = |key, instance_id| {
        InstanceSession::from(LogicalInstanceSession {
            signing_public_key: Some(pk(key)),
            id: 0,
            instance_id,
            node_id: 1,
            service_account_id: 1,
            secret_hash: [9; 32],
        })
    };
    let op = datamodel::operation_id::cluster::INSTANCE_SESSION;
    let mut issue = event(
        op,
        Kind::Node,
        1,
        vec![create(session(41, instances[0].id))],
    );
    sign(&c.tenant, &mut issue, 1, &pair(2), None).unwrap();
    let mut forged = issue.clone();
    forged.mutations[0] = create(session(42, instances[0].id)).into();
    assert!(engine.submit(23, Caller::Node(1), submit(forged)).is_err());
    engine.submit(23, Caller::Node(1), submit(issue))?;
    // A second real session has the same grants, but a different key.
    let mut second = event(
        op,
        Kind::Node,
        1,
        vec![create(session(42, instances[1].id))],
    );
    sign(&c.tenant, &mut second, 1, &pair(2), None).unwrap();
    engine.submit(23, Caller::Node(1), submit(second))?;
    engine.commit(log)?;
    let frame = CoreStreamFrame::from_block(log.1.last().unwrap());
    let reject = |verifier: &mut CoreVerifier, mut bad: CoreStreamFrame, log: &SignedLog| {
        let previous = &log.1[log.1.len() - 2].seal.core.hash;
        bad.core_head.hash = bad.stream_hash(previous);
        bad.signature = pair(2).sign(&bad.seal_digest(&c.tenant)).as_ref().to_vec();
        assert!(verifier.apply(&bad).is_err());
    };
    let mut bad = frame.clone();
    let mut replacement = session(42, instances[0].id).unredacted;
    replacement.id = 1;
    bad.events[0].mutations[0].unredacted = Some(replacement.encoded());
    reject(verifier, bad, log);
    verifier.apply(&frame)?;

    let write = |id, key| {
        let mut e = event(
            ENTITY_WRITES,
            Kind::ServiceAccount,
            1,
            vec![create(space(0, "built"))],
        );
        e.header.session = Some(InstanceSessionId(id));
        sign(&c.tenant, &mut e, id, &pair(key), None).unwrap();
        e
    };
    let caller = Caller::InstanceSession(1);
    assert!(engine.submit(23, caller, submit(write(2, 42))).is_err());
    for bad in [write(1, 42), write(2, 41)] {
        assert!(engine.submit(23, caller, submit(bad)).is_err());
    }
    let mut unsigned = write(1, 41);
    unsigned.signature = None;
    assert!(engine.submit(23, caller, submit(unsigned)).is_err());
    engine.submit(23, caller, submit(write(1, 41)))?;
    engine.commit(log)?;
    let frame = CoreStreamFrame::from_block(log.1.last().unwrap());
    for invalid in [write(1, 42), write(2, 41)] {
        let mut bad = frame.clone();
        bad.events[0].header = invalid.header;
        bad.events[0].signature = invalid.signature.map(|v| v.0);
        reject(verifier, bad, log);
    }
    verifier.apply(&frame)
}

fn live_agent(engine: &mut Engine, c: &Chain, log: &mut SignedLog) -> Result<()> {
    let owner = Caller::UserSession(1);
    let link = invites::agent_link();
    engine.submit(
        23,
        owner,
        submit(c.signed(ENTITY_WRITES, vec![create(link)], 5)),
    )?;
    engine.commit(log)?;
    let mut pending = invites::request_agent("agent");
    pending.unredacted.requested_signing_key = Some(pk(7));
    engine.submit(
        23,
        Caller::AgentSessionInvite(1),
        submit(event(
            REQUEST_AGENT_SESSION,
            Kind::AgentSessionInvite,
            1,
            vec![create(pending)],
        )),
    )?;
    engine.commit(log)?;
    let mut k = AgentSigningKey {
        id: 0,
        agent_session_id: 1,
        user_id: 1,
        user_key_id: 1,
        public_key: pk(6),
        expires_at: 800,
        activated_at: None,
        revoked_at: None,
    };
    assert!(
        engine
            .submit(
                23,
                owner,
                submit(c.signed(VIEWED_UPDATES, vec![create(k.clone())], 5))
            )
            .is_err()
    );
    k.public_key = pk(7);
    engine.submit(
        23,
        owner,
        submit(c.signed(VIEWED_UPDATES, vec![create(k.clone())], 5)),
    )?;
    engine.commit(log)?;
    let token = AgentToken {
        prefix: NonEmptyString("agent".into()),
        hash: Some(NonEmptyBytes(vec![7; 32])),
        expires_at: 999,
    };
    assert!(engine.collect_agent(23, 1, token.clone(), None).is_err());
    k.id = 1;
    let offer = datamodel::protocols::AgentPickup {
        status: AgentSessionStatus::Approved,
        issued: None,
        pending_key: Some(k.clone()),
        issued_at: 23,
    };
    assert!(auth::authority::activate_agent(&c.tenant, 1, &offer, &pair(6)).is_none());
    let write = auth::authority::activate_agent(&c.tenant, 1, &offer, &pair(7)).unwrap();
    let mut pickup = event(COLLECT_AGENT_SESSION, Kind::User, 1, vec![]);
    pickup.header.session = write.session;
    pickup.signature = write.signature;
    pickup.mutations = write.mutations;
    engine.collect_agent(23, 1, token.clone(), Some(submit(pickup.clone())))?;
    assert!(
        engine
            .collect_agent(23, 1, token, Some(submit(pickup)))
            .is_err()
    );
    engine.commit(log)?;
    assert!(engine.revoke_agent(23, owner, 1).is_err());
    k.activated_at = Some(23);
    k.revoked_at = Some(23);
    engine.submit(
        23,
        owner,
        submit(c.signed(VIEWED_UPDATES, vec![update(k, 3)], 5)),
    )?;
    engine.commit(log)?;
    assert!(
        engine
            .session_identity(Caller::AgentSession(1), 23)
            .is_err()
    );
    Ok(())
}

#[test]
fn revocation_does_not_retract_an_endorsed_sibling() -> Result<()> {
    let mut c = start()?;
    let second = c.signed(REGISTER_USER_KEY, vec![create(credential(2, 1, 7))], 4);
    let mut old = credential(1, 1, 4);
    old.revoked_at = Some(23);
    let revoke = c.signed(REVOKE_USER_KEY, vec![update(old, 2)], 4);
    let mut enable = c.signed(
        ENABLE_WRITES,
        vec![create(UserSigningKey {
            id: 2,
            user_id: 1,
            user_key_id: 2,
            session_id: 1,
            public_key: pk(8),
            expires_at: 999,
            revoked_at: None,
        })],
        4,
    );
    sign(&c.tenant, &mut enable, 2, &pair(7), None).unwrap();
    c.push(&[second, revoke, enable])?;
    let mut write = c.signed(ENTITY_WRITES, vec![create(space(1, "live"))], 5);
    assert!(c.push(&[write.clone()]).is_err());
    sign(&c.tenant, &mut write, 2, &pair(8), None).unwrap();
    c.push(&[write])
}

#[test]
fn assigned_ids_cannot_authorize_replay_and_failed_frames_do_not_consume_the_nonce() -> Result<()> {
    let mut c = start()?;
    let first = c.signed(ENTITY_WRITES, vec![create(space(1, "team"))], 5);
    let mut second = first.clone();
    second.mutations = vec![create(space(2, "team")).into()];
    let proof = datamodel::authority::WriteProof::decode(&first.signature.as_ref().unwrap().0)?;
    assert_eq!(
        proof.challenge(&c.tenant, &CoreEvent::from_full(&first), None)?,
        proof.challenge(&c.tenant, &CoreEvent::from_full(&second), None)?
    );
    assert!(c.push(&[first.clone(), second.clone()]).is_err());
    c.push(&[first])?;
    let mut empty = c.frame(&[]);
    empty.core_head.hash = c.head.hash;
    empty.time = 1_000_000;
    empty.signature = pair(2)
        .sign(&empty.seal_digest(&c.tenant))
        .as_ref()
        .to_vec();
    c.verifier.apply(&empty)?;
    c.seq += 1;
    assert!(c.push(&[second]).is_err());
    Ok(())
}

#[test]
fn authored_write_encoding_example() -> Result<()> {
    let mut e = event(
        ENTITY_WRITES,
        Kind::User,
        5,
        vec![Delete {
            entity_type: EntityType::Space,
            id: 7,
            version: 4,
        }],
    );
    e.header.session = Some(UserSessionId(1));
    e.header.author_time = 1_700_000_000_000;
    let mut p = auth::authority::unsigned(9).unwrap();
    p.nonce = std::array::from_fn(|i| 32 + i as u8);
    let digest = p.challenge(
        &std::array::from_fn(|i| i as u8),
        &CoreEvent::from_full(&e),
        None,
    )?;
    assert_eq!(
        digest.map(|b| format!("{b:02x}")).concat(),
        "ce5e859426b589e8c94eb1463157f8b59b55345dd2f6dcf4d748d01c04df9a56"
    );
    Ok(())
}

fn new_passkey(id: u8) -> WebAuthnKey {
    let rng = ring::rand::SystemRandom::new();
    let alg = &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING;
    let private = ring::signature::EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
    let pair = ring::signature::EcdsaKeyPair::from_pkcs8(alg, private.as_ref(), &rng).unwrap();
    WebAuthnKey {
        credential_id: NonEmptyBytes(vec![id; 32]),
        public_key: NonEmptyBytes(pair.public_key().as_ref().to_vec()),
    }
}

fn live_links(
    engine: &mut Engine,
    c: &Chain,
    log: &mut SignedLog,
    passkey: &ring::signature::EcdsaKeyPair,
    policy: &AuthorityPolicy,
) -> Result<()> {
    use datamodel::authority::redemption;
    let mut invitation = None;
    let caller = Caller::UserSession(1);
    for recovery in [false, true] {
        let (create_op, operation, author, parent, target) = if recovery {
            let r = UserRecovery::from(LogicalUserRecovery {
                id: 0,
                user_id: 2,
                expires_at: 999,
                revoked_at: None,
                redeemed_at: None,
                link_key: String::new(),
            });
            (
                CREATE_RECOVERY,
                REDEEM_RECOVERY,
                Kind::UserRecovery,
                create(r),
                2,
            )
        } else {
            let mut i = invites::user_link();
            i.redacted.link_key.clear();
            i.unredacted.max_uses = Some(PositiveU32(5));
            (CREATE_INVITE, ACCEPT_INVITE, Kind::UserInvite, create(i), 0)
        };
        engine.submit(23, caller, submit(c.signed(create_op, vec![parent], 5)))?;
        engine.commit(log)?;
        if recovery {
            // Even an otherwise valid recovery create cannot repurpose a
            // public key that already belongs to an invitation.
            let invite = engine.latest::<UserInviteKey>(1)?.unwrap().value.unwrap();
            let mut duplicate = CopyKey::proposal(&issuer_key(), 23, 1, target, invite.public_key);
            let mut signed = event(ENTITY_WRITES, Kind::User, 1, vec![]);
            signed.header.session = Some(UserSessionId(1));
            signed.mutations = duplicate.mutations.clone();
            sign(&c.tenant, &mut signed, 1, &pair(5), None).unwrap();
            duplicate.signature = signed.signature;
            assert!(
                engine
                    .check_signed_link(23, "example.org", &duplicate)
                    .is_err()
            );
            assert!(engine.register_link_key(23, duplicate).is_err());
        }
        let fragment = copy_link(&c.tenant, &pair(5), &issuer_key(), 23, 1, target).unwrap();
        let evidence = key_create(&fragment).unwrap();
        let ctx = engine.check_signed_link(23, "example.org", &evidence)?;
        assert!(!engine.has_pending_writes());
        let link = CopyKey::from_create(&evidence)?;
        let material = new_passkey(if recovery { 4 } else { 3 });
        let proposed = redemption(
            &link,
            &ctx,
            23,
            (!recovery).then(|| NonEmptyString("guest".into())),
            if recovery { vec![] } else { vec![1; 32] },
            material,
        )?;
        let mut e = event(operation, author, 1, vec![]);
        e.mutations = proposed.mutations;
        // No use or credential change is committed when only the key is registered.
        let key_id = engine.register_link_key(23, evidence.clone())?;
        assert_eq!(engine.register_link_key(23, evidence.clone())?, key_id);
        engine.commit(log)?;
        let frame = CoreStreamFrame::from_block(log.1.last().unwrap());
        assert_eq!(frame.events.len(), 1);
        assert_eq!(frame.events[0].header.operation_id, ENTITY_WRITES);
        assert_eq!(frame.events[0].mutations[0].header.entity_id, key_id);
        assert_eq!(engine.register_link_key(23, evidence.clone())?, key_id);
        assert!(!engine.has_pending_writes());
        engine.check_signed_link(23, "example.org", &evidence)?;
        redeem(&c.tenant, &pk(5), &fragment, key_id, &mut e).unwrap();
        let request = AuthoredWrite {
            signature: e.signature,
            mutations: e.mutations,
            ..proposed
        };
        let mut bad = request.clone();
        bad.author_time -= 1;
        assert!(engine.redeem_signed_link(23, bad).is_err());
        assert_eq!(engine.redeem_signed_link(23, request.clone())?, 2);
        assert!(engine.redeem_signed_link(23, request).is_err());
        engine.commit(log)?;
        if !recovery {
            invitation = Some((fragment, ctx));
        }
        if recovery {
            assert!(engine.register_link_key(23, evidence.clone()).is_err());
            assert!(
                engine
                    .check_signed_link(23, "example.org", &evidence)
                    .is_err()
            );
            assert!(
                engine
                    .latest::<UserKey>(2)?
                    .unwrap()
                    .value
                    .unwrap()
                    .revoked_at
                    .is_some()
            );
        }
        let keys = engine.pending_credentials(caller, 23)?;
        assert_eq!(keys.len(), 1);
        let row = engine.latest::<User>(2)?.unwrap();
        let mut u = row.value.unwrap();
        u.unredacted.status = UserStatus::Active;
        u.redacted.web_authn_id.clear();
        let mut approval = c.signed(
            USER_APPROVAL,
            vec![update(u, row.metadata.authorship.version.0 + 1)],
            5,
        );
        sign(
            &c.tenant,
            &mut approval,
            1,
            &self::pair(5),
            Some(admission(&keys)),
        )
        .unwrap();
        assert!(engine.submit(23, caller, submit(approval.clone())).is_err());
        let nonce = webauthn_proof(
            passkey,
            &c.tenant,
            &mut approval,
            &policy.origin,
            Some(admission(&keys)),
        );
        assert!(
            engine
                .credential_write(23, caller, policy, [0; 32], submit(approval.clone()))
                .is_err()
        );
        engine.credential_write(23, caller, policy, nonce, submit(approval))?;
        engine.commit(log)?;
    }
    let (original, registered) = invitation.unwrap();
    repeated_invites(engine, log, &original, registered)
}

// Copy keys have independent IDs but share their parent's usage limit.
fn repeated_invites(
    engine: &mut Engine,
    log: &mut SignedLog,
    original: &auth::credentials::Credential,
    registered: datamodel::protocols::RedemptionContext,
) -> Result<()> {
    let second = copy_link(&registered.tenant, &pair(5), &issuer_key(), 23, 1, 0).unwrap();
    let third = copy_link(&registered.tenant, &pair(5), &issuer_key(), 23, 1, 0).unwrap();
    let preview = |engine: &Engine, fragment: &auth::credentials::Credential| {
        engine.check_signed_link(23, "example.org", &key_create(fragment).unwrap())
    };
    let second_ctx = preview(engine, &second)?;
    let third_ctx = preview(engine, &third)?;
    let first_id = engine.register_link_key(23, key_create(original).unwrap())?;
    let third_id = engine.register_link_key(23, key_create(&third).unwrap())?;
    let second_id = engine.register_link_key(23, key_create(&second).unwrap())?;
    assert_ne!(second_id, third_id);
    engine.commit(log)?;
    let frame = CoreStreamFrame::from_block(log.1.last().unwrap());
    assert_eq!(frame.events.len(), 2);
    assert!(
        frame
            .events
            .iter()
            .all(|e| e.header.operation_id == ENTITY_WRITES)
    );
    let accept = |fragment: &auth::credentials::Credential,
                  ctx: &datamodel::protocols::RedemptionContext,
                  key_id: u64,
                  id: u8,
                  name: &str|
     -> Result<AuthoredWrite> {
        let create = key_create(fragment).unwrap();
        let copy = CopyKey::from_create(&create)?;
        let mut write = datamodel::authority::redemption(
            &copy,
            ctx,
            23,
            Some(NonEmptyString(name.into())),
            vec![id; 32],
            new_passkey(id),
        )?;
        let mut e = event(ACCEPT_INVITE, Kind::UserInvite, 1, vec![]);
        e.mutations = write.mutations.clone();
        redeem(&ctx.tenant, &pk(5), fragment, key_id, &mut e).unwrap();
        write.signature = e.signature;
        Ok(write)
    };
    let reuse = accept(original, &registered, first_id, 5, "repeat")?;
    assert_eq!(engine.redeem_signed_link(23, reuse)?, 3);
    // A valid signature by the wrong copy and a duplicate name are both
    // rejected without consuming a use. The registered key remains valid.
    assert!(
        engine
            .redeem_signed_link(23, accept(&second, &second_ctx, third_id, 6, "wrong")?)
            .is_err()
    );
    assert!(
        engine
            .redeem_signed_link(23, accept(&second, &second_ctx, second_id, 6, "repeat")?)
            .is_err()
    );
    engine.commit(log)?;
    assert_eq!(
        engine.register_link_key(23, key_create(&second).unwrap())?,
        second_id
    );
    assert_eq!(
        engine.redeem_signed_link(23, accept(&second, &second_ctx, second_id, 6, "first")?)?,
        4
    );
    assert_eq!(
        engine.redeem_signed_link(23, accept(&second, &second_ctx, second_id, 7, "parallel")?)?,
        5
    );
    assert_eq!(
        engine.redeem_signed_link(23, accept(&third, &third_ctx, third_id, 8, "last")?)?,
        6
    );
    assert!(
        engine
            .redeem_signed_link(23, accept(original, &registered, first_id, 9, "over")?)
            .is_err()
    );
    engine.commit(log)?;
    let events = CoreStreamFrame::from_block(log.1.last().unwrap()).events;
    assert_eq!(
        events
            .iter()
            .map(|e| e.header.operation_id)
            .collect::<Vec<_>>(),
        [ACCEPT_INVITE, system::CONSUME_USER_INVITE].repeat(3)
    );
    assert!(preview(engine, original).is_err());
    assert!(preview(engine, &second).is_err());
    Ok(())
}

#[test]
fn under_a_trusted_primary_a_key_holder_makes_a_link_of_either_form() -> Result<()> {
    let link = |key: &str| {
        let mut link = invites::user_link();
        link.redacted.link_key = key.into();
        let mut request = op(vec![create(link)]);
        request.header.author = 1;
        request
    };

    let (_file, mut engine) = File::create("trusted-link-form");
    let (founding, leader, root) = trusted_genesis()?;
    let id = founding.statement.digest();
    engine.apply_control(23, &id, founding, vec![leader])?;
    engine.bootstrap_access(23, vec![root.into()])?;
    engine.provision_defaults(23)?;
    engine.write(24, |w| {
        let delta = w.prepare_changes(vec![create(admin()), create(test_passkey().1)])?;
        w.apply(
            event(CREATE_ROOT_ADMIN, Kind::RootKey, 1, vec![]).header,
            None,
            delta,
        )?;
        Ok(())
    })?;
    engine.submit_fixture(25, link(&"k".repeat(32)), |_, _| Ok(()))?;
    engine.submit_fixture(25, link(""), |_, _| Ok(()))?;
    assert!(
        engine
            .submit_fixture(25, link("short"), |_, _| Ok(()))
            .is_err()
    );
    Ok(())
}

#[test]
fn trust_changes_require_the_previous_root_and_reset_temporary_keys() -> Result<()> {
    use datamodel::control::{ControlVerification::*, verify_history};
    let (_file, mut engine) = File::create("trust-change");
    let (founding, leader, root) = trusted_genesis()?;
    let id = founding.statement.digest();
    let mut log = SignedLog(id, vec![]);
    engine.apply_control(23, &id, founding.clone(), vec![leader])?;
    engine.bootstrap_access(23, vec![root.into()])?;
    engine.provision_defaults(23)?;
    let first = engine.commit(&mut log)?.unwrap();
    assert!(first.seal.signature.is_empty());
    let policy = AuthorityPolicy {
        tenant: id,
        origin: "https://example.org".into(),
        rp_id: "example.org".into(),
        allow_external_keys: false,
        verify_invites: true,
    };
    let mut verifier = CoreVerifier::authenticated(policy.clone());
    let (passkey, credential) = test_passkey();
    verifier.apply(&CoreStreamFrame::from_block(&first))?;
    let insert = |w: &mut WriteContext<'_>, op, kind, actor, items: Vec<Mutation>| {
        let delta = w.prepare_changes(items)?;
        w.apply(event(op, kind, actor, vec![]).header, None, delta)?;
        Ok(())
    };
    engine.write(24, |w| {
        let mut grant = permissions::admin_grant(2, 1);
        grant.grant = AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
            template_id: 1,
            args: vec![],
        });
        insert(
            w,
            CREATE_ROOT_ADMIN,
            Kind::RootKey,
            1,
            vec![create(admin()), create(grant), create(credential)],
        )?;
        insert(w, PASSKEY_LOGIN, Kind::User, 1, vec![create(issuer_key())])
    })?;
    let second = engine.commit(&mut log)?.unwrap();
    verifier.apply(&CoreStreamFrame::from_block(&second))?;
    let record = engine.passkey_record(vec![2; 32])?;
    engine.issue_session(24, record.revision, "browser".into(), [8; 32], Some(1))?;
    let unsigned_writes = |at| {
        let account = ServiceAccount {
            id: 0,
            name: Label(format!("builder-{at}")),
        };
        [create(account), create(permissions::space_grant(1))].map(|change| {
            let mut write = event(ENTITY_WRITES, Kind::User, 1, vec![change]);
            write.header.session = Some(UserSessionId(1));
            write.header.author_time = at;
            submit(write)
        })
    };
    for write in unsigned_writes(24) {
        engine.submit(24, Caller::UserSession(1), write)?;
    }
    verifier.apply(&CoreStreamFrame::from_block(
        &engine.commit(&mut log)?.unwrap(),
    ))?;
    let mut next = founding.clone();
    next.statement.sequence.0 = 2;
    next.statement.policy.write_trust = WriteTrust::VerifiedWrites;
    next.statement.parent = ControlStatementParent::ControlSuccessor(ControlSuccessor {
        previous_hash: id,
        resume_from: engine.block_reference().unwrap(),
    });
    for mode in [Warn, Disabled] {
        verify_history(&id, Some(&founding.statement), &next, mode, |_, _, _| false).unwrap();
        let mut gap = next.clone();
        gap.statement.sequence.0 = 3;
        assert!(
            verify_history(&id, Some(&founding.statement), &gap, mode, |_, _, _| false).is_err()
        );
    }
    assert!(engine.apply_control(25, &id, next.clone(), vec![]).is_err());
    let sign_control = |r: &mut ControlRecord| {
        r.signatures = vec![ControlSignature {
            signer: ControlSignatureSigner::ControlRootSigner(ControlRootSigner {}),
            signature: NonEmptyBytes(pair(1).sign(&r.statement.digest()).as_ref().to_vec()),
        }];
    };
    sign_control(&mut next);
    engine.apply_control(25, &id, next.clone(), vec![])?;
    let upgraded = engine.commit(&mut log)?.unwrap();
    assert_eq!(upgraded.seal.signature.len(), 64);
    let mut missing = CoreStreamFrame::from_block(&upgraded);
    missing.signature.clear();
    assert!(verifier.apply(&missing).is_err());
    verifier.apply(&CoreStreamFrame::from_block(&upgraded))?;
    for write in unsigned_writes(26) {
        assert!(matches!(
            engine.submit(26, Caller::UserSession(1), write),
            Err(Error::Denied)
        ));
    }
    assert_eq!(
        engine
            .latest::<UserSigningKey>(1)?
            .unwrap()
            .value
            .unwrap()
            .revoked_at,
        Some(25)
    );
    assert!(
        engine
            .latest::<UserKey>(1)?
            .unwrap()
            .value
            .unwrap()
            .revoked_at
            .is_none()
    );
    assert!(
        engine
            .write(26, |w| fixture(w, vec![create(space(2, "denied"))]))
            .is_err()
    );
    let mut key = issuer_key();
    key.id = 0;
    key.public_key = pk(6);
    let mut enable = event(ENABLE_WRITES, Kind::User, 1, vec![create(key)]);
    enable.header.session = Some(UserSessionId(1));
    enable.header.author_time = 26;
    webauthn(&passkey, &id, &mut enable, &policy.origin);
    let nonce =
        datamodel::authority::WriteProof::decode(&enable.signature.as_ref().unwrap().0)?.nonce;
    engine.credential_write(26, Caller::UserSession(1), &policy, nonce, submit(enable))?;
    verifier.apply(&CoreStreamFrame::from_block(
        &engine.commit(&mut log)?.unwrap(),
    ))?;
    let mut back = next.clone();
    back.statement.sequence.0 = 3;
    back.statement.policy.write_trust = WriteTrust::TrustedPrimary;
    back.statement.parent = ControlStatementParent::ControlSuccessor(ControlSuccessor {
        previous_hash: next.statement.digest(),
        resume_from: engine.block_reference().unwrap(),
    });
    assert!(engine.apply_control(27, &id, back.clone(), vec![]).is_err());
    sign_control(&mut back);
    engine.apply_control(27, &id, back, vec![])?;
    let downgraded = engine.commit(&mut log)?.unwrap();
    assert!(downgraded.seal.signature.is_empty());
    verifier.apply(&CoreStreamFrame::from_block(&downgraded))?;
    engine.write(28, |w| fixture(w, vec![create(space(2, "allowed"))]))?;
    engine.commit(&mut log)?;
    Ok(())
}
