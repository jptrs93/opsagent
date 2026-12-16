use super::*;
use submission::*;

fn authored(operation_id: u32, kind: AuthorKind, id: u64, value: impl Into<Entity>) -> Operation {
    let mut request = op(vec![Mutation::Create(value.into())]);
    request.header.author_kind = kind;
    // Legacy node requests present their bearer in the enrollment exchange.
    if kind != AuthorKind::NodeInvite {
        request.signature = Some(NonEmptyBytes(vec![4]));
    }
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
        revoked_at: None,
        grants: vec![],
        link_key: "k".repeat(32),
    })
}

pub(super) fn invited(name: &str) -> User {
    User::from(LogicalUser {
        id: 0,
        name: Some(NonEmptyString(name.into())),
        email: None,
        password_hash: Some(NonEmptyString("hash".into())),
        authentication: UserAuthentication {
            web_authn_id: vec![1],
            credentials: vec![],
        },
        status: UserStatus::UnapprovedLocked,
        invite: Some(1),
    })
}

pub(super) fn accept(name: &str) -> Operation {
    authored(ACCEPT_INVITE, AuthorKind::UserInvite, 1, invited(name))
}

fn user_decision(name: &str, status: UserStatus, version: u32) -> Operation {
    let mut user = invited(name);
    user.unredacted.id = 1;
    user.unredacted.status = status;
    user.redacted.password_hash = None;
    user.redacted.authentication.web_authn_id.clear();
    let mut request = op(vec![update(user, version)]);
    request.header.operation_id = USER_APPROVAL;
    request
}

fn grant(id: u64) -> Mutation {
    Mutation::Create(
        AuthzGrant {
            id: 0,
            name: None,
            disabled: false,
            builtin: AuthzGrantBuiltin::None,
            users: AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: vec![id] }),
            grant: AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
                template_id: 1,
                args: vec![],
            }),
        }
        .into(),
    )
}

#[test]
fn shares_the_last_invite_use_across_calls_and_replays_once() -> Result<()> {
    let (file, mut e) = File::create("invite-budget");
    e.submit_fixture(
        100,
        op(vec![Mutation::Create(user_link().into())]),
        |_, _| Ok(()),
    )?;
    let mut wrong = accept("wrong");
    wrong.header.author = 2;
    assert!(matches!(
        e.submit_fixture(101, wrong, |_, _| Ok(())),
        Err(Error::Denied)
    ));
    assert!(
        e.submit_fixture(102, accept("Lee"), |_, _| Err(Error::Denied))
            .is_err()
    );
    let accepted = e.submit_fixture(103, accept("Lee"), |_, _| Ok(()))?;
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].entity_id, 1);
    assert!(e.submit_fixture(104, accept("Lee"), |_, _| Ok(())).is_err());
    e.submit_fixture(
        105,
        user_decision("Lee", UserStatus::Rejected, 2),
        |_, _| Ok(()),
    )?;
    let second = e.submit_fixture(106, accept("Lee"), |w, _| {
        assert_eq!(w.view().require::<UserInvite>(1)?.unredacted.uses, 1);
        Ok(())
    })?;
    assert_eq!(second[0].entity_id, 2);
    assert!(matches!(
        e.submit_fixture(106, accept("Sam"), |_, _| Ok(())),
        Err(Error::Invalid("invite closed"))
    ));
    let block = e.commit(&mut Log::default())?.unwrap();
    let events = &block.core.as_ref().unwrap().events;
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
        assert_eq!(events[i].mutations.len(), 1);
        assert_eq!(events[i].signature, Some(NonEmptyBytes(vec![4])));
        assert_eq!(events[i + 1].header.author_kind, AuthorKind::Node);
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
fn approval_grants_belong_to_the_approver_and_preserve_hidden_credentials() -> Result<()> {
    let (_file, mut e) = File::create("approve-grants");
    let template = AuthzGrantTemplate {
        id: 0,
        name: Identifier("access".into()),
        builtin: false,
        spec: AuthzGrantTemplateSpec {
            arguments: vec![],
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
        Err(Error::Invalid("grant requires approved users"))
    ));
    let approve = || user_decision("Lee", UserStatus::Active, 2);
    let mut wrong = approve();
    wrong.header.session = Some(EventHeaderSession::AgentSessionId(7));
    assert!(matches!(
        e.submit_fixture(2, wrong, |_, _| Ok(())),
        Err(Error::Denied)
    ));
    let mut hidden = approve();
    let Mutation::Update {
        entity: Entity::User(u),
        ..
    } = &mut hidden.changes[0]
    else {
        unreachable!()
    };
    u.redacted.password_hash = Some(NonEmptyString("injected".into()));
    assert!(e.submit_fixture(2, hidden, |_, _| Ok(())).is_err());
    assert!(
        e.submit_fixture(2, user_decision("other", UserStatus::Active, 2), |_, _| Ok(
            ()
        ))
        .is_err()
    );
    let mut wrong_target = approve();
    wrong_target.changes.push(grant(9));
    assert!(e.submit_fixture(2, wrong_target, |_, _| Ok(())).is_err());
    let mut reject = user_decision("Lee", UserStatus::Rejected, 2);
    reject.changes.push(grant(1));
    assert!(e.submit_fixture(2, reject, |_, _| Ok(())).is_err());
    let mut request = approve();
    request.changes.push(grant(1));
    let accepted = e.submit_fixture(2, request, |_, original| {
        assert_eq!(original.changes[1], grant(1));
        Ok(())
    })?;
    assert_eq!(accepted[1].entity_id, 1);
    let events = e.commit(&mut Log::default())?.unwrap().core.unwrap().events;
    assert_eq!(events.len(), 4);
    let last = events.last().unwrap();
    assert_eq!(last.header, approve().header);
    assert_eq!(last.signature, approve().signature);
    assert_eq!(last.mutations.len(), 2);
    assert_eq!(last.mutations[1].header.entity_type, GRANT);
    let mut expected = invited("Lee");
    expected.unredacted.id = 1;
    expected.unredacted.status = UserStatus::Active;
    assert_eq!(e.latest::<User>(1)?.unwrap().value, Some(expected));
    Ok(())
}

pub(super) fn enrollment(name: &str) -> Node {
    let mut n = node();
    n.unredacted.id = 0;
    n.unredacted.status = NodeLifecycleStatus::EnrollmentRequested;
    n.unredacted.invite = Some(1);
    n.unredacted.operator.name = Label(name.into());
    n.unredacted.operator.worker = true;
    n.unredacted.operator.enrolled_time = None;
    n.unredacted.reported.identifier = name.into();
    n.unredacted.reported.wg_public_key = "A".repeat(43) + "=";
    n.unredacted.reported.capacity = Some(NodeCapacity {
        cpu_count: PositiveU32(1),
        memory_bytes: PositiveU64(1024),
        disk_bytes: PositiveU64(1024),
        devices: vec![],
    });
    n.unredacted.reported.architecture = Some(CpuArchitecture::Arm64);
    n.unredacted.reported.agent = Some(RunningRelease {
        version: NonEmptyString("1".into()),
        sha256: [1; 32],
    });
    n
}

#[test]
fn enrollment_counts_only_accepted_requests_including_before_approval() -> Result<()> {
    let (_file, mut e) = File::create("invite-node");
    e.write(1, |w| fixture(w, vec![Mutation::Create(node().into())]))?;
    let link = NodeInvite::from(LogicalNodeInvite {
        id: 0,
        label: Some(Label("workers".into())),
        link_key: "a".repeat(32),
        max_uses: Some(PositiveU32(2)),
        uses: 0,
        revoked_at: None,
        expires_at: None,
    });
    e.submit_fixture(1, op(vec![Mutation::Create(link.into())]), |_, _| Ok(()))?;
    let request = |n| authored(ENROLLMENT_REQUEST, AuthorKind::NodeInvite, 1, n);
    let mut mixed = request(enrollment("mixed"));
    mixed.signature = Some(NonEmptyBytes(vec![4]));
    assert!(e.submit_fixture(1, mixed, |_, _| Ok(())).is_err());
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
    let events = e.commit(&mut Log::default())?.unwrap().core.unwrap().events;
    assert_eq!(events[2].header.author_kind, AuthorKind::NodeInvite);
    assert_eq!(events[3].mutations[0].header.entity_type, NODE_INVITE);
    assert_eq!(events[3].header.author_kind, AuthorKind::Node);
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
    e.write(1, |w| fixture(w, vec![Mutation::Create(node().into())]))?;
    let link = NodeInvite::from(LogicalNodeInvite {
        id: 0,
        label: Some(Label("workers".into())),
        link_key: "a".repeat(32),
        max_uses: Some(PositiveU32(1)),
        uses: 0,
        revoked_at: None,
        expires_at: None,
    });
    e.submit_fixture(1, op(vec![Mutation::Create(link.into())]), |_, _| Ok(()))?;
    fn devices(ids: &[&str]) -> Vec<NodeDevice> {
        ids.iter()
            .map(|id| NodeDevice {
                kind: DeviceKind::NvidiaGpu,
                id: NonEmptyString(id.to_string()),
                model: NonEmptyString("accelerator".into()),
                memory_bytes: None,
            })
            .collect()
    }
    fn capacity(r: &mut NodeReported) -> &mut NodeCapacity {
        r.capacity.as_mut().unwrap()
    }
    let request = |change: fn(&mut NodeReported)| {
        let mut n = enrollment("worker");
        let mut report =
            datamodel::partitions::merge_node_reported(n.redacted.reported, n.unredacted.reported)
                .unwrap();
        change(&mut report);
        (n.redacted.reported, n.unredacted.reported) =
            datamodel::partitions::split_node_reported(report);
        authored(ENROLLMENT_REQUEST, AuthorKind::NodeInvite, 1, n)
    };
    let cases: [(&str, fn(&mut NodeReported)); 5] = [
        ("expected a positive number", |r| {
            capacity(r).cpu_count = PositiveU32(0)
        }),
        ("expected a positive number", |r| {
            capacity(r).disk_bytes = PositiveU64(0)
        }),
        ("invalid node devices", |r| {
            capacity(r).devices = devices(&["GPU-b", "GPU-a"])
        }),
        ("invalid node devices", |r| {
            capacity(r).devices = devices(&[""])
        }),
        ("empty agent version", |r| {
            r.agent.as_mut().unwrap().version.0.clear()
        }),
    ];
    for (reason, change) in cases {
        match e.submit_fixture(1, request(change), |_, _| Ok(())) {
            Err(Error::Invalid(found)) if found == reason => {}
            other => panic!("expected the refusal {reason:?}, found {other:?}"),
        }
    }
    e.submit_fixture(
        1,
        request(|r| capacity(r).devices = devices(&["GPU-a", "GPU-b"])),
        |_, _| Ok(()),
    )?;
    Ok(())
}

pub(super) fn agent_link() -> AgentSessionInvite {
    AgentSessionInvite::from(LogicalAgentSessionInvite {
        id: 0,
        user_id: 1,
        label: Some(Label("tools".into())),
        link_key: "a".repeat(32),
        max_uses: Some(PositiveU32(5)),
        uses: 0,
        revoked_at: None,
        expires_at: 2_000_000,
    })
}

pub(super) fn request_agent(session: &str) -> AgentSession {
    AgentSession::from(LogicalAgentSession {
        requested_signing_key: None,
        id: 0,
        user_id: 1,
        session_id: NonEmptyString(session.into()),
        status: AgentSessionStatus::Pending,
        approved_at: None,
        requesting_address: "local".into(),
        approval_code: Some(NonEmptyString("confirm".into())),
        token: None,
        invite: Some(1),
    })
}

fn owner(changes: Vec<Mutation>, operation_id: u32) -> Operation {
    let mut request = op(changes);
    request.header.author = 1;
    request.header.operation_id = operation_id;
    request
}

fn with_agent_link(e: &mut Engine) -> Result<()> {
    e.submit_fixture(1, op(vec![Mutation::Create(user_link().into())]), |_, _| {
        Ok(())
    })?;
    e.submit_fixture(1, accept("Lee"), |_, _| Ok(()))?;
    e.submit_fixture(
        1,
        user_decision("Lee", UserStatus::Active, 2),
        |_, _| Ok(()),
    )?;
    let create = Mutation::Create(agent_link().into());
    assert!(matches!(
        e.submit_fixture(1, op(vec![create.clone()]), |_, _| Ok(())),
        Err(Error::Denied)
    ));
    e.submit_fixture(1, owner(vec![create], ENTITY_WRITES), |_, _| Ok(()))?;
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
    let reports = block.reported.unwrap().events;
    let core = block.core.unwrap().events;
    assert_eq!(reports.len(), 1);
    assert_eq!(core.len(), 1);
    assert_eq!(
        reports[0].header.author_kind,
        AuthorKind::AgentSessionInvite
    );
    assert_eq!(core[0].header.author_kind, AuthorKind::Node);
    assert_eq!(core[0].mutations[0].header.entity_type, AGENT_INVITE);
    let approve = |name, id| {
        let mut s = request_agent(name);
        s.unredacted.id = id;
        s.unredacted.status = AgentSessionStatus::Approved;
        s.unredacted.approved_at = Some(600_010);
        update(s, 2)
    };
    assert!(
        e.submit_fixture(
            600_010,
            owner(vec![approve("one", 1)], VIEWED_UPDATES),
            |_, _| Ok(())
        )
        .is_err()
    );
    assert!(!e.has_pending_writes());
    e.submit_fixture(600_010, agent_request("two"), |_, _| Ok(()))?;
    let mut wrong = owner(vec![approve("two", 2)], VIEWED_UPDATES);
    wrong.header.author = 9;
    assert!(matches!(
        e.submit_fixture(600_010, wrong, |_, _| Ok(())),
        Err(Error::Denied)
    ));
    e.submit_fixture(
        600_010,
        owner(vec![approve("two", 2)], VIEWED_UPDATES),
        |_, _| Ok(()),
    )?;
    let mut link = agent_link();
    link.unredacted.id = 1;
    link.unredacted.uses = 2;
    link.unredacted.revoked_at = Some(600_010);
    link.redacted.link_key.clear();
    let mut forged = link.clone();
    forged.unredacted.uses = 0;
    assert!(
        e.submit_fixture(
            600_010,
            owner(vec![update(forged, 4)], VIEWED_UPDATES),
            |_, _| Ok(())
        )
        .is_err()
    );
    e.submit_fixture(
        600_010,
        owner(vec![update(link, 4)], VIEWED_UPDATES),
        |_, _| Ok(()),
    )?;
    assert!(
        e.submit_fixture(600_010, agent_request("three"), |_, _| Ok(()))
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
fn an_agent_session_is_decided_once_and_revoked_only_after_approval() -> Result<()> {
    use AgentSessionStatus::*;
    const DECISION: &str = "invalid agent session decision";
    let (_file, mut e) = File::create("invite-agent-decisions");
    with_agent_link(&mut e)?;
    let decided = |name, id, status, approved_at, version| {
        let mut s = request_agent(name);
        s.unredacted.id = id;
        s.unredacted.status = status;
        s.unredacted.approved_at = approved_at;
        owner(vec![update(s, version)], VIEWED_UPDATES)
    };
    let refused = |e: &mut Engine, request| {
        assert!(matches!(
            e.submit_fixture(20, request, |_, _| Ok(())),
            Err(Error::Invalid(DECISION))
        ));
    };
    e.submit_fixture(10, agent_request("one"), |_, _| Ok(()))?;
    refused(&mut e, decided("one", 1, Revoked, None, 2));
    refused(&mut e, decided("one", 1, Approved, None, 2));
    e.submit_fixture(20, decided("one", 1, Approved, Some(20), 2), |_, _| Ok(()))?;
    refused(&mut e, decided("one", 1, Rejected, Some(20), 3));
    refused(&mut e, decided("one", 1, Pending, Some(20), 3));
    e.submit_fixture(20, decided("one", 1, Revoked, Some(20), 3), |_, _| Ok(()))?;
    refused(&mut e, decided("one", 1, Approved, Some(20), 4));
    refused(&mut e, decided("one", 1, Rejected, Some(20), 4));

    e.submit_fixture(20, agent_request("two"), |_, _| Ok(()))?;
    e.submit_fixture(20, decided("two", 2, Rejected, None, 2), |_, _| Ok(()))?;
    refused(&mut e, decided("two", 2, Approved, Some(20), 3));
    refused(&mut e, decided("two", 2, Revoked, None, 3));
    Ok(())
}

#[test]
fn recovery_closes_sessions_and_open_invites_before_another_request() -> Result<()> {
    let (_file, mut e) = File::create("invite-recover");
    with_agent_link(&mut e)?;
    let link = UserRecovery::from(LogicalUserRecovery {
        id: 0,
        user_id: 1,
        link_key: "r".repeat(32),
        expires_at: 300,
        redeemed_at: None,
        revoked_at: None,
    });
    e.submit_fixture(10, op(vec![Mutation::Create(link.into())]), |_, _| Ok(()))?;
    let session = UserSession::from(LogicalUserSession {
        id: 1,
        user_id: 1,
        session_id: NonEmptyString("login".into()),
        token_hash: Some(NonEmptyBytes(vec![7])),
        requesting_address: "local".into(),
        user_agent: "client".into(),
        expires_at: 2000,
        revoked_at: None,
    });
    e.write(10, |w| fixture(w, vec![Mutation::Create(session.into())]))?;
    e.submit_fixture(10, agent_request("one"), |_, _| Ok(()))?;
    let password = Some(NonEmptyString("new-hash".into()));
    assert!(matches!(
        e.redeem_recovery(10, 1, password.clone(), |_| Err(Error::Denied)),
        Err(Error::Denied)
    ));
    e.redeem_recovery(10, 1, password.clone(), |_| Ok(()))?;
    assert!(
        e.redeem_recovery(10, 1, password.clone(), |_| Ok(()))
            .is_err()
    );
    assert!(
        e.submit_fixture(10, agent_request("two"), |_, _| Ok(()))
            .is_err()
    );
    let events = e.commit(&mut Log::default())?.unwrap().core.unwrap().events;
    let [.., redeemed, closed] = events.as_slice() else {
        unreachable!()
    };
    assert_eq!(redeemed.header.author_kind, AuthorKind::UserRecovery);
    assert_eq!(redeemed.mutations.len(), 2);
    assert_eq!(closed.header.author_kind, AuthorKind::Node);
    assert_eq!(closed.mutations.len(), 1);
    assert_eq!(closed.mutations[0].header.entity_type, AGENT_INVITE);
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
            .revoked_at,
        Some(10)
    );
    assert_eq!(
        e.latest::<AgentSessionInvite>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .revoked_at,
        Some(10)
    );
    let user = e.latest::<User>(1)?.unwrap().value.unwrap();
    assert_eq!(user.unredacted.status, UserStatus::RecoveringLocked);
    assert_eq!(user.redacted.password_hash, password);
    let mut extra = user_decision("Lee", UserStatus::Active, 4);
    extra.changes.push(grant(1));
    assert!(matches!(
        e.submit_fixture(11, extra, |_, _| Ok(())),
        Err(Error::Invalid("invalid user decision"))
    ));
    e.submit_fixture(11, user_decision("Lee", UserStatus::Active, 4), |_, _| {
        Ok(())
    })?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<User>(1)?
            .unwrap()
            .value
            .unwrap()
            .redacted
            .password_hash,
        password
    );
    Ok(())
}

#[test]
fn root_recovery_leaves_the_admin_active_and_discard_restores_open_invites() -> Result<()> {
    let (_file, mut e) = File::create("invite-root");
    with_agent_link(&mut e)?;
    let root = RootKey {
        signing_public_key: [4; 32],
        id: 1,
        recovery_public_key: WrapKey {
            scheme: RecoveryScheme::HpkeX25519,
            public_key: NonEmptyBytes(vec![1; 32]),
        },
        smk_recovery: SmkRecovery::Symmetric,
        kdf_salt: NonEmptyBytes(vec![3]),
        revoked_at: None,
    };
    e.write(10, |w| fixture(w, vec![Mutation::Create(root.into())]))?;
    e.commit(&mut Log::default())?;
    assert!(matches!(
        e.recover_with_root_key(11, 1, 1, None, |_| Ok(())),
        Err(Error::Denied)
    ));
    e.write(11, |w| {
        fixture(
            w,
            vec![Mutation::Create(permissions::admin_grant(1, 1).into())],
        )
    })?;
    e.commit(&mut Log::default())?;
    e.recover_with_root_key(12, 1, 1, None, |_| Ok(()))?;
    assert!(
        e.submit_fixture(12, agent_request("one"), |_, _| Ok(()))
            .is_err()
    );
    e.discard();
    e.submit_fixture(13, agent_request("one"), |_, _| Ok(()))?;
    e.recover_with_root_key(13, 1, 1, None, |_| Ok(()))?;
    e.commit(&mut Log::default())?;
    let user = e.latest::<User>(1)?.unwrap();
    assert_eq!(user.metadata.authorship.author_kind, AuthorKind::RootKey);
    assert_eq!(user.value.unwrap().unredacted.status, UserStatus::Active);
    assert_eq!(
        e.latest::<AgentSessionInvite>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .revoked_at,
        Some(13)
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
    request.changes.push(update(link.clone(), 2));
    assert!(e.submit_fixture(2, request, |_, _| Ok(())).is_err());
    assert!(
        e.submit_fixture(1000, accept("Lee"), |_, _| Ok(()))
            .is_err()
    );
    assert!(!e.has_pending_writes());
    link.unredacted.uses = 0;
    link.unredacted.revoked_at = Some(1001);
    link.redacted.link_key.clear();
    let mut revoke = op(vec![update(link, 2)]);
    revoke.header.operation_id = VIEWED_UPDATES;
    e.submit_fixture(1001, revoke, |_, _| Ok(()))?;
    e.commit(&mut Log::default())?;
    assert!(e.latest::<User>(1)?.is_none());
    let stored = e.latest::<UserInvite>(1)?.unwrap().value.unwrap();
    assert_eq!(stored.unredacted.uses, 0);
    assert_eq!(stored.redacted.link_key, user_link().redacted.link_key);
    Ok(())
}

#[test]
fn authenticated_link_cannot_cross_invites_or_outlive_its_deadline_in_a_block() -> Result<()> {
    let (_file, mut e) = File::create("invite-caller");
    e.submit_fixture(1, op(vec![Mutation::Create(user_link().into())]), |_, _| {
        Ok(())
    })?;
    assert!(matches!(
        e.submit(2, Caller::UserInvite(2), accept("Lee")),
        Err(Error::Denied)
    ));
    assert!(matches!(
        e.submit(2, Caller::NodeInvite(1), accept("Lee")),
        Err(Error::Denied)
    ));
    e.submit(2, Caller::UserInvite(1), accept("Lee"))?;
    assert!(matches!(
        e.submit(1000, Caller::UserInvite(1), accept("Pat")),
        Err(Error::Invalid("invite closed"))
    ));
    Ok(())
}
