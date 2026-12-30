use super::*;
use datamodel::operation_id::client::{
    APPROVE_AGENT_KEY, COLLECT_AGENT_SESSION, REVOKE_AGENT_SIGNING_KEY,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};
use submission::*;

fn authored(operation_id: u32, kind: AuthorKind, id: u64, value: impl Into<Entity>) -> Operation {
    let mut request = op(vec![Mutation::Create(value.into())]);
    request.header.author_kind = kind;
    request.signature = Some(NonEmptyBytes(vec![4]));
    request.header.author = id;
    request.header.session = None;
    request.header.operation_id = operation_id;
    request
}

fn update(value: impl Into<Entity>, version: u32) -> Mutation {
    Mutation::Update {
        entity: value.into(),
        version,
    }
}

pub(super) fn user_link() -> UserInvite {
    UserInvite::from(LogicalUserInvite {
        id: 0,
        label: Some(Label("join".into())),
        max_uses: Some(PositiveU32(2)),
        uses: 0,
        expires_at: 1000,
        status: UserInviteStatus::Active,
        grants: vec![],
    })
}

pub(super) fn profile(user_id: u64, name: &str) -> UserProfile {
    UserProfile::from(LogicalUserProfile {
        user_id,
        name: Some(NonEmptyString(name.into())),
        email: None,
    })
}

pub(super) fn invited() -> User {
    User::from(LogicalUser {
        id: 0,
        web_authn_id: vec![1],
        status: UserStatus::UnapprovedLocked,
        invite: Some(1),
    })
}

pub(super) fn accept(name: &str) -> Operation {
    let mut request = authored(ACCEPT_INVITE, AuthorKind::UserInvite, 1, invited());
    request
        .changes
        .push(Mutation::Create(profile(0, name).into()).into());
    request
}

fn user_decision(status: UserStatus, version: u32) -> Operation {
    let mut user = invited();
    user.unredacted.id = 1;
    user.unredacted.status = status;
    let mut request = op(vec![update(user, version)]);
    request.header.operation_id = USER_APPROVAL;
    request
}

fn grant(id: u64) -> Mutation {
    let mut g = permissions::admin_grant(0, id);
    g.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(1);
    Mutation::Create(g.into())
}

#[test]
fn shares_the_last_invite_use_across_calls_and_replays_once() -> Result<()> {
    let (file, mut e) = File::create("invite-budget");
    e.submit_fixture(
        100,
        op(vec![Mutation::Create(user_link().into())]).at(100),
        |_, _| Ok(()),
    )?;
    let mut wrong = accept("wrong").at(100);
    wrong.header.author = 2;
    assert!(matches!(
        e.submit_fixture(101, wrong, |_, _| Ok(())),
        Err(Error::Denied)
    ));
    assert!(
        e.submit_fixture(102, accept("Lee").at(100), |_, _| Err(Error::Denied))
            .is_err()
    );
    let accepted = e.submit_fixture(103, accept("Lee").at(100), |_, _| Ok(()))?;
    assert_eq!(accepted.len(), 2);
    assert_eq!(accepted[0].entity_id, 1);
    assert!(
        e.submit_fixture(104, accept("Lee").at(100), |_, _| Ok(()))
            .is_err()
    );
    e.submit_fixture(
        105,
        user_decision(UserStatus::Rejected, 2).at(100),
        |_, _| Ok(()),
    )?;
    let second = e.submit_fixture(106, accept("Lee").at(100), |w, _| {
        assert_eq!(w.view().require::<UserInvite>(1)?.unredacted.uses, 1);
        Ok(())
    })?;
    assert_eq!(second[0].entity_id, 2);
    assert!(matches!(
        e.submit_fixture(106, accept("Sam").at(100), |_, _| Ok(())),
        Err(Error::Invalid("invite closed"))
    ));
    let block = e.commit(&mut Log::default())?.unwrap();
    let events = &block.writes;
    assert_eq!(events.len(), 6);
    for i in [1, 4] {
        assert_eq!(
            events[i].header.operation_id,
            datamodel::operation_id::client::ACCEPT_INVITE
        );
        assert_eq!(
            events[i + 1].header.operation_id,
            crate::operations::system::CONSUME_USER_INVITE
        );
        assert_eq!(events[i].header.author_kind, AuthorKind::UserInvite);
        assert_eq!(events[i].mutations.len(), 2);
        assert_eq!(events[i].mutations[1].header.entity_type, USER_PROFILE);
        assert_eq!(
            events[i].mutations[0].header.entity_id,
            events[i].mutations[1].header.entity_id
        );
        assert_eq!(events[i].signature, Some(NonEmptyBytes(vec![4])));
        assert_eq!(
            events[i + 1].header.author_kind,
            AuthorKind::ControlPrincipal
        );
        assert_eq!(events[i + 1].mutations[0].header.entity_type, USER_INVITE);
        assert!(events[i + 1].signature.is_none());
    }
    let history = e.history::<UserInvite>(1)?;
    assert_eq!(history.len(), 3);
    assert_eq!(
        history
            .last()
            .unwrap()
            .value
            .as_ref()
            .unwrap()
            .unredacted
            .uses,
        2
    );
    drop(e);
    let mut recovered = file.reopen();
    recovered.replay(&block)?;
    assert_eq!(recovered.history::<UserInvite>(1)?, history);
    assert_eq!(
        recovered.indexes().laws.access.users[&NonEmptyString("Lee".into())],
        2
    );
    Ok(())
}

#[test]
fn approval_changes_status_and_grants_without_editing_the_profile() -> Result<()> {
    let (_file, mut e) = File::create("approve-grants");
    let template = ClusterGrantTemplate {
        id: 0,
        name: Identifier("access".into()),
        builtin: ClusterTemplateBuiltin::None,
        spec: ClusterRules {
            rules: vec![permissions::template_rule()],
        },
    };
    e.submit_fixture(
        1,
        op(vec![
            Mutation::Create(user_link().into()),
            Mutation::Create(template.into()),
        ]),
        |_, _| Ok(()),
    )?;
    e.submit_fixture(1, accept("Lee"), |_, _| Ok(()))?;
    // The same grant can only be issued once its target is approved.
    assert!(matches!(
        e.submit_fixture(2, op(vec![grant(1)]), |_, _| Ok(())),
        Err(Error::Law(&law::AUTHZ_EXACT_USERS_APPROVED))
    ));
    let approve = || user_decision(UserStatus::Active, 2);
    let mut wrong = approve();
    wrong.header.author_kind = AuthorKind::Agent;
    assert!(matches!(
        e.submit_fixture(2, wrong, |_, _| Ok(())),
        Err(Error::Denied)
    ));
    let mut hidden = approve();
    amend(&mut hidden, 0, |change| {
        let Mutation::Update {
            entity: Entity::User(u),
            ..
        } = change
        else {
            unreachable!()
        };
        u.redacted.web_authn_id.clear();
    });
    assert!(e.submit_fixture(2, hidden, |_, _| Ok(())).is_err());
    let mut altered = approve();
    altered.changes.push(update(profile(1, "other"), 2).into());
    assert!(e.submit_fixture(2, altered, |_, _| Ok(())).is_err());
    let mut wrong_target = approve();
    wrong_target.changes.push(grant(9).into());
    assert!(e.submit_fixture(2, wrong_target, |_, _| Ok(())).is_err());
    let mut reject = user_decision(UserStatus::Rejected, 2);
    reject.changes.push(grant(1).into());
    assert!(e.submit_fixture(2, reject, |_, _| Ok(())).is_err());
    let mut request = approve();
    request.changes.push(grant(1).into());
    let submitted = request.header.clone();
    let accepted = e.submit_fixture(2, request, |_, original| {
        assert_eq!(original.changes[1], grant(1).into());
        Ok(())
    })?;
    assert_eq!(accepted[1].entity_id, 1);
    let events = e.commit(&mut Log::default())?.unwrap().writes;
    assert_eq!(events.len(), 4);
    let last = events.last().unwrap();
    assert_eq!(last.header, submitted);
    assert_eq!(last.signature, approve().signature);
    assert_eq!(last.mutations.len(), 2);
    assert_eq!(last.mutations[1].header.entity_type, CLUSTER_GRANT);
    let mut expected = invited();
    expected.unredacted.id = 1;
    expected.unredacted.status = UserStatus::Active;
    assert_eq!(e.latest::<User>(1)?.unwrap().value, Some(expected));
    assert_eq!(
        e.latest::<UserProfile>(1)?.unwrap().value,
        Some(profile(1, "Lee"))
    );
    Ok(())
}

pub(super) fn wg_key(name: &str) -> [u8; 32] {
    std::array::from_fn(|i| *name.as_bytes().get(i).unwrap_or(&0))
}

pub(super) fn enrollment(name: &str) -> Node {
    let mut n = node();
    n.unredacted.id = 0;
    n.unredacted.status = NodeLifecycleStatus::EnrollmentRequested;
    n.unredacted.invite = Some(1);
    n.unredacted.capabilities = NodeCapabilities::of(true);
    n.unredacted.operator.enrolled_time = None;
    n.unredacted.reported.tls_key_fingerprint = Sha256::digest(name).into();
    n.unredacted.reported.wg_public_key = wg_key(name);
    n.unredacted.reported.capacity = Some(NodeCapacity {
        cpu_count: PositiveU32(1),
        memory_bytes: PositiveU64(1024),
        disk_bytes: PositiveU64(1024),
        devices: vec![],
    });
    n.unredacted.reported.architecture = Some(CpuArchitecture::Arm64);
    n.unredacted.reported.release = Some(RunningRelease {
        version: SoftwareVersion("1".into()),
        sha256: [1; 32],
        external_time: None,
    });
    prove(&mut n, &[0; 32], &node_key(name));
    n
}

pub(super) fn node_key(name: &str) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&wg_key(name)).unwrap()
}

/// The machine names itself by its signing key and signs the keys it states.
pub(super) fn prove(n: &mut Node, tenant: &[u8; 32], key: &Ed25519KeyPair) {
    let node = &mut n.unredacted;
    node.signing_key = NodeSigningKey::ed25519(key.public_key().as_ref());
    node.operator.name = Label(node.signing_key.fingerprint());
    let digest = node.enrollment_digest(tenant).unwrap();
    node.enrollment_signature = Some(key.sign(&digest).as_ref().try_into().unwrap());
}

#[test]
fn enrollment_counts_only_accepted_requests_including_before_approval() -> Result<()> {
    let (_file, mut e) = File::create("invite-node");
    let link = NodeInvite::from(LogicalNodeInvite {
        id: 0,
        label: Some(Label("workers".into())),
        max_uses: Some(PositiveU32(2)),
        uses: 0,
        status: NodeInviteStatus::Active,
        expires_at: None,
    });
    e.submit_fixture(1, op(vec![Mutation::Create(link.into())]), |_, _| Ok(()))?;
    let request = |n| authored(ENROLLMENT_REQUEST, AuthorKind::NodeInvite, 1, n);
    let mut unsigned = request(enrollment("unsigned"));
    unsigned.signature = None;
    assert!(e.submit(1, Caller::NodeInvite(1), unsigned).is_err());
    let mut wrong = enrollment("other");
    wrong.unredacted.reported.underlay_address =
        NodeReportedUnderlayAddress::IPv6Address(IPv6Address { octets: [1; 16] });
    assert!(e.submit_fixture(1, request(wrong), |_, _| Ok(())).is_err());
    let mut first = enrollment("worker");
    e.submit_fixture(1, request(first.clone()), |_, _| Ok(()))?;
    assert!(
        e.submit_fixture(1, request(first.clone()), |_, _| Ok(()))
            .is_err()
    );
    first.unredacted.id = 2;
    first.unredacted.status = NodeLifecycleStatus::MemberActive;
    first.unredacted.operator.enrolled_time = Some(2);
    e.submit_fixture(2, op(vec![update(first, 2)]), |_, _| Ok(()))?;
    e.submit_fixture(2, request(enrollment("other")), |_, _| Ok(()))?;
    assert!(
        e.submit_fixture(3, request(enrollment("third")), |_, _| Ok(()))
            .is_err()
    );
    let events = e.commit(&mut Log::default())?.unwrap().writes;
    assert_eq!(events[1].header.author_kind, AuthorKind::NodeInvite);
    assert_eq!(events[2].mutations[0].header.entity_type, NODE_INVITE);
    assert_eq!(events[2].header.author_kind, AuthorKind::ControlPrincipal);
    assert_eq!(
        e.latest::<NodeInvite>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .uses,
        2
    );
    Ok(())
}

#[test]
fn an_enrollment_request_states_positive_capacity_and_devices_in_order() -> Result<()> {
    let (_file, mut e) = File::create("invite-node-capacity");
    let link = NodeInvite::from(LogicalNodeInvite {
        id: 0,
        label: Some(Label("workers".into())),
        max_uses: Some(PositiveU32(1)),
        uses: 0,
        status: NodeInviteStatus::Active,
        expires_at: None,
    });
    e.submit_fixture(1, op(vec![Mutation::Create(link.into())]), |_, _| Ok(()))?;
    fn devices(ids: &[&str]) -> Vec<NodeDevice> {
        ids.iter()
            .map(|id| NodeDevice {
                kind: DeviceKind::NvidiaGpu,
                id: DeviceId(id.to_string()),
                model: DeviceModel("accelerator".into()),
                memory_bytes: None,
            })
            .collect()
    }
    fn capacity(r: &mut NodeReported) -> &mut NodeCapacity {
        r.capacity.as_mut().unwrap()
    }
    let request = |change: fn(&mut NodeReported)| {
        let mut n = enrollment("worker");
        change(&mut n.unredacted.reported);
        authored(ENROLLMENT_REQUEST, AuthorKind::NodeInvite, 1, n)
    };
    let cases: [(&Law, fn(&mut NodeReported)); 5] = [
        (&law::POSITIVE_U32_POSITIVE, |r| {
            capacity(r).cpu_count = PositiveU32(0)
        }),
        (&law::POSITIVE_U64_POSITIVE, |r| {
            capacity(r).disk_bytes = PositiveU64(0)
        }),
        (&law::NODE_CAPACITY_DEVICES_SORTED_UNIQUE, |r| {
            capacity(r).devices = devices(&["GPU-b", "GPU-a"])
        }),
        (&law::DEVICE_ID_FORM, |r| {
            capacity(r).devices = devices(&[""])
        }),
        (&law::SOFTWARE_VERSION_FORM, |r| {
            r.release.as_mut().unwrap().version.0.clear()
        }),
    ];
    for (law, change) in cases {
        match e.submit_fixture(1, request(change), |_, _| Ok(())) {
            Err(Error::Law(found)) if found == law => {}
            other => panic!("expected the refusal {law:?}, found {other:?}"),
        }
    }
    e.submit_fixture(
        1,
        request(|r| capacity(r).devices = devices(&["GPU-a", "GPU-b"])),
        |_, _| Ok(()),
    )?;
    Ok(())
}

#[test]
fn an_enrollment_request_states_its_addresses_in_form() -> Result<()> {
    let (_file, mut e) = File::create("invite-node-addresses");
    let link = NodeInvite::from(LogicalNodeInvite {
        id: 0,
        label: Some(Label("workers".into())),
        max_uses: Some(PositiveU32(1)),
        uses: 0,
        status: NodeInviteStatus::Active,
        expires_at: None,
    });
    e.submit_fixture(1, op(vec![Mutation::Create(link.into())]), |_, _| Ok(()))?;
    let v4 = |last| {
        NodeReportedHostAddresses::IPv4Address(IPv4Address {
            octets: [10, 0, 0, last],
        })
    };
    let mapped = IPv6Address {
        octets: std::net::Ipv4Addr::new(10, 0, 0, 1)
            .to_ipv6_mapped()
            .octets(),
    };
    let request = |addresses: Vec<NodeReportedHostAddresses>| {
        let mut n = enrollment("worker");
        n.unredacted.reported.host_addresses = addresses;
        authored(ENROLLMENT_REQUEST, AuthorKind::NodeInvite, 1, n)
    };
    for refused in [
        vec![NodeReportedHostAddresses::IPv6Address(mapped.clone())],
        vec![v4(2), v4(1)],
        vec![v4(1), v4(1)],
        vec![v4(9), v4(10)],
    ] {
        assert!(matches!(
            e.submit_fixture(1, request(refused), |_, _| Ok(())),
            Err(Error::Rule(Rule::NodeEnrollmentForm))
        ));
    }
    let mut underlay = enrollment("worker");
    underlay.unredacted.reported.underlay_address =
        NodeReportedUnderlayAddress::IPv6Address(mapped);
    let underlay = authored(ENROLLMENT_REQUEST, AuthorKind::NodeInvite, 1, underlay);
    assert!(matches!(
        e.submit_fixture(1, underlay, |_, _| Ok(())),
        Err(Error::Rule(Rule::NodeEnrollmentForm))
    ));
    e.submit_fixture(1, request(vec![v4(10), v4(9)]), |_, _| Ok(()))?;
    Ok(())
}

pub(super) fn agent_link() -> AgentSessionInvite {
    AgentSessionInvite::from(LogicalAgentSessionInvite {
        id: 0,
        user_id: 1,
        label: Some(Label("tools".into())),
        max_uses: Some(PositiveU32(5)),
        uses: 0,
        status: AgentSessionInviteStatus::Active,
        expires_at: 2_000_000,
    })
}

fn agent_key(name: &str) -> AgentSigningKey {
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let seed = ring::digest::digest(&ring::digest::SHA256, name.as_bytes());
    let pair = Ed25519KeyPair::from_seed_unchecked(seed.as_ref()).unwrap();
    AgentSigningKey {
        id: 0,
        user_id: 1,
        user_key_id: None,
        public_key: pair.public_key().as_ref().try_into().unwrap(),
        lifetime: 2_000_000,
        status: AgentSigningKeyStatus::AwaitingCollection,
    }
}

pub(super) fn request_agent(session: &str) -> AgentSession {
    AgentSession::from(LogicalAgentSession {
        requested_signing_key: Some(agent_key(session).public_key),
        signing_key_id: None,
        id: 0,
        user_id: 1,
        session_id: NonEmptyString(session.into()),
        status: AgentSessionStatus::Pending,
        requesting_address: "local".into(),
        approval_code: Some(NonEmptyString("confirm".into())),
        token: Some(AgentToken {
            prefix: NonEmptyString(session.into()),
            hash: Some(NonEmptyBytes(vec![7; 32])),
            lifetime: 2_000_000,
        }),
        invite: Some(1),
    })
}

fn viewed_agent(name: &str, id: u64, status: AgentSessionStatus) -> AgentSession {
    let mut session = request_agent(name);
    session.unredacted.id = id;
    session.unredacted.status = status;
    session.redacted.token.as_mut().unwrap().hash = None;
    session
}

fn owner(changes: Vec<Mutation>, operation_id: u32) -> Operation {
    let mut request = op(changes);
    request.header.author = 1;
    request.header.operation_id = operation_id;
    request
}

const OWNER: Caller = Caller::UserSession(1);

fn approve(name: &str) -> Operation {
    owner(
        vec![Mutation::Create(agent_key(name).into())],
        APPROVE_AGENT_KEY,
    )
}

fn activation(name: &str, id: u64, time: i64) -> Operation {
    let mut key = agent_key(name);
    key.id = id;
    key.status = AgentSigningKeyStatus::Active;
    let mut request = owner(vec![update(key, 2)], COLLECT_AGENT_SESSION).at(time);
    request.header.author_kind = AuthorKind::Agent;
    request
}

fn with_agent_link(e: &mut Engine) -> Result<()> {
    e.submit_fixture(1, op(vec![Mutation::Create(user_link().into())]), |_, _| {
        Ok(())
    })?;
    e.submit_fixture(1, accept("Lee"), |_, _| Ok(()))?;
    e.submit_fixture(1, user_decision(UserStatus::Active, 2), |_, _| Ok(()))?;
    let create = Mutation::Create(agent_link().into());
    assert!(matches!(
        e.submit_fixture(1, op(vec![create.clone()]), |_, _| Ok(())),
        Err(Error::Denied)
    ));
    e.submit_fixture(1, owner(vec![create], ENTITY_WRITES), |_, _| Ok(()))?;
    let session = UserSession::from(LogicalUserSession {
        user_key_id: None,
        id: 1,
        user_id: 1,
        session_id: NonEmptyString("login".into()),
        token_hash: Some(NonEmptyBytes(vec![7])),
        requesting_address: "local".into(),
        user_agent: "client".into(),
        lifetime: 2_000_000,
        status: UserSessionStatus::Active,
    });
    e.write(1, |w| fixture(w, vec![Mutation::Create(session.into())]))?;
    e.commit(&mut Log::default())?;
    Ok(())
}

fn agent_request(session: &str) -> Operation {
    authored(
        REQUEST_AGENT_SESSION,
        AuthorKind::AgentSessionInvite,
        1,
        request_agent(session),
    )
}

#[test]
fn agent_requests_expire_without_a_timer_and_only_the_owner_can_decide() -> Result<()> {
    let (_file, mut e) = File::create("invite-agent");
    with_agent_link(&mut e)?;
    e.submit_fixture(10, agent_request("one"), |_, _| Ok(()))?;
    assert!(
        e.submit_fixture(11, agent_request("two"), |_, _| Ok(()))
            .is_err()
    );
    let block = e.commit(&mut Log::default())?.unwrap();
    assert_eq!(block.writes.len(), 2);
    assert_eq!(
        block.writes[0].header.author_kind,
        AuthorKind::AgentSessionInvite
    );
    assert_eq!(
        block.writes[1].header.author_kind,
        AuthorKind::ControlPrincipal
    );
    assert_eq!(
        block.writes[1].mutations[0].header.entity_type,
        AGENT_INVITE
    );
    assert!(
        e.submit(600_010, OWNER, approve("one").at(600_010))
            .is_err()
    );
    assert!(!e.has_pending_writes());
    e.submit_fixture(600_010, agent_request("two").at(600_010), |_, _| Ok(()))?;
    let mut wrong = approve("two").at(600_010);
    wrong.header.author = 9;
    assert!(matches!(
        e.submit(600_010, OWNER, wrong),
        Err(Error::Denied)
    ));
    e.submit(600_010, OWNER, approve("two").at(600_010))?;
    let mut link = agent_link();
    link.unredacted.id = 1;
    link.unredacted.uses = 2;
    link.unredacted.status = AgentSessionInviteStatus::Revoked;
    let mut forged = link.clone();
    forged.unredacted.uses = 0;
    assert!(
        e.submit_fixture(
            600_010,
            owner(vec![update(forged, 4)], REVOKE_LINK).at(600_010),
            |_, _| Ok(())
        )
        .is_err()
    );
    e.submit_fixture(
        600_010,
        owner(vec![update(link, 4)], REVOKE_LINK).at(600_010),
        |_, _| Ok(()),
    )?;
    assert!(
        e.submit_fixture(600_010, agent_request("three").at(600_010), |_, _| Ok(()))
            .is_err()
    );
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<AgentSessionInvite>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .uses,
        2
    );
    assert_eq!(
        e.latest::<AgentSession>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        AgentSessionStatus::Pending
    );
    Ok(())
}

#[test]
fn agent_request_needs_a_prepared_bearer_and_legacy_requests_cannot_collect() -> Result<()> {
    let (_file, mut e) = File::create("invite-agent-token");
    with_agent_link(&mut e)?;
    for (requested, assigned) in [(None, None), (Some(agent_key("bad").public_key), Some(1))] {
        let mut s = request_agent("bad");
        s.unredacted.requested_signing_key = requested;
        s.unredacted.signing_key_id = assigned;
        let op = authored(REQUEST_AGENT_SESSION, AuthorKind::AgentSessionInvite, 1, s);
        assert!(e.submit_fixture(10, op, |_, _| Ok(())).is_err());
    }
    for length in [0, 31, 33] {
        let mut s = request_agent("bad");
        s.redacted.token.as_mut().unwrap().hash = Some(NonEmptyBytes(vec![7; length]));
        let op = authored(REQUEST_AGENT_SESSION, AuthorKind::AgentSessionInvite, 1, s);
        assert!(e.submit_fixture(10, op, |_, _| Ok(())).is_err());
    }
    for lifetime in [0, datamodel::authority::MAX_AGENT_LIFETIME + 1] {
        let mut s = request_agent("bad");
        s.unredacted.token.as_mut().unwrap().lifetime = lifetime;
        let op = authored(REQUEST_AGENT_SESSION, AuthorKind::AgentSessionInvite, 1, s);
        assert!(matches!(
            e.submit_fixture(10, op, |_, _| Ok(())),
            Err(Error::Law(&law::REPORTED_AGENT_SESSION_TOKEN_LIFETIME))
        ));
    }
    let mut old = request_agent("old");
    old.redacted.token = None;
    old.unredacted.token = None;
    let op = authored(
        REQUEST_AGENT_SESSION,
        AuthorKind::AgentSessionInvite,
        1,
        old.clone(),
    );
    assert!(e.submit_fixture(10, op, |_, _| Ok(())).is_err());
    old.unredacted.requested_signing_key = None;
    old.unredacted.id = 1;
    e.write(10, |w| {
        fixture(w, vec![Mutation::Create(old.clone().into())])
    })?;
    old.unredacted.status = AgentSessionStatus::Approved;
    e.write(10, |w| fixture(w, vec![update(old, 2)]))?;
    e.commit(&mut Log::default())?;
    assert!(e.collect_agent(11, 1, None).is_err());
    assert!(!e.has_pending_writes());
    Ok(())
}

#[test]
fn agent_read_access_and_signing_authority_can_be_revoked_independently() -> Result<()> {
    let (_file, mut e) = File::create("agent-independent-access");
    with_agent_link(&mut e)?;
    let mut log = Log::default();
    for (id, name, now) in [(1, "one", 10), (2, "two", 12)] {
        e.submit_fixture(now, agent_request(name), |_, _| Ok(()))?;
        e.submit(now, OWNER, approve(name).at(now))?;
        e.commit(&mut log)?;
        assert_eq!(
            e.collect_agent(now + 1, id, Some(activation(name, id, now + 1)))?,
            AgentSessionStatus::Active
        );
        e.commit(&mut log)?;
    }
    let mut forged = close_agent_session(&e, 1)?;
    forged.header.author_kind = AuthorKind::Agent;
    assert!(e.submit(14, Caller::AgentSession(2), forged).is_err());
    let mut own = close_agent_session(&e, 1)?;
    own.header.author_kind = AuthorKind::Agent;
    e.submit(14, Caller::AgentSession(1), own)?;
    let mut key = e.latest::<AgentSigningKey>(2)?.unwrap().value.unwrap();
    key.status = AgentSigningKeyStatus::Revoked;
    let revoke = owner(vec![update(key, 3)], REVOKE_AGENT_SIGNING_KEY).at(14);
    e.submit(14, OWNER, revoke)?;
    e.commit(&mut log)?;
    assert!(e.session_identity(Caller::AgentSession(1), 15).is_err());
    assert_eq!(
        e.latest::<AgentSigningKey>(1)?
            .unwrap()
            .value
            .unwrap()
            .status,
        AgentSigningKeyStatus::Active
    );
    e.session_identity(Caller::AgentSession(2), 15)?;
    assert_eq!(
        e.latest::<AgentSigningKey>(2)?
            .unwrap()
            .value
            .unwrap()
            .status,
        AgentSigningKeyStatus::Revoked
    );
    Ok(())
}

#[test]
fn pickup_window_starts_at_approval_acceptance_and_expires_without_a_write() -> Result<()> {
    use AgentSessionStatus::*;
    let (_file, mut e) = File::create("invite-agent-window");
    with_agent_link(&mut e)?;
    let mut log = Log::default();
    for name in ["first", "second", "third"] {
        e.submit_fixture(20, agent_request(name), |_, _| Ok(()))?;
        e.submit(20, OWNER, approve(name).at(12))?;
    }
    e.commit(&mut log)?;
    let approval = e.latest::<AgentSession>(1)?.unwrap();
    let key = e.latest::<AgentSigningKey>(1)?.unwrap();
    assert_eq!(key.metadata.authorship.time, 12);
    assert_eq!(key.metadata.acceptance.time, 20);
    assert_eq!(approval.metadata.acceptance.time, 20);
    assert_eq!(approval.value.unwrap().unredacted.signing_key_id, Some(1));
    e.submit(21, OWNER, close_agent_session(&e, 3)?)?;
    e.commit(&mut log)?;
    assert_eq!(e.collect_agent(21, 3, None)?, Revoked);
    assert!(
        e.collect_agent(21, 1, Some(activation("second", 2, 21)))
            .is_err()
    );
    assert!(!e.has_pending_writes());
    assert_eq!(
        e.collect_agent(900_019, 1, Some(activation("first", 1, 900_019)))?,
        Active
    );
    e.commit(&mut log)?;
    assert!(
        e.collect_agent(900_020, 2, Some(activation("second", 2, 900_020)))
            .is_err()
    );
    assert!(!e.has_pending_writes());
    let expired = e.latest::<AgentSession>(2)?.unwrap();
    assert_eq!(expired.metadata.authorship.version.0, 2);
    assert_eq!(expired.value.unwrap().unredacted.status, Approved);
    Ok(())
}

#[test]
fn agent_sessions_only_accept_dedicated_decisions() -> Result<()> {
    use AgentSessionStatus::*;
    let (_file, mut e) = File::create("invite-agent-decisions");
    with_agent_link(&mut e)?;
    e.submit_fixture(10, agent_request("one"), |_, _| Ok(()))?;
    e.commit(&mut Log::default())?;
    for status in [Approved, Rejected, Active, Revoked] {
        let request = owner(
            vec![update(viewed_agent("one", 1, status), 2)],
            datamodel::operation_id::client::VIEWED_UPDATES,
        );
        assert!(matches!(
            e.submit(20, OWNER, request),
            Err(Error::Form(crate::Form::OperationUnknown))
        ));
    }
    e.submit(20, OWNER, approve("one").at(20))?;
    assert!(e.submit(20, OWNER, approve("one").at(20)).is_err());
    e.commit(&mut Log::default())?;
    e.submit(20, OWNER, close_agent_session(&e, 1)?)?;
    assert!(e.submit(20, OWNER, close_agent_session(&e, 1)?).is_err());

    e.submit_fixture(20, agent_request("two"), |_, _| Ok(()))?;
    e.commit(&mut Log::default())?;
    e.submit(20, OWNER, close_agent_session(&e, 2)?)?;
    assert!(e.submit(20, OWNER, approve("two").at(20)).is_err());
    assert!(e.submit(20, OWNER, close_agent_session(&e, 2)?).is_err());
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<AgentSession>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        Revoked
    );
    assert_eq!(
        e.latest::<AgentSession>(2)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        Rejected
    );
    Ok(())
}

#[test]
fn recovery_closes_sessions_and_open_invites_before_another_request() -> Result<()> {
    let (_file, mut e) = File::create("invite-recover");
    with_agent_link(&mut e)?;
    e.submit_fixture(10, agent_request("one"), |_, _| Ok(()))?;
    // Signed redemption is checked by the authority tests. Exercise its
    // session consequence against both committed and staged sessions.
    e.write(10, |w| {
        let mut user = w.view().require::<User>(1)?;
        user.unredacted.status = UserStatus::RecoveringLocked;
        fixture(w, vec![update(user, 3)])?;
        w.end_sessions(1)
    })?;
    assert!(
        e.submit_fixture(10, agent_request("two"), |_, _| Ok(()))
            .is_err()
    );
    let events = e.commit(&mut Log::default())?.unwrap().writes;
    let closed = events.last().unwrap();
    assert_eq!(
        closed.header.operation_id,
        datamodel::operation_id::system::END_SESSIONS
    );
    assert_eq!(closed.header.author_kind, AuthorKind::ControlPrincipal);
    assert!(closed.touches_core() && closed.touches_reported());
    assert!(
        closed
            .mutations
            .iter()
            .any(|m| m.header.entity_type == AGENT_INVITE)
    );
    assert_eq!(
        e.latest::<AgentSession>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        AgentSessionStatus::Rejected
    );
    assert_eq!(
        e.latest::<UserSession>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        UserSessionStatus::Revoked
    );
    assert_eq!(
        e.latest::<AgentSessionInvite>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        AgentSessionInviteStatus::Revoked
    );
    let user = e.latest::<User>(1)?.unwrap().value.unwrap();
    assert_eq!(user.unredacted.status, UserStatus::RecoveringLocked);
    let mut extra = user_decision(UserStatus::Active, 4);
    extra.changes.push(grant(1).into());
    assert!(matches!(
        e.submit_fixture(11, extra, |_, _| Ok(())),
        Err(Error::Rule(Rule::UserApprovalChangesMore))
    ));
    e.submit_fixture(11, user_decision(UserStatus::Active, 4), |_, _| Ok(()))?;
    e.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn root_recovery_cleanup_leaves_the_admin_active_and_discard_restores_open_invites() -> Result<()> {
    let (_file, mut e) = File::create("invite-root");
    with_agent_link(&mut e)?;
    assert!(e.root_admins()?.is_empty());
    e.write(11, |w| {
        fixture(
            w,
            vec![Mutation::Create(permissions::admin_grant(1, 1).into())],
        )
    })?;
    e.commit(&mut Log::default())?;
    let admins = e.root_admins()?;
    assert_eq!(admins.len(), 1);
    assert_eq!(admins[0].user_id, 1);
    e.write(12, |w| w.end_sessions(1))?;
    assert!(
        e.submit_fixture(12, agent_request("one"), |_, _| Ok(()))
            .is_err()
    );
    e.discard();
    e.submit_fixture(13, agent_request("one"), |_, _| Ok(()))?;
    e.write(13, |w| w.end_sessions(1))?;
    e.commit(&mut Log::default())?;
    let user = e.latest::<User>(1)?.unwrap();
    assert_eq!(user.value.unwrap().unredacted.status, UserStatus::Active);
    assert_eq!(
        e.latest::<AgentSessionInvite>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        AgentSessionInviteStatus::Revoked
    );
    Ok(())
}

#[test]
fn expired_or_revoked_invites_and_caller_supplied_counts_never_create_users() -> Result<()> {
    let (_file, mut e) = File::create("invite-boundaries");
    let mut link = user_link();
    link.unredacted.uses = 1;
    assert!(
        e.submit_fixture(
            1,
            op(vec![Mutation::Create(link.clone().into())]),
            |_, _| Ok(())
        )
        .is_err()
    );
    link.unredacted.uses = 0;
    e.submit_fixture(
        1,
        op(vec![Mutation::Create(link.clone().into())]),
        |_, _| Ok(()),
    )?;
    e.commit(&mut Log::default())?;
    let mut request = accept("Lee");
    link.unredacted.id = 1;
    link.unredacted.uses = 1;
    request.changes.push(update(link.clone(), 2).into());
    assert!(e.submit_fixture(2, request, |_, _| Ok(())).is_err());
    assert!(
        e.submit_fixture(1000, accept("Lee"), |_, _| Ok(()))
            .is_err()
    );
    assert!(!e.has_pending_writes());
    link.unredacted.uses = 0;
    link.unredacted.status = UserInviteStatus::Revoked;
    let mut omitted = link.clone();
    omitted.redacted.label = None;
    let mut revoke = op(vec![update(omitted, 2)]);
    revoke.header.operation_id = REVOKE_LINK;
    assert!(e.submit_fixture(1001, revoke, |_, _| Ok(())).is_err());
    let mut revoke = op(vec![update(link, 2)]);
    revoke.header.operation_id = REVOKE_LINK;
    e.submit_fixture(1001, revoke, |_, _| Ok(()))?;
    e.commit(&mut Log::default())?;
    assert!(e.latest::<User>(1)?.is_none());
    let stored = e.latest::<UserInvite>(1)?.unwrap().value.unwrap();
    assert_eq!(stored.unredacted.uses, 0);
    assert_eq!(stored.redacted.label, user_link().redacted.label);
    Ok(())
}

#[test]
fn authenticated_link_cannot_cross_invites_or_outlive_its_deadline_in_a_block() -> Result<()> {
    let (_file, mut e) = File::create("invite-caller");
    e.submit_fixture(1, op(vec![Mutation::Create(user_link().into())]), |_, _| {
        Ok(())
    })?;
    let mut wrong = accept("Lee");
    wrong.header.author = 2;
    assert!(matches!(
        e.submit_fixture(2, wrong, |_, _| Ok(())),
        Err(Error::Denied)
    ));
    assert!(matches!(
        e.submit(2, Caller::NodeInvite(1), accept("Lee")),
        Err(Error::Denied)
    ));
    e.submit_fixture(2, accept("Lee"), |_, _| Ok(()))?;
    assert!(matches!(
        e.submit_fixture(1000, accept("Pat"), |_, _| Ok(())),
        Err(Error::Invalid("invite closed"))
    ));
    Ok(())
}
