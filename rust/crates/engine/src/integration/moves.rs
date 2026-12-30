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
    let mut changes = vec![
        Mutation::Create(allow_nodes().into()),
        Mutation::Create(crate::tests::source(&[1, 2, 3]).into()),
    ];
    changes.extend(entities.into_iter().map(Mutation::Create));
    engine.write(1, |w| {
        fixture(w, spaces)?;
        fixture(
            w,
            (1..=3)
                .map(|id| Mutation::Create(permissions::local_admin(id + 9, 9, id).into()))
                .collect(),
        )?;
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
    d.unredacted.spec.as_container_mut().networking.connects_to =
        vec![NetworkingConfigConnectsTo::DeploymentTarget(
            DeploymentTarget { deployment_id: id },
        )];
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
        space_id: SpaceNumber(space),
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

fn deployment_rule(ids: Option<Vec<u64>>) -> SpaceRule {
    permissions::deployment_rule(vec![AuthzDeploymentPermission::View], ids)
}

fn grant() -> SpaceGrant {
    permissions::space_grant(2, 10, vec![deployment_rule(Some(vec![2]))])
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
            changes.push(delete(EntityType::SpaceGrant, 2));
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
    assert!(!e.has_pending_writes());
    assert!(e.latest::<SpaceGrant>(2)?.unwrap().value.is_some());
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
    assert!(e.latest::<SpaceGrant>(2)?.unwrap().value.is_none());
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
    let edited = permissions::space_grant(2, 10, vec![deployment_rule(None)]);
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
    assert_eq!(e.latest::<SpaceGrant>(2)?.unwrap().value, Some(edited));
    Ok(())
}

fn plain(id: u64, space: u64) -> PlainValue {
    PlainValue::from(LogicalPlainValue {
        id,
        space_id: SpaceNumber(space),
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
fn placement_lifetime_is_bound_to_the_file_in_its_own_space() -> Result<()> {
    let (_file, mut e) = setup("value-lifetime", vec![])?;
    let content = || Mutation::Create(plain(0, 1).into());
    let place = |space| Mutation::Create(plain_placement(0, space, "name").into());
    for changes in [
        vec![content()],
        vec![place(1)],
        vec![place(1), content()],
        vec![content(), place(2)],
        vec![content(), place(1), place(1)],
    ] {
        assert!(e.submit_fixture(2, op(changes), |_, _| Ok(())).is_err());
    }
    let receipts = e.submit(2, ADMIN, op(vec![content(), place(1)]))?;
    assert_eq!(receipts[0].entity_id, 1);
    assert_eq!(receipts[1].entity_id, 1);
    let unlink = || delete(EntityType::PlainValuePlacement, 1);
    let remove = || delete(EntityType::PlainValue, 1);
    for changes in [
        vec![remove()],
        vec![unlink()],
        vec![remove(), unlink()],
        vec![update(plain_placement(1, 2, "new"))],
    ] {
        assert!(e.submit_fixture(2, op(changes), |_, _| Ok(())).is_err());
    }
    e.submit(2, ADMIN, op(vec![unlink(), remove()]))?;
    e.commit(&mut Log::default())?;
    assert!(e.latest::<PlainValue>(1)?.unwrap().value.is_none());
    assert!(e.latest::<PlainValuePlacement>(1)?.unwrap().value.is_none());
    Ok(())
}

#[test]
fn entity_writes_can_repin_an_update_but_not_a_create() -> Result<()> {
    let (_file, mut e) = setup(
        "entity-write-pins",
        vec![
            plain(1, 2).into(),
            plain_placement(1, 2, "host").into(),
            pinned(1, 1).into(),
        ],
    )?;
    let create = Mutation::Create(plain(0, 2).into());
    let place = Mutation::Create(plain_placement(0, 2, "other").into());
    // Exercise the operation check directly. Authorisation also rejects
    // a pin whose target has no visible space yet.
    let guessed = op(vec![create.clone(), place.clone(), update(pinned(2, 1))]);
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
        op(vec![create, place, update(existing), update(pinned(1, 2))]),
    )?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(2)?.unwrap().value,
        Some(pinned(1, 2))
    );
    Ok(())
}

#[test]
fn a_move_needs_both_scopes_for_a_person_or_agent() -> Result<()> {
    use AuthzPlainValuePermission::*;
    let (_file, mut e) = setup(
        "move-value-access",
        vec![plain(1, 1).into(), plain_placement(1, 1, "host").into()],
    )?;
    let allow = |delegation_allowed, kind| SpaceRule {
        effect: SpaceRuleEffect::AuthzAllow(AuthzAllow { delegation_allowed }),
        kind,
    };
    let proposal = |author, kind| {
        let mut r = request(
            PLAIN_VALUE_MOVE,
            vec![
                copy(1, plain(0, 2)),
                Mutation::Create(plain_placement(0, 2, "host").into()),
                delete(EntityType::PlainValuePlacement, 1),
                delete(EntityType::PlainValue, 1),
            ],
        );
        r.header.author = author;
        r.header.author_kind = kind;
        r
    };
    let give = |space, user, rule| {
        op(vec![Mutation::Create(
            SpaceGrant {
                space_id: SpaceNumber(space),
                ..permissions::space_grant(0, user, vec![rule])
            }
            .into(),
        )])
    };
    let every_value = SpaceRuleKind::AuthzPlainValueRule(AuthzPlainValueRule {
        permissions: vec![View, Write, Delete],
    });
    e.submit(2, ADMIN, give(1, 10, allow(false, every_value.clone())))?;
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
    e.submit(2, ADMIN, give(1, 9, allow(true, every_value.clone())))?;
    assert!(matches!(
        e.submit(2, Caller::AgentSession(7), through_agent()),
        Err(Error::Denied)
    ));
    e.submit(2, ADMIN, give(2, 9, allow(true, every_value)))?;
    e.submit(2, Caller::AgentSession(7), through_agent())?;
    Ok(())
}

#[test]
fn value_move_requires_exact_content_and_complete_repinning() -> Result<()> {
    let (_file, mut e) = setup(
        "move-value",
        vec![plain(1, 1).into(), plain_placement(1, 1, "host").into()],
    )?;
    let proposal = || {
        request(
            PLAIN_VALUE_MOVE,
            vec![
                copy(1, plain(0, 2)),
                Mutation::Create(plain_placement(0, 2, "host").into()),
                update(pinned(PLACEHOLDER, 1)),
                delete(EntityType::PlainValuePlacement, 1),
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
    omitted.changes.remove(2);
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
    wrong_version.changes[2] = update(pinned(PLACEHOLDER, 2)).into();
    assert!(matches!(
        e.submit(2, ADMIN, wrong_version),
        Err(Error::Rule(Rule::MoveMutationsDiffer))
    ));
    let receipt = e.submit(2, ADMIN, proposal())?;
    assert_eq!(receipt[0].entity_id, 2);
    assert!(matches!(e.submit(2, ADMIN, proposal()), Err(Error::Denied)));
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(2)?.unwrap().value,
        Some(pinned(2, 1))
    );
    Ok(())
}

#[test]
fn renaming_a_pinned_value_and_moving_it_use_independent_versions() -> Result<()> {
    let (_file, mut e) = setup(
        "move-renamed",
        vec![
            plain(1, 1).into(),
            plain_placement(1, 1, "host").into(),
            pinned(1, 1).into(),
        ],
    )?;
    e.submit(2, ADMIN, op(vec![update(plain_placement(1, 1, "alias"))]))?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(2)?.unwrap().value,
        Some(pinned(1, 1))
    );
    assert_eq!(e.history::<Deployment>(2)?.len(), 1);
    assert_eq!(e.history::<PlainValue>(1)?.len(), 1);
    let proposal = |version| {
        request(
            PLAIN_VALUE_MOVE,
            vec![
                copy(1, plain(0, 2)),
                Mutation::Create(plain_placement(0, 2, "alias").into()),
                update(pinned(PLACEHOLDER, 1)),
                Mutation::Delete {
                    entity_type: EntityType::PlainValuePlacement,
                    id: 1,
                    version,
                },
                delete(EntityType::PlainValue, 1),
            ],
        )
    };
    assert!(matches!(
        e.submit(3, ADMIN, proposal(2)),
        Err(Error::Version { .. })
    ));
    e.submit(3, ADMIN, proposal(3))?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Deployment>(2)?.unwrap().value,
        Some(pinned(2, 1))
    );
    assert_eq!(e.latest::<PlainValue>(2)?.unwrap().value, Some(plain(2, 2)));
    assert_eq!(
        e.latest::<PlainValuePlacement>(2)?.unwrap().value,
        Some(plain_placement(2, 2, "alias"))
    );
    assert!(e.latest::<PlainValue>(1)?.unwrap().value.is_none());
    assert!(e.latest::<PlainValuePlacement>(1)?.unwrap().value.is_none());
    Ok(())
}

#[test]
fn moving_a_value_cannot_upgrade_a_historical_pin() -> Result<()> {
    let (_file, mut e) = setup(
        "move-old-pin",
        vec![
            plain(1, 1).into(),
            plain_placement(1, 1, "host").into(),
            pinned(1, 1).into(),
        ],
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
            Mutation::Create(plain_placement(0, 2, "host").into()),
            update(pinned(PLACEHOLDER, 1)),
            delete(EntityType::PlainValuePlacement, 1),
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
            plain_placement(1, 1, "host").into(),
            plain(2, 2).into(),
            plain_placement(2, 2, "host").into(),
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
        let mut placement = plain_placement(0, space, "host");
        placement.unredacted.directory_id = directory_id;
        request(
            PLAIN_VALUE_MOVE,
            vec![
                copy(1, plain(0, space)),
                Mutation::Create(placement.into()),
                delete(EntityType::PlainValuePlacement, 1),
                delete(EntityType::PlainValue, 1),
            ],
        )
    };
    assert!(matches!(
        e.submit(2, ADMIN, proposal(0, None)),
        Err(Error::Denied)
    ));
    assert!(matches!(
        e.submit(2, ADMIN, proposal(1, None)),
        Err(Error::Rule(Rule::MoveSameSpace))
    ));
    assert!(matches!(
        e.submit(2, ADMIN, proposal(2, None)),
        Err(Error::Law(
            &law::PLAIN_VALUE_PLACEMENT_PLAIN_VALUE_SIBLING_KEY
        ))
    ));
    assert!(matches!(
        e.submit(2, ADMIN, proposal(3, Some(1))),
        Err(Error::Law(&law::PLAIN_VALUE_PLACEMENT_DIRECTORY_IN_SPACE))
    ));
    let mut stale = proposal(3, None);
    stale.changes[3] = Mutation::Delete {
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
            purpose: None,
            ingress_hostname: None,
            sealed,
        })
    };
    let source = secret(1, 1, Some(ciphertext.clone()));
    let (_file, mut e) = setup(
        "move-locked",
        vec![
            source.clone().into(),
            secret_placement(1, Some(SpaceNumber(1)), "token").into(),
        ],
    )?;
    let proposal = |sealed| {
        request(
            SECRET_MOVE,
            vec![
                copy(1, secret(0, 2, sealed)),
                Mutation::Create(secret_placement(0, Some(SpaceNumber(2)), "token").into()),
                delete(EntityType::SecretPlacement, 1),
                delete(EntityType::Secret, 1),
            ],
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
    system.unredacted.purpose = Some(SystemSecretPurpose::Administrator);
    let to_the_cluster = request(
        SECRET_MOVE,
        vec![
            copy(1, system),
            Mutation::Create(secret_placement(0, None, "token").into()),
            delete(EntityType::SecretPlacement, 1),
            delete(EntityType::Secret, 1),
        ],
    );
    assert!(matches!(
        e.submit_secret_move(2, ADMIN, to_the_cluster, |_, _, _| panic!()),
        Err(Error::Denied)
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
        purpose: None,
        ingress_hostname: None,
        sealed: Some(crate::tests::content(Some(SpaceNumber(1)))),
    });
    let mut policy = domain_policy(1);
    policy.space_id = SpaceNumber(2);
    let (_file, mut e) = setup(
        "move-ingress",
        vec![
            stopped(2, 2).into(),
            secret.clone().into(),
            secret_placement(1, Some(SpaceNumber(1)), "cert").into(),
            policy.into(),
        ],
    )?;
    use crate::tests::certificate_ingress as ingress;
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
                Mutation::Create(secret_placement(0, Some(SpaceNumber(2)), "cert").into()),
                update(pin),
                delete(EntityType::SecretPlacement, 1),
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
