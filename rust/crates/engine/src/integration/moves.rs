use super::*;
use crate::{submission::*, tests::deployment};
use datamodel::block::MutationKind;

const ADMIN: Caller = Caller::UserSession(7);
const PLACEHOLDER: u64 = 1 << 52;

fn setup(name: &str, entities: Vec<Entity>) -> Result<(File, Engine)> {
    let (file, mut engine) = File::create(name);
    permissions::bootstrap(&mut engine)?;
    let spaces = vec![
        Mutation::Create(space(1, "default").into()),
        Mutation::Create(space(2, "apps").into()),
        Mutation::Create(space(3, "other").into()),
    ];
    let mut changes = vec![Mutation::Create(allow_nodes().into())];
    changes.extend(entities.into_iter().map(Mutation::Create));
    engine.write(1, |w| {
        fixture(w, spaces)?;
        if changes
            .iter()
            .any(|m| matches!(m, Mutation::Create(Entity::Secret(_))))
        {
            fixture_keys(w, 3)?;
        }
        fixture(w, changes)
    })?;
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
    d.unredacted.scheduling.running = false;
    d
}

fn address(id: u64, space: u64) -> Deployment {
    let mut d = stopped(3, 2);
    d.unredacted.dependencies.addresses.push(DeploymentAddress {
        deployment_id: id,
        space_id: SpaceNumber(space),
    });
    d.unredacted.name = DeploymentName("caller".into());
    let c = d.redacted.spec.as_container_mut();
    c.container.runtime.env_vars.insert(
        EnvKey("HOST".into()),
        ContainerRuntimeEnvVars::AddressEnv(AddressEnv { address_index: 0 }),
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
    clone.unredacted.volume_id = Some(2);
    copy(2, clone)
}

#[test]
fn a_created_deployment_states_no_volume() -> Result<()> {
    let (_file, mut e) = setup("create-volume", vec![stopped(2, 1).into()])?;
    for volume in [2, 3, 9] {
        let mut d = stopped(0, 1);
        d.unredacted.name = DeploymentName("other".into());
        d.unredacted.volume_id = Some(volume);
        assert!(matches!(
            e.submit(1, ADMIN, op(vec![Mutation::Create(d.into())])),
            Err(Error::Law(&law::DEPLOYMENT_VOLUME_FROM_MOVE))
        ));
    }
    Ok(())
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
        request(DEPLOYMENT_MOVE, changes).at(2)
    };
    assert!(matches!(
        e.submit(2, ADMIN, proposal(false)),
        Err(Error::Referenced {
            series: DEPLOYMENT,
            id: 2,
            ..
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
    wrong.changes[2] = update(address(PLACEHOLDER, 2)).into();
    assert!(matches!(
        e.submit(2, ADMIN, wrong),
        Err(Error::Rule(Rule::MoveMutationsDiffer))
    ));
    let mut extra = proposal(true);
    let mut caller = address(PLACEHOLDER + 1, 2);
    caller.unredacted.scheduling.running = true;
    extra.changes[2] = update(caller).into();
    assert!(matches!(
        e.submit(2, ADMIN, extra),
        Err(Error::Rule(Rule::MoveMutationsDiffer))
    ));
    let mut wrong_volume = proposal(true);
    wrong_volume.changes[1] = copy(2, stopped(0, 2)).into();
    assert!(matches!(
        e.submit(2, ADMIN, wrong_volume),
        Err(Error::Rule(Rule::MoveMutationsDiffer))
    ));
    let receipt = e.submit(2, ADMIN, proposal(true))?;
    assert_eq!(receipt[1].kind, MutationKind::Clone);
    assert_eq!(receipt[1].source_id, 2);
    assert_eq!(receipt[1].entity_id, 4);
    let block = e.commit(&mut Log::default())?.unwrap();
    let events = &block.writes;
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
        Err(Error::Law(&law::NETWORK_POLICY_PEERS_IN_DIFFERENT_SPACES))
    ));
    e.submit(2, ADMIN, proposal(3))?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<AuthzGrant>(2)?.unwrap().value, Some(edited));
    Ok(())
}

fn plain(id: u64, space: u64) -> PlainValue {
    PlainValue::from(LogicalPlainValue {
        id,
        space_id: SpaceNumber(space),
        key: FileName("host".into()),
        directory_id: None,
        value: "example.org".into(),
    })
}

fn pinned(id: u64, version: u32) -> Deployment {
    let mut d = stopped(2, 2);
    d.unredacted.dependencies.plain_values.push(PlainValueRef {
        plain_value_id: id,
        version: PositiveU32(version),
    });
    let c = d.redacted.spec.as_container_mut();
    for key in ["HOST", "ALIAS"] {
        c.container.runtime.env_vars.insert(
            EnvKey(key.into()),
            ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
                plain_value_index: 0,
            }),
        );
    }
    d
}

#[test]
fn entity_writes_can_repin_an_update_but_not_a_create() -> Result<()> {
    let (_file, mut e) = setup(
        "entity-write-pins",
        vec![plain(1, 2).into(), pinned(1, 1).into()],
    )?;
    let mut new = plain(0, 2);
    new.redacted.key = FileName("other".into());
    let create = Mutation::Create(new.into());
    // Exercise the operation check directly. Authorisation also rejects
    // a pin whose target has no visible space yet.
    let guessed = op(vec![create.clone(), update(pinned(2, 1))]);
    assert!(matches!(
        e.submit_fixture(2, guessed, |_, _| Ok(())),
        Err(Error::Missing {
            series: PLAIN_VALUE,
            id: 2
        })
    ));

    let mut existing = plain(1, 2);
    existing.redacted.value = "updated.example.org".into();
    e.submit(
        2,
        ADMIN,
        op(vec![create, update(existing), update(pinned(1, 2))]),
    )?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(2)?.unwrap().value,
        Some(pinned(1, 2))
    );
    Ok(())
}

#[test]
fn a_move_asks_for_a_cluster_admin_in_person_or_through_an_agent() -> Result<()> {
    use AuthzPlainValuePermission::*;
    let (_file, mut e) = setup("move-value-access", vec![plain(1, 1).into()])?;
    let allow = |delegation_allowed, kind| AuthzRule {
        effect: AuthzRuleEffect::AuthzAllow(AuthzAllow { delegation_allowed }),
        kind,
    };
    let proposal = |author, kind| {
        let mut r = request(
            PLAIN_VALUE_MOVE,
            vec![copy(1, plain(0, 2)), delete(EntityType::PlainValue, 1)],
        );
        r.header.author = author;
        r.header.author_kind = kind;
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
        e.submit(2, Caller::UserSession(8), proposal(10, AuthorKind::User)),
        Err(Error::Denied)
    ));

    let agent = AgentSession::from(LogicalAgentSession {
        requested_signing_key: None,
        signing_key_id: None,
        id: 7,
        user_id: 9,
        session_id: NonEmptyString("agent".into()),
        status: AgentSessionStatus::Active,
        requesting_address: "local".into(),
        approval_code: None,
        token: Some(AgentToken {
            hash: Some(NonEmptyBytes(vec![1; 32])),
            prefix: NonEmptyString("agent".into()),
            lifetime: 30,
        }),
        invite: None,
    });
    e.write(2, |w| fixture(w, vec![Mutation::Create(agent.into())]))?;
    let through_agent = || proposal(9, AuthorKind::Agent);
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
    value.redacted.value = "different".into();
    changed.changes[0] = copy(1, value).into();
    assert!(matches!(
        e.submit(2, ADMIN, changed),
        Err(Error::Rule(Rule::MoveMutationsDiffer))
    ));
    let mut wrong_version = proposal();
    wrong_version.changes[1] = update(pinned(PLACEHOLDER, 2)).into();
    assert!(matches!(
        e.submit(2, ADMIN, wrong_version),
        Err(Error::Rule(Rule::MoveMutationsDiffer))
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
    changed.redacted.value = "new".into();
    e.submit(2, ADMIN, op(vec![update(changed.clone())]))?;
    changed.unredacted.id = 0;
    changed.unredacted.space_id = SpaceNumber(2);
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
        Err(Error::Rule(Rule::MoveReferrerPinsOldVersion))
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
        Err(Error::Rule(Rule::MoveNotStopped))
    ));
    e.submit(3, ADMIN, op(vec![update(stopped(2, 1))]))?;
    assert!(matches!(
        e.submit(4, ADMIN, proposal(3)),
        Err(Error::Rule(Rule::MoveNotStopped))
    ));
    let report = scheduler::report(
        INSTANCE_STATUSES,
        vec![scheduler::status(2, 1, RunningStatus::Stopped)],
    );
    e.submit(5, Caller::Node(1), report)?;
    e.submit(6, ADMIN, proposal(3))?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(3)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .volume_id,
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
            VaultDirectory::from(LogicalVaultDirectory {
                id: 1,
                space_id: SpaceNumber(2),
                parent_id: None,
                key: FileName("dir".into()),
            })
            .into(),
        ],
    )?;
    let proposal = |space, directory_id| {
        let mut clone = plain(0, space);
        clone.unredacted.directory_id = directory_id;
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
    assert!(matches!(
        e.submit(2, ADMIN, proposal(1, None)),
        Err(Error::Rule(Rule::MoveSameSpace))
    ));
    assert!(matches!(
        e.submit(2, ADMIN, proposal(2, None)),
        Err(Error::Law(&law::PLAIN_VALUE_PLAIN_VALUE_SIBLING_KEY))
    ));
    assert!(matches!(
        e.submit(2, ADMIN, proposal(3, Some(1))),
        Err(Error::Law(&law::PLAIN_VALUE_DIRECTORY_IN_SPACE))
    ));
    let mut stale = proposal(3, None);
    stale.changes[1] = Mutation::Delete {
        entity_type: EntityType::PlainValue,
        id: 1,
        version: 3,
    }
    .into();
    assert!(matches!(
        e.submit(2, ADMIN, stale),
        Err(Error::Version { .. })
    ));
    let mut mismatched = proposal(3, None);
    mismatched.header.operation_id = ASSET_MOVE;
    assert!(matches!(
        e.submit(2, ADMIN, mismatched),
        Err(Error::Rule(Rule::MoveShape))
    ));
    let valid = e.submit(2, ADMIN, proposal(2, Some(1)))?;
    assert_eq!(valid[0].entity_id, 3);
    Ok(())
}

#[test]
fn failed_resealing_and_client_ciphertext_leave_the_source_intact() -> Result<()> {
    let ciphertext = crate::tests::content(Some(SpaceNumber(1)));
    let secret = |id, space, sealed| {
        Secret::from(LogicalSecret {
            id,
            space_id: Some(SpaceNumber(space)),
            key: FileName("token".into()),
            directory_id: None,
            sealed,
        })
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
        Err(Error::Rule(Rule::MoveMutationsDiffer))
    ));
    assert!(matches!(
        e.submit_secret_move(2, ADMIN, proposal(None), |from, to, sealed| {
            assert_eq!((from, to, sealed), (1, 2, &ciphertext));
            Err(Error::Unavailable)
        }),
        Err(Error::Unavailable)
    ));
    let mut system = secret(0, 2, None);
    system.unredacted.space_id = None;
    let to_the_cluster = request(
        SECRET_MOVE,
        vec![copy(1, system), delete(EntityType::Secret, 1)],
    );
    assert!(matches!(
        e.submit_secret_move(2, ADMIN, to_the_cluster, |_, _, _| panic!()),
        Err(Error::Rule(Rule::MoveToSystemSecret))
    ));
    assert!(!e.has_pending_writes());
    assert_eq!(e.latest::<Secret>(1)?.unwrap().value, Some(source));
    Ok(())
}

#[test]
fn moving_an_ingress_certificate_requires_the_exact_pin_and_keeps_the_deployment() -> Result<()> {
    let secret = Secret::from(LogicalSecret {
        id: 1,
        space_id: Some(SpaceNumber(1)),
        directory_id: None,
        key: FileName("cert".into()),
        sealed: Some(crate::tests::content(Some(SpaceNumber(1)))),
    });
    let mut policy = domain_policy(1);
    policy.rule.selector.spaces = SpaceDomainSelectorSpaces::AuthzSpaceValues(AuthzSpaceValues {
        values: vec![SpaceNumber(2)],
    });
    let (_file, mut e) = setup(
        "move-ingress",
        vec![stopped(2, 2).into(), secret.clone().into(), policy.into()],
    )?;
    let ingress = |id, secret_id| {
        let mut i = crate::tests::https(2, "/");
        i.id = id;
        let IngressConfig::HttpsConfig(h) = &mut i.config else {
            unreachable!()
        };
        h.cert_source = Some(HttpsConfigCertSource::SecretCertSource(SecretCertSource {
            secret: SecretRef {
                secret_id,
                version: PositiveU32(1),
            },
        }));
        i
    };
    e.submit(2, ADMIN, op(vec![Mutation::Create(ingress(0, 1).into())]))?;
    e.commit(&mut Log::default())?;
    let mut new = secret;
    new.unredacted.id = 0;
    new.unredacted.space_id = Some(SpaceNumber(2));
    new.redacted.sealed = None;
    let move_op = |pin| {
        request(
            SECRET_MOVE,
            vec![
                copy(1, new.clone()),
                update(pin),
                delete(EntityType::Secret, 1),
            ],
        )
    };
    let mut wrong = ingress(1, PLACEHOLDER);
    wrong.listen.push(IngressListen {
        node: None,
        addresses: vec![],
    });
    assert!(
        e.submit_secret_move(3, ADMIN, move_op(wrong), |_, _, _| unreachable!())
            .is_err()
    );
    let op = move_op(ingress(1, PLACEHOLDER));
    e.submit_secret_move(3, ADMIN, op, |old, id, _| {
        assert_eq!((old, id), (1, 2));
        Ok(crate::tests::content(Some(SpaceNumber(2))))
    })?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<Ingress>(1)?.unwrap().value, Some(ingress(1, 2)));
    assert_eq!(e.indexes().entities.versions[&(DEPLOYMENT, 2)], 1);
    let input = |secret_id| crate::resources::InputRefs {
        secrets: vec![SecretRef {
            secret_id,
            version: PositiveU32(1),
        }],
        plain_values: vec![],
    };
    assert!(matches!(e.node_inputs(1, input(1)), Err(Error::Denied)));
    assert_eq!(e.node_inputs(1, input(2))?.secrets.len(), 1);
    Ok(())
}
