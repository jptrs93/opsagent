use super::*;
use crate::{submission::*, tests::deployment};
use datamodel::block::MutationKind;

const ADMIN: Caller = Caller::UserSession(7);
const PLACEHOLDER: u64 = 1 << 52;

fn setup(name: &str, entities: Vec<Entity>) -> Result<(File, Engine)> {
    let (file, mut engine) = File::create(name);
    permissions::bootstrap(&mut engine)?;
    let mut changes = vec![
        Mutation::Create(space(1, "default").into()),
        Mutation::Create(space(2, "apps").into()),
        Mutation::Create(space(3, "other").into()),
        Mutation::Create(node().into()),
        Mutation::Create(allow_nodes().into()),
    ];
    changes.extend(entities.into_iter().map(Mutation::Create));
    engine.write(1, |w| fixture(w, changes))?;
    engine.commit(&mut Log::default())?;
    Ok((file, engine))
}

fn request(operation_id: u32, changes: Vec<Mutation>) -> Operation {
    let mut request = op(changes);
    request.header.operation_id = operation_id;
    request
}

fn copy(source_id: u64, v: impl Into<Entity>) -> Mutation {
    Mutation::Clone {
        source_id,
        entity: v.into(),
    }
}

fn update(v: impl Into<Entity>) -> Mutation {
    Mutation::Update {
        entity: v.into(),
        version: 2,
    }
}

fn delete(entity_type: EntityType, id: u64) -> Mutation {
    Mutation::Delete {
        entity_type,
        id,
        version: 2,
    }
}

fn stopped(id: u64, space: u64) -> Deployment {
    let mut d = deployment(id, space, 1);
    d.scheduling.running = false;
    d
}

fn address(id: u64, space: u64) -> Deployment {
    let mut d = stopped(3, 2);
    d.name = NonEmptyString("caller".into());
    let DeploymentSpecWorkload::ContainerSpec(c) = &mut d.spec.workload;
    c.runtime.env_vars.insert(
        EnvKey("HOST".into()),
        ContainerRuntimeEnvVars::AddressEnv(AddressEnv {
            deployment_id: id,
            space_id: SpaceNumber(space),
        }),
    );
    d
}

fn policy(id: u64, space: u64) -> NetworkPolicy {
    NetworkPolicy {
        id: 1,
        action: NetworkPolicyAction::Allow,
        source: NetworkPolicyPeer {
            target: NetworkPolicyPeerTarget::DeploymentPeer(DeploymentPeer { deployment_id: id }),
        },
        destination: NetworkPolicyPeer {
            target: NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
                space_id: SpaceNumber(space),
            }),
        },
        ports: vec![],
    }
}

fn deployment_rule(deployments: Option<Vec<u64>>) -> AuthzRule {
    AuthzRule {
        effect: AuthzRuleEffect::AuthzAllow(AuthzAllow {
            delegation_allowed: false,
        }),
        kind: AuthzRuleKind::AuthzDeploymentRule(AuthzDeploymentRule {
            permissions: vec![AuthzDeploymentPermission::View],
            scope: match deployments {
                Some(values) => {
                    AuthzDeploymentRuleScope::AuthzDeploymentValues(AuthzDeploymentValues {
                        values,
                    })
                }
                None => AuthzDeploymentRuleScope::AuthzAllSpaces(AuthzAllSpaces {}),
            },
        }),
    }
}

fn grant() -> AuthzGrant {
    permissions::grant_of(2, 10, vec![deployment_rule(Some(vec![2]))])
}

fn moved_deployment(space: u64) -> Mutation {
    let mut clone = stopped(0, space);
    clone.volume_id = Some(2);
    copy(2, clone)
}

#[test]
fn deployment_move_checks_grants_and_all_referrers_atomically_and_replays() -> Result<()> {
    let (file, mut e) = setup(
        "move-deployment",
        vec![
            stopped(2, 1).into(),
            address(2, 1).into(),
            policy(2, 3).into(),
            grant().into(),
        ],
    )?;
    e.sync()?;
    let proposal = |prefix: bool| {
        let mut changes = vec![];
        if prefix {
            changes.push(delete(EntityType::AuthzGrant, 2));
        }
        let target = PLACEHOLDER + changes.len() as u64;
        changes.extend([
            moved_deployment(2),
            update(address(target, 2)),
            update(policy(target, 3)),
            delete(EntityType::Deployment, 2),
        ]);
        request(DEPLOYMENT_MOVE, changes)
    };
    assert!(matches!(
        e.submit(2, ADMIN, proposal(false)),
        Err(Error::Referenced {
            series: DEPLOYMENT,
            id: 2
        })
    ));
    let mut missing = proposal(true);
    missing.changes.remove(3);
    assert!(matches!(
        e.submit(2, ADMIN, missing),
        Err(Error::Referenced { .. })
    ));
    assert!(!e.has_pending_writes());
    assert!(e.latest::<AuthzGrant>(2)?.unwrap().value.is_some());
    let mut wrong = proposal(true);
    wrong.changes[2] = update(address(PLACEHOLDER, 2));
    assert!(matches!(e.submit(2, ADMIN, wrong), Err(Error::Invalid(_))));
    let mut extra = proposal(true);
    let mut caller = address(PLACEHOLDER + 1, 2);
    caller.scheduling.running = true;
    extra.changes[2] = update(caller);
    assert!(matches!(e.submit(2, ADMIN, extra), Err(Error::Invalid(_))));
    let mut wrong_volume = proposal(true);
    wrong_volume.changes[1] = copy(2, stopped(0, 2));
    assert!(matches!(
        e.submit(2, ADMIN, wrong_volume),
        Err(Error::Invalid(_))
    ));
    let receipt = e.submit(2, ADMIN, proposal(true))?;
    assert_eq!(receipt[1].kind, MutationKind::Clone);
    assert_eq!(receipt[1].source_id, 2);
    assert_eq!(receipt[1].entity_id, 4);
    let block = e.commit(&mut Log::default())?.unwrap();
    let events = &block.core.as_ref().unwrap().events;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].header.operation_id, DEPLOYMENT_MOVE);
    assert_eq!(events[0].mutations.len(), 5);
    drop(e);
    let mut e = file.reopen();
    e.replay(&block)?;
    assert!(e.latest::<Deployment>(2)?.unwrap().value.is_none());
    assert!(e.latest::<AuthzGrant>(2)?.unwrap().value.is_none());
    assert_eq!(
        e.latest::<Deployment>(3)?.unwrap().value,
        Some(address(4, 2))
    );
    assert_eq!(
        e.latest::<NetworkPolicy>(1)?.unwrap().value,
        Some(policy(4, 3))
    );
    assert_eq!(e.indexes().laws.deployments.volumes.get(&2), Some(&4));
    Ok(())
}

#[test]
fn deployment_move_accepts_an_explicit_grant_edit_but_rechecks_peer_spaces() -> Result<()> {
    let (_file, mut e) = setup(
        "move-policy",
        vec![stopped(2, 1).into(), policy(2, 2).into(), grant().into()],
    )?;
    let edited = permissions::grant_of(2, 10, vec![deployment_rule(None)]);
    let proposal = |space| {
        request(
            DEPLOYMENT_MOVE,
            vec![
                update(edited.clone()),
                moved_deployment(space),
                update(policy(PLACEHOLDER + 1, 2)),
                delete(EntityType::Deployment, 2),
            ],
        )
    };
    assert!(matches!(
        e.submit(2, ADMIN, proposal(2)),
        Err(Error::Invalid(_))
    ));
    e.submit(2, ADMIN, proposal(3))?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<AuthzGrant>(2)?.unwrap().value, Some(edited));
    Ok(())
}

fn plain(id: u64, space: u64) -> PlainValue {
    PlainValue {
        id,
        space_id: SpaceNumber(space),
        fs: PlainValueFs {
            key: FileName("host".into()),
            directory_id: None,
        },
        value: "example.org".into(),
    }
}

fn pinned(id: u64, version: u32) -> Deployment {
    let mut d = stopped(2, 2);
    let DeploymentSpecWorkload::ContainerSpec(c) = &mut d.spec.workload;
    for key in ["HOST", "ALIAS"] {
        c.runtime.env_vars.insert(
            EnvKey(key.into()),
            ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
                plain_value: PlainValueRef {
                    plain_value_id: id,
                    version: PositiveU32(version),
                },
            }),
        );
    }
    d
}

#[test]
fn a_move_asks_for_a_cluster_admin_in_person_or_through_an_agent() -> Result<()> {
    use AuthzPlainValuePermission::*;
    let (_file, mut e) = setup("move-value-access", vec![plain(1, 1).into()])?;
    let allow = |delegation_allowed, kind| AuthzRule {
        effect: AuthzRuleEffect::AuthzAllow(AuthzAllow { delegation_allowed }),
        kind,
    };
    let proposal = |author, session| {
        let mut r = request(
            PLAIN_VALUE_MOVE,
            vec![copy(1, plain(0, 2)), delete(EntityType::PlainValue, 1)],
        );
        r.header.author = author;
        r.header.session = Some(session);
        r
    };
    let give = |user, rule| {
        op(vec![Mutation::Create(
            permissions::grant_of(0, user, vec![rule]).into(),
        )])
    };
    let every_value = AuthzRuleKind::AuthzPlainValueRule(AuthzPlainValueRule {
        permissions: vec![View, Write, Delete],
        spaces: AuthzPlainValueRuleSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
    });
    e.submit(2, ADMIN, give(10, allow(false, every_value)))?;
    assert!(matches!(
        e.submit(
            2,
            Caller::UserSession(8),
            proposal(10, EventHeaderSession::UserSessionId(8))
        ),
        Err(Error::Denied)
    ));

    let agent = AgentSession {
        id: 7,
        user_id: 9,
        session_id: NonEmptyString("agent".into()),
        status: AgentSessionStatus::Approved,
        approved_at: Some(1),
        requesting_address: "local".into(),
        approval_code: None,
        token: Some(AgentToken {
            hash: Some(NonEmptyBytes(vec![1])),
            prefix: NonEmptyString("agent".into()),
            expires_at: 30,
        }),
        invite: None,
    };
    e.write(2, |w| fixture(w, vec![Mutation::Create(agent.into())]))?;
    let through_agent = || proposal(9, EventHeaderSession::AgentSessionId(7));
    assert!(matches!(
        e.submit(2, Caller::AgentSession(7), through_agent()),
        Err(Error::Denied)
    ));
    let access = AuthzRuleKind::AuthzAccessRule(AuthzAccessRule {
        permissions: vec![AuthzAccessPermission::Write],
    });
    e.submit(2, ADMIN, give(9, allow(true, access)))?;
    e.submit(2, Caller::AgentSession(7), through_agent())?;
    Ok(())
}

#[test]
fn value_move_requires_exact_content_and_complete_repinning() -> Result<()> {
    let (_file, mut e) = setup("move-value", vec![plain(1, 1).into()])?;
    let proposal = || {
        request(
            PLAIN_VALUE_MOVE,
            vec![
                copy(1, plain(0, 2)),
                update(pinned(PLACEHOLDER, 1)),
                delete(EntityType::PlainValue, 1),
            ],
        )
    };
    let mut bob = proposal();
    bob.header.author = 10;
    bob.header.session = Some(EventHeaderSession::UserSessionId(8));
    assert!(matches!(
        e.submit(2, Caller::UserSession(8), bob),
        Err(Error::Denied)
    ));
    // The new reference is in the open block, not the committed tree.
    e.write(2, |w| {
        fixture(w, vec![Mutation::Create(pinned(1, 1).into())])
    })?;
    let mut omitted = proposal();
    omitted.changes.remove(1);
    assert!(matches!(
        e.submit(2, ADMIN, omitted),
        Err(Error::Referenced { .. })
    ));
    let mut changed = proposal();
    let mut value = plain(0, 2);
    value.value = "different".into();
    changed.changes[0] = copy(1, value);
    assert!(matches!(
        e.submit(2, ADMIN, changed),
        Err(Error::Invalid(_))
    ));
    let mut wrong_version = proposal();
    wrong_version.changes[1] = update(pinned(PLACEHOLDER, 2));
    assert!(matches!(
        e.submit(2, ADMIN, wrong_version),
        Err(Error::Invalid(_))
    ));
    let receipt = e.submit(2, ADMIN, proposal())?;
    assert_eq!(receipt[0].entity_id, 2);
    assert!(matches!(
        e.submit(2, ADMIN, proposal()),
        Err(Error::Missing { id: 1, .. })
    ));
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(2)?.unwrap().value,
        Some(pinned(2, 1))
    );
    Ok(())
}

#[test]
fn moving_a_value_cannot_upgrade_a_historical_pin() -> Result<()> {
    let (_file, mut e) = setup(
        "move-old-pin",
        vec![plain(1, 1).into(), pinned(1, 1).into()],
    )?;
    let mut changed = plain(1, 1);
    changed.value = "new".into();
    e.submit(2, ADMIN, op(vec![update(changed.clone())]))?;
    changed.id = 0;
    changed.space_id = SpaceNumber(2);
    let proposal = request(
        PLAIN_VALUE_MOVE,
        vec![
            copy(1, changed),
            update(pinned(PLACEHOLDER, 1)),
            Mutation::Delete {
                entity_type: EntityType::PlainValue,
                id: 1,
                version: 3,
            },
        ],
    );
    assert!(matches!(
        e.submit(2, ADMIN, proposal),
        Err(Error::Invalid("deployment pins an older version"))
    ));
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(2)?.unwrap().value,
        Some(pinned(1, 1))
    );
    Ok(())
}

#[test]
fn deployment_must_be_stopped_in_configuration_and_on_the_node() -> Result<()> {
    let (_file, mut e) = setup("move-running", vec![])?;
    e.submit(
        1,
        ADMIN,
        op(vec![Mutation::Create(deployment(0, 1, 1).into())]),
    )?;
    let proposal = |version| {
        request(
            DEPLOYMENT_MOVE,
            vec![
                moved_deployment(2),
                Mutation::Delete {
                    entity_type: EntityType::Deployment,
                    id: 2,
                    version,
                },
            ],
        )
    };
    assert!(matches!(
        e.submit(2, ADMIN, proposal(2)),
        Err(Error::Invalid("deployment must be stopped"))
    ));
    e.submit(3, ADMIN, op(vec![update(stopped(2, 1))]))?;
    assert!(matches!(
        e.submit(4, ADMIN, proposal(3)),
        Err(Error::Invalid("deployment still has an active instance"))
    ));
    let report = scheduler::report(
        INSTANCE_STATUSES,
        vec![scheduler::status(2, 1, RunningStatus::Stopped)],
    );
    e.submit(5, Caller::Node(1), report)?;
    e.submit(6, ADMIN, proposal(3))?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(3)?.unwrap().value.unwrap().volume_id,
        Some(2)
    );
    Ok(())
}

#[test]
fn move_requires_a_fresh_source_and_a_legal_destination() -> Result<()> {
    let (_file, mut e) = setup(
        "move-destination",
        vec![
            plain(1, 1).into(),
            plain(2, 2).into(),
            VaultDirectory {
                id: 1,
                space_id: SpaceNumber(2),
                parent_id: None,
                key: FileName("dir".into()),
            }
            .into(),
        ],
    )?;
    let proposal = |space, directory_id| {
        let mut clone = plain(0, space);
        clone.fs.directory_id = directory_id;
        request(
            PLAIN_VALUE_MOVE,
            vec![copy(1, clone), delete(EntityType::PlainValue, 1)],
        )
    };
    assert!(matches!(
        e.submit(2, ADMIN, proposal(0, None)),
        Err(Error::Missing {
            series: crate::series::SPACE,
            id: 0
        })
    ));
    for (space, dir) in [(1, None), (2, None), (3, Some(1))] {
        assert!(matches!(
            e.submit(2, ADMIN, proposal(space, dir)),
            Err(Error::Invalid(_))
        ));
    }
    let mut stale = proposal(3, None);
    stale.changes[1] = Mutation::Delete {
        entity_type: EntityType::PlainValue,
        id: 1,
        version: 3,
    };
    assert!(matches!(
        e.submit(2, ADMIN, stale),
        Err(Error::Version { .. })
    ));
    let mut mismatched = proposal(3, None);
    mismatched.header.operation_id = ASSET_MOVE;
    assert!(matches!(
        e.submit(2, ADMIN, mismatched),
        Err(Error::Invalid(_))
    ));
    let valid = e.submit(2, ADMIN, proposal(2, Some(1)))?;
    assert_eq!(valid[0].entity_id, 3);
    Ok(())
}

#[test]
fn failed_resealing_and_client_ciphertext_leave_the_source_intact() -> Result<()> {
    let ciphertext = SealedSecret {
        smk_version: PositiveU32(1),
        ciphertext: NonEmptyBytes(vec![2; 32]),
        nonce: NonEmptyBytes(vec![3; 12]),
    };
    let secret = |id, space, sealed| Secret {
        id,
        space_id: Some(SpaceNumber(space)),
        fs: SecretFs {
            key: FileName("token".into()),
            directory_id: None,
        },
        sealed,
        value: None,
    };
    let source = secret(1, 1, Some(ciphertext.clone()));
    let (_file, mut e) = setup("move-locked", vec![source.clone().into()])?;
    let proposal = |sealed| {
        request(
            SECRET_MOVE,
            vec![copy(1, secret(0, 2, sealed)), delete(EntityType::Secret, 1)],
        )
    };
    assert!(matches!(
        e.submit_secret_move(
            2,
            ADMIN,
            proposal(Some(ciphertext.clone())),
            |_, _, _| panic!()
        ),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        e.submit_secret_move(2, ADMIN, proposal(None), |from, to, sealed| {
            assert_eq!((from, to, sealed), (1, 2, &ciphertext));
            Err(Error::Unavailable)
        }),
        Err(Error::Unavailable)
    ));
    let mut system = secret(0, 2, None);
    system.space_id = None;
    let to_the_cluster = request(
        SECRET_MOVE,
        vec![copy(1, system), delete(EntityType::Secret, 1)],
    );
    assert!(matches!(
        e.submit_secret_move(2, ADMIN, to_the_cluster, |_, _, _| panic!()),
        Err(Error::Invalid("a system secret does not move"))
    ));
    assert!(!e.has_pending_writes());
    assert_eq!(e.latest::<Secret>(1)?.unwrap().value, Some(source));
    Ok(())
}
