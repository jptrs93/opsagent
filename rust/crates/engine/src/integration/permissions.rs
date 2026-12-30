use super::*;
mod accounts;

fn allow() -> SpaceRuleEffect {
    SpaceRuleEffect::AuthzAllow(AuthzAllow {
        delegation_allowed: false,
    })
}

fn cluster_allow() -> ClusterRuleEffect {
    ClusterRuleEffect::AuthzAllow(AuthzAllow {
        delegation_allowed: false,
    })
}

pub(super) fn template_rule() -> ClusterRule {
    ClusterRule {
        effect: cluster_allow(),
        kind: ClusterRuleKind::AuthzClusterAccessRule(AuthzClusterAccessRule {
            permissions: vec![
                AuthzClusterAccessPermission::View,
                AuthzClusterAccessPermission::Manage,
            ],
        }),
    }
}

pub(super) fn cluster_grant(id: u64, user: u64, rules: Vec<ClusterRule>) -> ClusterGrant {
    ClusterGrant {
        id,
        name: None,
        disabled: false,
        builtin: ClusterGrantBuiltin::None,
        subjects: ClusterGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![user] }),
        terms: ClusterGrantTerms {
            grant: ClusterGrantTermsGrant::ClusterRules(ClusterRules { rules }),
        },
    }
}

pub(super) fn space_grant(id: u64, user: u64, rules: Vec<SpaceRule>) -> SpaceGrant {
    SpaceGrant {
        id,
        space_id: SpaceNumber(1),
        name: None,
        disabled: false,
        subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![user] }),
        terms: SpaceGrantTerms {
            grant: SpaceGrantTermsGrant::SpaceRules(SpaceRules { rules }),
        },
    }
}

pub(super) fn local_admin(id: u64, user: u64, space: u64) -> SpaceGrant {
    let mut rules = crate::builtin::space_admin().spec.rules;
    rules.push(SpaceRule {
        effect: allow(),
        kind: SpaceRuleKind::AuthzCustodyRule(AuthzCustodyRule {
            permissions: vec![AuthzCustodyPermission::Rotate],
        }),
    });
    SpaceGrant {
        space_id: SpaceNumber(space),
        ..space_grant(id, user, rules)
    }
}

pub(super) fn admin_grant(id: u64, user: u64) -> ClusterGrant {
    cluster_grant(id, user, crate::builtin::cluster_admin().spec.rules)
}

pub(super) fn rules_mut(grant: &mut ClusterGrant) -> &mut Vec<ClusterRule> {
    let ClusterGrantTermsGrant::ClusterRules(r) = &mut grant.terms.grant else {
        unreachable!()
    };
    &mut r.rules
}

fn all_users(excluding: Vec<u64>) -> ClusterGrantSubjects {
    ClusterGrantSubjects::AuthzAllUsers(AuthzAllUsers { excluding })
}

fn secret_grant(user: u64, permissions: Vec<AuthzSecretPermission>) -> SpaceGrant {
    space_grant(
        0,
        user,
        vec![SpaceRule {
            effect: allow(),
            kind: SpaceRuleKind::AuthzSecretRule(AuthzSecretRule { permissions }),
        }],
    )
}

fn use_source() -> SpaceRule {
    SpaceRule {
        effect: allow(),
        kind: SpaceRuleKind::AuthzSourceRule(AuthzSourceRule {
            permissions: vec![AuthzSourcePermission::Use],
            targets: None,
        }),
    }
}

fn alice(id: u64) -> Mutation {
    Mutation::Create(local_admin(id, 9, id).into())
}

fn named_binding(template_id: u64) -> SpaceTemplateBinding {
    SpaceTemplateBinding {
        template_id,
        deployments: None,
        service_accounts: None,
        sources: None,
    }
}

fn key(space: Option<u64>) -> datamodel::custody::Scope {
    space.map_or(datamodel::custody::Scope::Ingress, |s| {
        datamodel::custody::Scope::Space(SpaceNumber(s))
    })
}

const ALICE: Caller = Caller::UserSession(7);
const BOB: Caller = Caller::UserSession(8);

pub(super) fn bootstrap(e: &mut Engine) -> Result<()> {
    let mut initial = vec![admin_grant(1, 9).into()];
    for (id, session, name) in [(9, 7, "alice"), (10, 8, "bob")] {
        initial.push(
            User::from(LogicalUser {
                id,
                web_authn_id: vec![id as u8],
                status: UserStatus::Active,
                invite: None,
            })
            .into(),
        );
        initial.push(
            UserProfile::from(LogicalUserProfile {
                user_id: id,
                name: Some(NonEmptyString(name.into())),
                email: None,
            })
            .into(),
        );
        initial.push(
            UserSession::from(LogicalUserSession {
                user_key_id: None,
                id: session,
                user_id: id,
                session_id: NonEmptyString(name.into()),
                token_hash: Some(NonEmptyBytes(vec![id as u8])),
                requesting_address: "local".into(),
                user_agent: "client".into(),
                lifetime: 100,
                status: UserSessionStatus::Active,
            })
            .into(),
        );
    }
    e.write(0, |w| found_access(w, initial))?;
    e.commit(&mut Log::default())?;
    Ok(())
}

fn bob(changes: Vec<Mutation>) -> Operation {
    let mut request = op(changes);
    request.header.author = 10;
    request
}

pub(super) fn space_management_grant(user: u64) -> ClusterGrant {
    cluster_grant(
        0,
        user,
        vec![ClusterRule {
            effect: cluster_allow(),
            kind: ClusterRuleKind::AuthzSpaceRule(AuthzSpaceRule {
                permissions: vec![AuthzSpacePermission::Manage],
            }),
        }],
    )
}

fn update(v: impl Into<Entity>, version: u32) -> Mutation {
    Mutation::Update {
        entity: v.into(),
        version,
    }
}

#[test]
fn session_author_and_clock_are_verified_on_every_operation() -> Result<()> {
    let (_file, mut e) = File::create("auth-session");
    bootstrap(&mut e)?;
    let request = || op(vec![create("web")]);
    assert!(matches!(e.submit(1, BOB, request()), Err(Error::Denied)));
    let mut forged = request();
    forged.header.session = Some(EventHeaderSession::UserSessionId(7));
    assert!(matches!(e.submit(1, ALICE, forged), Err(Error::Denied)));
    assert!(matches!(
        e.submit(1, Caller::AgentSession(7), request()),
        Err(Error::Denied)
    ));
    e.submit(99, ALICE, request())?;
    assert!(matches!(
        e.submit(100, ALICE, op(vec![create("late")])),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn user_sessions_are_revoked_by_the_owner_through_revoke_session() -> Result<()> {
    let (_file, mut e) = File::create("auth-revoke-session");
    bootstrap(&mut e)?;
    let request = close_user_session(&e, 7)?;
    let mut legacy = close_user_session(&e, 7)?;
    legacy.header.operation_id = datamodel::operation_id::client::VIEWED_UPDATES;
    assert!(matches!(
        e.submit(1, ALICE, legacy),
        Err(Error::Form(crate::Form::OperationUnknown))
    ));
    let mut other = close_user_session(&e, 7)?;
    other.header.author = 10;
    assert!(e.submit(1, BOB, other).is_err());
    let mut missing = close_user_session(&e, 7)?;
    amend(&mut missing, 0, |change| {
        let Mutation::Update {
            entity: Entity::UserSession(s),
            ..
        } = change
        else {
            unreachable!()
        };
        s.redacted.token_hash = None;
    });
    assert!(e.submit(1, ALICE, missing).is_err());
    let mut extra = close_user_session(&e, 7)?;
    extra.changes.push(extra.changes[0].clone());
    assert!(e.submit(1, ALICE, extra).is_err());
    let mut stale = close_user_session(&e, 7)?;
    let Change::Update { version, .. } = &mut stale.changes[0] else {
        unreachable!()
    };
    *version += 1;
    assert!(e.submit(1, ALICE, stale).is_err());
    let mut no_nonce = close_user_session(&e, 7)?;
    no_nonce.header.nonce = None;
    assert!(e.submit(1, ALICE, no_nonce).is_err());
    e.submit(1, ALICE, request)?;
    let block = e.commit(&mut Log::default())?.unwrap();
    assert_eq!(
        block.writes[0].header.operation_id,
        datamodel::operation_id::client::REVOKE_SESSION
    );
    assert!(matches!(e.session_identity(ALICE, 2), Err(Error::Denied)));
    Ok(())
}

#[test]
fn user_session_lifetime_is_bounded_and_starts_at_acceptance() -> Result<()> {
    let (_file, mut e) = File::create("auth-lifetime");
    bootstrap(&mut e)?;
    let mut second = e.latest::<UserSession>(7)?.unwrap().value.unwrap();
    second.unredacted.id = 9;
    second.unredacted.session_id = NonEmptyString("second".into());
    second.redacted.token_hash = Some(NonEmptyBytes(vec![123]));
    for lifetime in [0, datamodel::authority::MAX_USER_SESSION_LIFETIME + 1] {
        second.unredacted.lifetime = lifetime;
        assert!(matches!(
            e.write(11, |w| fixture(
                w,
                vec![Mutation::Create(second.clone().into())]
            )),
            Err(Error::Law(&law::REPORTED_USER_SESSION_LIFETIME_BOUND))
        ));
    }
    second.unredacted.lifetime = 20;
    e.write(11, |w| fixture(w, vec![Mutation::Create(second.into())]))?;
    e.commit(&mut Log::default())?;
    let caller = Caller::UserSession(9);
    assert_eq!(e.session_identity(caller, 30)?.expires_at, 31);
    assert!(matches!(e.session_identity(caller, 31), Err(Error::Denied)));
    Ok(())
}

#[test]
fn grants_follow_the_operation_block_and_rebuilt_index() -> Result<()> {
    let (file, mut e) = File::create("auth-staging");
    bootstrap(&mut e)?;
    let attempt = || bob(vec![create("web")]);
    let give = || op(vec![Mutation::Create(space_management_grant(10).into())]);
    assert!(matches!(
        e.submit(
            1,
            BOB,
            bob(vec![
                Mutation::Create(admin_grant(0, 10).into()),
                create("web")
            ])
        ),
        Err(Error::Denied)
    ));
    e.submit(1, ALICE, give())?;
    e.submit(1, BOB, attempt())?;
    e.discard();
    assert!(matches!(e.submit(2, BOB, attempt()), Err(Error::Denied)));
    e.submit(2, ALICE, give())?;
    e.commit(&mut Log::default())?;
    e.close()?;
    let mut e = file.reopen();
    e.start_primary(1, 1, 3)?;
    e.submit(3, BOB, attempt().at(3))?;
    assert!(matches!(
        e.submit(
            3,
            BOB,
            bob(vec![Mutation::Create(space_management_grant(10).into())])
        ),
        Err(Error::Denied)
    ));
    let mut disabled = space_management_grant(10);
    disabled.id = 2;
    disabled.disabled = true;
    e.submit(3, ALICE, op(vec![update(disabled, 2)]).at(3))?;
    assert!(matches!(
        e.submit(3, BOB, bob(vec![create("late")])),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn admin_replacement_is_atomic_and_uses_the_previous_permissions() -> Result<()> {
    let (_file, mut e) = File::create("auth-last");
    bootstrap(&mut e)?;
    let remove = || Mutation::Delete {
        entity_type: EntityType::ClusterGrant,
        id: 1,
        version: 2,
    };
    assert!(matches!(
        e.submit(1, ALICE, op(vec![remove()])),
        Err(Error::Law(&law::ACCESS_ADMIN_REMAINS))
    ));
    e.submit(
        1,
        ALICE,
        op(vec![remove(), Mutation::Create(admin_grant(0, 10).into())]),
    )?;
    assert!(matches!(
        e.submit(1, ALICE, op(vec![create("web")])),
        Err(Error::Denied)
    ));
    e.submit(1, BOB, bob(vec![create("web")]))?;
    Ok(())
}

#[test]
fn broad_grants_exclude_named_users_and_denies_override_allows() -> Result<()> {
    let (_file, mut e) = File::create("auth-broad");
    bootstrap(&mut e)?;
    let mut broad = space_management_grant(10);
    broad.subjects = all_users(vec![10]);
    e.submit(1, ALICE, op(vec![Mutation::Create(broad.clone().into())]))?;
    assert!(matches!(
        e.submit(1, BOB, bob(vec![create("web")])),
        Err(Error::Denied)
    ));
    broad.id = 2;
    broad.subjects = all_users(vec![]);
    e.submit(1, ALICE, op(vec![update(broad, 2)]))?;
    e.submit(1, BOB, bob(vec![create("web")]))?;
    let mut deny = space_management_grant(10);
    rules_mut(&mut deny)[0].effect = ClusterRuleEffect::AuthzDeny(AuthzDeny {
        delegated_only: false,
    });
    e.submit(1, ALICE, op(vec![Mutation::Create(deny.into())]))?;
    assert!(matches!(
        e.submit(1, BOB, bob(vec![create("late")])),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn template_changes_revalidate_users_and_cannot_remove_the_last_admin() -> Result<()> {
    let (_file, mut e) = File::create("auth-template");
    bootstrap(&mut e)?;
    let mut template = ClusterGrantTemplate {
        id: 0,
        name: Identifier("delegate".into()),
        builtin: ClusterTemplateBuiltin::None,
        spec: ClusterRules {
            rules: vec![
                template_rule(),
                ClusterRule {
                    effect: cluster_allow(),
                    kind: ClusterRuleKind::AuthzSpaceRule(AuthzSpaceRule {
                        permissions: vec![AuthzSpacePermission::Manage],
                    }),
                },
            ],
        },
    };
    template.id = e.submit(
        1,
        ALICE,
        op(vec![Mutation::Create(template.clone().into())]),
    )?[0]
        .entity_id;
    let mut grant = admin_grant(1, 10);
    grant.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(template.id);
    e.submit(1, ALICE, op(vec![update(grant, 2)]))?;
    template.spec.rules.remove(0);
    assert!(matches!(
        e.submit(1, BOB, bob(vec![update(template, 2)])),
        Err(Error::Law(&law::ACCESS_ADMIN_REMAINS))
    ));
    e.submit(1, BOB, bob(vec![create("web")]))?;
    Ok(())
}

#[test]
fn delegation_requires_an_explicit_allow_and_honours_agent_only_denies() -> Result<()> {
    let (_file, mut e) = File::create("auth-delegate");
    bootstrap(&mut e)?;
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
    e.write(1, |w| fixture(w, vec![Mutation::Create(agent.into())]))?;
    let caller = Caller::AgentSession(7);
    let agent_create = |name| {
        let mut request = op(vec![create(name)]);
        request.header.author_kind = AuthorKind::Agent;
        request
    };
    assert!(matches!(
        e.submit(2, caller, agent_create("web")),
        Err(Error::Denied)
    ));
    let mut grant = space_management_grant(9);
    rules_mut(&mut grant)[0].effect = ClusterRuleEffect::AuthzAllow(AuthzAllow {
        delegation_allowed: true,
    });
    e.submit(2, ALICE, op(vec![Mutation::Create(grant.clone().into())]))?;
    e.submit(2, caller, agent_create("web"))?;
    rules_mut(&mut grant)[0].effect = ClusterRuleEffect::AuthzDeny(AuthzDeny {
        delegated_only: true,
    });
    e.submit(2, ALICE, op(vec![Mutation::Create(grant.into())]))?;
    assert!(matches!(
        e.submit(2, caller, agent_create("api")),
        Err(Error::Denied)
    ));
    e.submit(2, ALICE, op(vec![create("api")]))?;
    Ok(())
}

#[test]
fn instance_uses_its_pinned_service_account_and_never_inherits_user_grants() -> Result<()> {
    let (_file, mut e) = File::create("auth-instance");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(config().into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                Mutation::Create(crate::tests::source(&[1]).into()),
                Mutation::Create(
                    SpaceServiceAccount {
                        space_id: SpaceNumber(1),
                        id: 1,
                        name: Label("worker".into()),
                    }
                    .into(),
                ),
            ],
        )
    })?;
    let mut d = crate::tests::deployment(0, 1, 1);
    d.unredacted.spec.as_container_mut().service_account = Some(ServiceAccountRef::space(1));
    let mut all = secret_grant(9, vec![AuthzSecretPermission::Write]);
    all.subjects = SpaceGrantSubjects::AuthzAllUsers(AuthzAllUsers { excluding: vec![] });
    e.submit(
        1,
        ALICE,
        op(vec![
            Mutation::Create(d.into()),
            Mutation::Create(all.into()),
        ]),
    )?;
    let instance = InstanceSession::from(LogicalInstanceSession {
        signing_public_key: Some(
            ring::signature::KeyPair::public_key(
                &ring::signature::Ed25519KeyPair::from_seed_unchecked(&[19; 32]).unwrap(),
            )
            .as_ref()
            .try_into()
            .unwrap(),
        ),
        id: 0,
        instance_id: 2,
        node_id: 1,
        service_account: ServiceAccountRef::space(1),
        secret_hash: [1; 32],
    });
    let create_session = |account| {
        let mut request = op(vec![Mutation::Create(
            InstanceSession::from(LogicalInstanceSession {
                service_account: ServiceAccountRef::space(account),
                ..LogicalInstanceSession::try_from(instance.clone()).unwrap()
            })
            .into(),
        )]);
        request.header.operation_id = submission::CREATE_INSTANCE_SESSION;
        request.header.author_kind = AuthorKind::Node;
        request.header.author = 1;
        request.header.session = None;
        request
    };
    assert!(matches!(
        e.submit(1, Caller::Node(2), create_session(1)),
        Err(Error::Denied)
    ));
    assert!(matches!(
        e.submit(1, Caller::Node(1), create_session(2)),
        Err(Error::Denied)
    ));
    let receipt = e.submit(1, Caller::Node(1), create_session(1))?;
    assert_eq!(receipt[0].entity_id, 1);
    let caller = Caller::InstanceSession(1);
    let request = || {
        let mut request = op(vec![Mutation::Create(
            VaultDirectory::from(LogicalVaultDirectory {
                id: 0,
                space_id: SpaceNumber(1),
                parent_id: None,
                key: FileName("worker".into()),
            })
            .into(),
        )]);
        request.header.author_kind = AuthorKind::SpaceServiceAccount;
        request.header.author = 1;
        request.header.session = Some(EventHeaderSession::InstanceSessionId(1));
        request
    };
    assert!(matches!(e.submit(2, caller, request()), Err(Error::Denied)));
    let mut grant = secret_grant(9, vec![AuthzSecretPermission::Write]);
    grant.subjects = SpaceGrantSubjects::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
        service_accounts: vec![1],
    });
    let issued = e.submit(2, ALICE, op(vec![Mutation::Create(grant.into())]))?;
    e.write(2, |w| w.authorize(caller, &request()))?;
    // A grant alone cannot authorise an unsigned workload write.
    assert!(matches!(e.submit(2, caller, request()), Err(Error::Denied)));
    e.commit(&mut Log::default())?;
    let identity = e.session_identity(caller, 2)?;
    assert_eq!(identity.principal_id, 1);
    assert_eq!(identity.expires_at, 1 + 12 * 3_600_000);
    let mut placement = e.latest::<Instance>(2)?.unwrap().value.unwrap();
    placement.state = InstanceTarget::Terminate;
    e.write(3, |w| fixture(w, vec![w.put(placement.clone())?]))?;
    assert!(matches!(
        e.submit(3, Caller::Node(1), create_session(1)),
        Err(Error::Denied)
    ));
    e.commit(&mut Log::default())?;
    e.session_identity(caller, 4)?;
    let mut current = e.latest::<Deployment>(2)?.unwrap().value.unwrap();
    current.unredacted.spec.as_container_mut().service_account = None;
    e.write(4, |w| {
        fixture(
            w,
            vec![
                w.put(current)?,
                Mutation::Delete {
                    entity_type: EntityType::SpaceGrant,
                    id: issued[0].entity_id,
                    version: 2,
                },
            ],
        )
    })?;
    let retire = || Mutation::Delete {
        entity_type: EntityType::SpaceServiceAccount,
        id: 1,
        version: 2,
    };
    assert!(matches!(
        e.submit(4, ALICE, op(vec![retire()])),
        Err(Error::Referenced {
            series: SPACE_SERVICE_ACCOUNT,
            id: 1,
            by: (DEPLOYMENT, 2)
        })
    ));
    placement.state = InstanceTarget::Finalized;
    placement.ending = Some(InstanceEnding::Confirmed);
    e.write(5, |w| fixture(w, vec![w.put(placement)?]))?;
    e.commit(&mut Log::default())?;
    assert!(matches!(e.session_identity(caller, 6), Err(Error::Denied)));
    e.submit(6, ALICE, op(vec![retire()]))?;
    Ok(())
}

#[test]
fn secret_creation_is_authorized_before_the_sealer_runs() -> Result<()> {
    use AuthzSecretPermission::*;
    let (_file, mut e) = File::create("auth-secret");
    bootstrap(&mut e)?;
    e.write(1, fixture_vault)?;
    e.write(1, |w| fixture(w, vec![alice(1)]))?;
    e.submit(
        1,
        ALICE,
        op(vec![Mutation::Create(
            secret_grant(10, vec![View, Reveal, Delete]).into(),
        )]),
    )?;
    let request = || {
        let secret = Secret::from(LogicalSecret {
            id: 0,
            space_id: Some(SpaceNumber(1)),
            purpose: None,
            ingress_hostname: None,
            sealed: None,
        });
        let mut request = bob(vec![
            Mutation::Create(secret.into()),
            Mutation::Create(secret_placement(0, Some(SpaceNumber(1)), "key").into()),
        ]);
        request.header.operation_id = submission::SECRET_VALUE;
        request
    };
    let scope = datamodel::custody::Scope::Space(SpaceNumber(1));
    assert!(matches!(
        e.submit_protected(2, BOB, request(), scope, |_| unreachable!()),
        Err(Error::Denied)
    ));
    e.submit(
        2,
        ALICE,
        op(vec![Mutation::Create(secret_grant(10, vec![Write]).into())]),
    )?;
    e.submit_protected(2, BOB, request(), scope, |id| {
        assert_eq!(id, 1);
        Ok(crate::tests::content(Some(SpaceNumber(1))))
    })?;
    Ok(())
}

#[test]
fn approval_combines_cluster_and_independent_space_grants() -> Result<()> {
    let (_file, mut e) = File::create("auth-approval");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "dev").into()),
                Mutation::Create(space(2, "prod").into()),
                alice(1),
            ],
        )
    })?;
    let link = || Mutation::Create(invites::user_link().into());
    assert!(matches!(
        e.submit(1, BOB, bob(vec![link()])),
        Err(Error::Denied)
    ));
    e.submit(1, ALICE, op(vec![link()]))?;
    let id = e.submit_fixture(2, invites::accept("Lee"), |_, _| Ok(()))?[0].entity_id;
    let decision = || {
        let mut user = invites::invited();
        user.unredacted.id = id;
        user.unredacted.status = UserStatus::Active;
        let read = |space| {
            Mutation::Create(
                SpaceGrant {
                    space_id: SpaceNumber(space),
                    ..secret_grant(id, vec![AuthzSecretPermission::View])
                }
                .into(),
            )
        };
        vec![
            update(user, 2),
            Mutation::Create(space_management_grant(id).into()),
            read(1),
            read(2),
        ]
    };
    let mut unauthorized = bob(decision());
    unauthorized.header.operation_id = submission::USER_APPROVAL;
    assert!(matches!(e.submit(3, BOB, unauthorized), Err(Error::Denied)));
    let approve = || {
        let mut request = op(decision());
        request.header.operation_id = submission::USER_APPROVAL;
        request
    };
    assert!(matches!(e.submit(3, ALICE, approve()), Err(Error::Denied)));
    e.write(3, |w| fixture(w, vec![alice(2)]))?;
    let accepted = e.submit(3, ALICE, approve())?;
    let block = e.commit(&mut Log::default())?.unwrap();
    let events = block.writes;
    let approval = events.last().unwrap();
    assert_eq!(approval.header.author, 9);
    assert_eq!(approval.mutations.len(), 4);
    for (space, grant) in [1, 2].into_iter().zip(&accepted[2..]) {
        let local = e
            .latest::<SpaceGrant>(grant.entity_id)?
            .unwrap()
            .value
            .unwrap();
        assert_eq!(local.space_id, SpaceNumber(space));
        assert_eq!(
            local.subjects,
            SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![id] })
        );
    }
    assert_eq!(
        e.latest::<User>(id)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .status,
        UserStatus::Active
    );
    let grant = e
        .latest::<ClusterGrant>(accepted[1].entity_id)?
        .unwrap()
        .value
        .unwrap();
    assert_eq!(
        grant.subjects,
        ClusterGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![id] })
    );
    Ok(())
}

#[test]
fn a_source_cannot_use_the_workload_private_key_as_a_credential() -> Result<()> {
    let (_file, mut e) = File::create("source-workload");
    bootstrap(&mut e)?;
    found_unopened(&mut e, 1)?;
    e.commit(&mut Log::default())?;
    let (secret_id, _) = e.cluster_secret(crate::cluster::Slot::WorkloadCaKey)?;
    let mut source = crate::tests::source(&[]);
    source.credential = Some(SecretRef {
        secret_id,
        version: PositiveU32(1),
    });
    assert!(matches!(
        e.write(2, |w| fixture(w, vec![Mutation::Create(source.into())])),
        Err(Error::Law(&law::SOURCE_CREDENTIAL_SCOPE))
    ));
    Ok(())
}

#[test]
fn discovery_checks_space_origin_availability_and_the_exact_credential_pin() -> Result<()> {
    use datamodel::protocols::{Repository, SourceCheck, SourceCheckSource};
    let (_file, mut e) = File::create("source-discovery");
    bootstrap(&mut e)?;
    let origin = "https://github.com/team/web";
    let mut source = crate::tests::source(&[1]);
    source.origin = SourceOrigin::SourceRepository(SourceRepository {
        repo: NonEmptyString(origin.into()),
    });
    source.credential = Some(SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    });
    let secret = LogicalSecret {
        id: 1,
        space_id: None,
        purpose: Some(SystemSecretPurpose::SourceCredential),
        ingress_hostname: None,
        sealed: Some(crate::tests::content(None)),
    };
    e.write(1, |w| {
        fixture_vault(w)?;
        fixture(
            w,
            vec![
                alice(1),
                Mutation::Create(Secret::from(secret.clone()).into()),
                Mutation::Create(secret_placement(1, None, "source.web").into()),
                Mutation::Create(source.clone().into()),
            ],
        )
    })?;
    let check = SourceCheck {
        space_id: SpaceNumber(1),
        definition: SourceRef {
            source_id: 1,
            version: PositiveU32(1),
        },
        source: SourceCheckSource::Repository(Repository {
            url: origin.into(),
            branch: None,
            commit: None,
            flake_path: None,
            list_branches: true,
            list_commits: false,
        }),
    };
    assert!(matches!(
        e.authorize_repository(ALICE, 1, &check),
        Err(Error::Denied)
    ));
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.authorize_repository(ALICE, 2, &check)?,
        Some((1, crate::tests::content(None)))
    );
    assert!(matches!(
        e.authorize_repository(BOB, 2, &check),
        Err(Error::Denied)
    ));
    let mut wrong = check.clone();
    let SourceCheckSource::Repository(ref mut r) = wrong.source else {
        unreachable!()
    };
    r.url.push_str("-other");
    assert!(matches!(
        e.authorize_repository(ALICE, 2, &wrong),
        Err(Error::Denied)
    ));
    wrong = check.clone();
    wrong.space_id = SpaceNumber(2);
    assert!(matches!(
        e.authorize_repository(ALICE, 2, &wrong),
        Err(Error::Denied)
    ));
    let mut rotated = secret;
    rotated.sealed.as_mut().unwrap().encrypted_value = NonEmptyBytes(vec![10]);
    e.write(2, |w| fixture(w, vec![w.put(Secret::from(rotated))?]))?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.authorize_repository(ALICE, 3, &check)?,
        Some((1, crate::tests::content(None)))
    );
    source.available_to.clear();
    e.write(3, |w| fixture(w, vec![w.put(source)?]))?;
    e.commit(&mut Log::default())?;
    assert!(matches!(
        e.authorize_repository(ALICE, 4, &check),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn deployment_discovery_authorizes_and_resolves_the_saved_source() -> Result<()> {
    let (_file, mut e) = File::create("auth-discovery");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(config().into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                Mutation::Create(crate::tests::source(&[1]).into()),
            ],
        )
    })?;
    let deployment = crate::tests::deployment(0, 1, 1);
    let id = e.submit(1, ALICE, op(vec![Mutation::Create(deployment.into())]))?[0].entity_id;
    e.commit(&mut Log::default())?;
    assert!(
        matches!(e.deployment_source(ALICE,2,id)?.0,ContainerSource::RemoteImage(i) if i.image.0=="nginx")
    );
    assert!(matches!(
        e.deployment_source(BOB, 2, id),
        Err(Error::Denied)
    ));
    Ok(())
}

// Seed the state reached by a separate credential operation. A normal
// user write requires a proof as soon as the owner has a permanent key.
fn account_fixture(e: &mut Engine, at: i64, changes: Vec<Mutation>) -> Result<()> {
    e.write(at, |w| {
        let mut h = w.leader_header(submission::ENTITY_WRITES);
        h.nonce = Some(datamodel::protocols::ProposedWrite::fresh_nonce());
        let delta = w.prepare_changes(changes)?;
        w.apply(h, None, delta)?;
        Ok(())
    })
}

fn permanent(id: u64, material: UserKeyMaterial) -> Mutation {
    Mutation::Create(
        UserKey {
            id,
            user_id: 9,
            status: UserKeyStatus::Active,
            label: "test".into(),
            material,
        }
        .into(),
    )
}

fn external(id: u64) -> Mutation {
    permanent(
        id,
        UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
            public_key: [id as u8; 32],
        }),
    )
}

#[test]
fn only_the_credential_revocation_changes_cluster_authorisation() -> Result<()> {
    let (file, mut e) = File::create("auth-inputs");
    bootstrap(&mut e)?;
    let mut workload = crate::tests::deployment(2, 1, 1);
    let mut log = Log::default();
    account_fixture(
        &mut e,
        1,
        vec![
            external(1),
            external(2),
            Mutation::Create(space(1, "prod").into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
            Mutation::Create(workload.clone().into()),
        ],
    )?;
    e.commit(&mut log)?;
    let cluster = e.authorisation_head(0);
    let space = e.authorisation_head(1);
    let mut profile = e.latest::<UserProfile>(9)?.unwrap().value.unwrap();
    profile.redacted.name = Some(NonEmptyString("renamed".into()));
    let mut worker = e.latest::<Node>(1)?.unwrap().value.unwrap();
    worker.unredacted.reported.architecture = Some(CpuArchitecture::Arm64);
    let mut key = e.latest::<UserKey>(1)?.unwrap().value.unwrap();
    key.status = UserKeyStatus::Revoked;
    workload.unredacted.scheduling.running = false;
    for change in [update(profile, 2), update(worker, 2), update(workload, 2)] {
        account_fixture(&mut e, 2, vec![change])?;
    }
    e.commit(&mut log)?;
    assert_eq!(e.authorisation_head(0), cluster);
    account_fixture(&mut e, 3, vec![update(key, 2)])?;
    e.commit(&mut log)?;
    let after = e.authorisation_head(0);
    assert_eq!(after.seq, cluster.seq + 1);
    assert_ne!(after.state, cluster.state);
    assert_eq!(e.authorisation_head(1), space);
    e.close()?;
    let reopened = file.reopen();
    assert_eq!(reopened.authorisation_head(0), after);
    assert_eq!(reopened.authorisation_head(1), space);
    Ok(())
}

#[test]
fn a_native_login_rechecks_the_owner_and_revision_after_rename() -> Result<()> {
    let (_file, mut e) = File::create("auth-revision");
    bootstrap(&mut e)?;
    account_fixture(&mut e, 1, vec![external(1)])?;
    e.commit(&mut Log::default())?;
    let record = e.key_record("alice", &[1; 32])?;
    let key = record.key;
    assert!(matches!(e.key_record("bob", &[1; 32]), Err(Error::Denied)));
    assert!(matches!(
        e.key_record("alice", &[2; 32]),
        Err(Error::Denied)
    ));
    let mut current = e.latest::<UserProfile>(9)?.unwrap().value.unwrap();
    current.redacted.name = Some(NonEmptyString("renamed".into()));
    assert!(matches!(
        e.submit(2, BOB, bob(vec![update(current.clone(), 2)])),
        Err(Error::Denied)
    ));
    let mut retired = op(vec![update(current.clone(), 2)]);
    retired.header.operation_id = datamodel::operation_id::client::VIEWED_UPDATES;
    assert!(e.submit(2, ALICE, retired).is_err());
    account_fixture(&mut e, 2, vec![update(current, 2)])?;
    assert!(matches!(
        e.issue_session(2, record.revision, "stale".into(), [0; 32], key.id),
        Err(Error::Denied)
    ));
    e.commit(&mut Log::default())?;
    assert!(
        !e.indexes()
            .laws
            .access
            .user_sessions
            .contains_key(&NonEmptyString("stale".into()))
    );
    assert!(matches!(
        e.key_record("alice", &[1; 32]),
        Err(Error::Denied)
    ));
    let fresh = e.key_record("renamed", &[1; 32])?;
    assert_eq!(fresh.key, key);
    e.issue_session(3, fresh.revision, "after-rename".into(), [2; 32], key.id)?;
    let block = e.commit(&mut Log::default())?.unwrap();
    assert_eq!(
        block.writes[0].header.operation_id,
        datamodel::operation_id::client::KEY_LOGIN
    );
    Ok(())
}

#[test]
fn native_and_passkey_logins_cannot_substitute_one_another() -> Result<()> {
    let (_file, mut e) = File::create("auth-key-kinds");
    bootstrap(&mut e)?;
    let native = [4; 65];
    let mut web = [5; 65];
    web[0] = 4;
    let p256 = permanent(
        1,
        UserKeyMaterial::P256SigningKey(P256SigningKey { public_key: native }),
    );
    let passkey = permanent(
        2,
        UserKeyMaterial::WebAuthnKey(WebAuthnKey {
            credential_id: NonEmptyBytes(vec![20]),
            public_key: NonEmptyBytes(web.to_vec()),
        }),
    );
    account_fixture(&mut e, 1, vec![p256, passkey])?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.key_record("alice", &native)?.key.id, 1);
    assert_eq!(e.passkey_record(vec![20])?.key.id, 2);
    assert!(matches!(e.key_record("alice", &web), Err(Error::Denied)));
    assert!(matches!(
        e.passkey_record(native.to_vec()),
        Err(Error::Denied)
    ));
    let bob = crate::account::Revision {
        user: 10,
        version: 1,
        profile_version: 1,
    };
    assert!(matches!(
        e.issue_session(2, bob, "bob-key".into(), [2; 32], 1),
        Err(Error::Denied)
    ));
    Ok(())
}

fn revoke_passkey(engine: &mut Engine, credential: u8) -> Result<()> {
    let mut key = engine.passkey_record(vec![credential])?.key;
    key.status = UserKeyStatus::Revoked;
    let mut request = op(vec![update(key, 2)]);
    request.header.operation_id = submission::REVOKE_USER_KEY;
    engine.write(7, |w| {
        w.revoke(request, |w, request| w.authorize(ALICE, request))?;
        Ok(())
    })
}

#[test]
fn a_passkey_is_a_user_key_from_registration_to_removal() -> Result<()> {
    let (_file, mut e) = File::create("auth-passkey-user-key");
    bootstrap(&mut e)?;
    let mut log = Log::default();
    let passkey = permanent(
        1,
        UserKeyMaterial::WebAuthnKey(WebAuthnKey {
            credential_id: NonEmptyBytes(vec![20]),
            public_key: NonEmptyBytes([vec![4], vec![20; 64]].concat()),
        }),
    );
    account_fixture(&mut e, 2, vec![passkey])?;
    e.commit(&mut log)?;
    let account = e.account(ALICE, 3)?;
    let [held] = account.passkeys.as_slice() else {
        panic!("one passkey")
    };
    assert_eq!((held.id.as_slice(), held.created_at), (&[20][..], 2));
    assert_eq!(held.last_used_at, None);

    let record = e.passkey_record(vec![20])?;
    let stored = record.key;
    assert_eq!((stored.user_id, stored.status), (9, UserKeyStatus::Active));
    let Caller::UserSession(session) = e
        .issue_session(5, record.revision, "passkey".into(), [1; 32], stored.id)?
        .caller
    else {
        panic!("a user session")
    };
    e.commit(&mut log)?;
    let row = e.latest::<UserSession>(session)?.unwrap().value.unwrap();
    assert_eq!(row.unredacted.user_key_id, Some(stored.id));
    assert_eq!(e.account(ALICE, 6)?.passkeys[0].last_used_at, Some(5));

    assert!(matches!(
        revoke_passkey(&mut e, 20),
        Err(Error::Law(&crate::law::USER_KEY_RETAIN_SIGNING_KEY))
    ));
    account_fixture(&mut e, 7, vec![external(2)])?;
    // A staged credential can support revocation in the same block.
    // Login still sees exactly the previous committed set.
    assert!(e.key_record("alice", &[2; 32]).is_err());
    assert_eq!(e.account(ALICE, 7)?.passkeys.len(), 1);
    revoke_passkey(&mut e, 20)?;
    e.commit(&mut log)?;
    assert!(e.account(ALICE, 7)?.passkeys.is_empty());
    let revoked = e.latest::<UserKey>(stored.id)?.unwrap().value.unwrap();
    assert_eq!(revoked.status, UserKeyStatus::Revoked);
    assert!(matches!(e.passkey_record(vec![20]), Err(Error::Denied)));
    assert!(matches!(
        e.issue_session(8, record.revision, "late".into(), [2; 32], stored.id),
        Err(Error::Denied)
    ));

    assert_eq!(e.key_record("alice", &[2; 32])?.key.id, 2);
    Ok(())
}

#[test]
fn deployment_history_and_deleted_pages_observe_committed_scope() -> Result<()> {
    use DeploymentChange::{Status, Version};
    let (file, mut e) = File::create("deployment-history");
    bootstrap(&mut e)?;
    let grant = local_admin(3, 10, 1);
    let mut deployment = crate::tests::deployment(2, 1, 1);
    let mut instance = Instance {
        id: 2,
        node_id: 1,
        instance_ordinal: 0,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id: 2,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    let mut other = crate::tests::deployment(3, 2, 1);
    other.unredacted.scheduling.running = false;
    let mut log = Log::default();
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(space(2, "other").into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                alice(2),
                Mutation::Create(crate::tests::source(&[1, 2]).into()),
                Mutation::Create(grant.into()),
                Mutation::Create(deployment.clone().into()),
                Mutation::Create(other.into()),
                Mutation::Create(instance.clone().into()),
            ],
        )
    })?;
    e.commit(&mut log)?;
    assert!(matches!(
        e.deployment_history(BOB, 2, 3),
        Err(Error::Denied)
    ));
    assert!(matches!(
        e.deployment_history(BOB, 2, 999),
        Err(Error::Denied)
    ));
    let status = |updated_at| {
        InstanceStatus::from(datamodel::entities::reported::LogicalInstanceStatus {
            instance_id: 2,
            updated_at,
            preparer: None,
            runner: None,
        })
    };
    // The node clock goes backwards. Both reports are in the same write.
    e.submit(
        2,
        Caller::Node(1),
        scheduler::report(
            submission::INSTANCE_STATUSES,
            vec![Mutation::Create(status(99).into()), update(status(10), 2)],
        ),
    )?;
    deployment.unredacted.scheduling.running = false;
    instance.state = InstanceTarget::Finalized;
    instance.ending = Some(InstanceEnding::Confirmed);
    e.write(2, |w| {
        fixture(
            w,
            vec![update(deployment.clone(), 2), update(instance.clone(), 2)],
        )
    })?;
    assert_eq!(e.deployment_history(BOB, 2, 2)?.entries.len(), 1);
    e.commit(&mut log)?;
    let history = e.deployment_history(BOB, 3, 2)?;
    assert_eq!(history.instances, [instance]);
    assert!(
        matches!(history.entries.as_slice(), [Version(v2), Status(new), Status(old), Version(v1)]
        if v2.value == deployment && new.value.unredacted.updated_at == 10 && old.value.unredacted.updated_at == 99
        && new.metadata.authorship.version.0 == 2 && old.metadata.authorship.version.0 == 1
        && v1.metadata.authorship.version.0 == 1)
    );
    for (id, version) in [(2, 3), (3, 2)] {
        e.submit(
            3,
            ALICE,
            op(vec![Mutation::Delete {
                entity_type: EntityType::Deployment,
                id,
                version,
            }]),
        )?;
    }
    let all = DeletedFilter::default();
    assert_eq!(e.recently_deleted(ALICE, 3, all)?.total, 0);
    e.commit(&mut log)?;
    e.close()?;
    let e = file.reopen();
    assert_eq!(e.deployment_history(BOB, 4, 2)?, history);
    assert!(matches!(
        e.deployment_history(BOB, 4, 3),
        Err(Error::Denied)
    ));
    let visible = e.recently_deleted(BOB, 4, all)?;
    assert_eq!(visible.total, 1);
    assert_eq!(visible.items[0].last.value, deployment);
    assert_eq!(visible.items[0].deleted.authorship.version.0, 3);
    let page = e.recently_deleted(ALICE, 4, DeletedFilter { limit: 1, ..all })?;
    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].last.value.unredacted.id, 3);
    let page = e.recently_deleted(ALICE, 4, DeletedFilter { offset: 1, ..all })?;
    assert_eq!(page.items, visible.items);
    assert_eq!(
        e.recently_deleted(
            ALICE,
            4,
            DeletedFilter {
                space_id: Some(1),
                ..all
            }
        )?,
        visible
    );
    assert_eq!(
        e.recently_deleted(
            BOB,
            4,
            DeletedFilter {
                space_id: Some(2),
                ..all
            }
        )?
        .total,
        0
    );
    assert!(
        e.recently_deleted(
            BOB,
            4,
            DeletedFilter {
                offset: u32::MAX,
                ..all
            }
        )?
        .items
        .is_empty()
    );
    assert!(matches!(
        e.recently_deleted(ALICE, 100, all),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn repeated_store_resets_share_a_repository_and_replay_as_distinct_writes() -> Result<()> {
    let (file, mut e) = File::create("reset-store");
    bootstrap(&mut e)?;
    e.sync()?;
    assert!(matches!(
        e.reset_nix_store(1, BOB, "repo"),
        Err(Error::Denied)
    ));
    assert!(matches!(
        e.reset_nix_store(1, ALICE, "  "),
        Err(Error::Law(&law::NON_EMPTY_STRING_NOT_EMPTY))
    ));
    assert!(matches!(
        e.reset_nix_store(1, ALICE, &"x".repeat(513)),
        Err(Error::Law(&law::NIX_STORE_GENERATION_REPO_MAX_LENGTH))
    ));
    assert!(!e.has_pending_writes());
    for (repo, id, version) in [(" repo ", 1, 1), ("other", 2, 1), ("repo", 1, 2)] {
        let m = &e.reset_nix_store(1, ALICE, repo)?[0];
        assert_eq!(
            (m.entity_type, m.entity_id, m.version),
            (NIX_STORE_GENERATION, id, version)
        );
    }
    assert!(e.latest::<NixStoreGeneration>(1)?.is_none());
    let block = e.commit(&mut Log::default())?.unwrap();
    let events = &block.writes;
    assert_eq!(events.len(), 3);
    for event in events {
        assert_eq!(
            event.header.operation_id,
            datamodel::operation_id::client::RESET_NIX_STORE
        );
        assert_eq!(event.header.author, 9);
        assert_eq!(event.header.session, None);
    }
    drop(e);
    let mut e = file.reopen();
    e.replay(&block)?;
    assert_eq!(e.indexes().laws.names.resets["repo"], 1);
    assert_eq!(e.history::<NixStoreGeneration>(1)?.len(), 2);
    e.start_primary(1, 1, 2)?;
    let third = &e.reset_nix_store(2, ALICE, "repo")?[0];
    assert_eq!((third.entity_id, third.version), (1, 3));
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<NixStoreGeneration>(1)?
            .unwrap()
            .metadata
            .acceptance
            .time,
        2
    );
    Ok(())
}

#[test]
fn deleted_pages_rebuild_after_creation_and_deletion_in_one_block() -> Result<()> {
    let (file, mut e) = File::create("deleted-page");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                Mutation::Create(crate::tests::source(&[1]).into()),
            ],
        )
    })?;
    let mut deletes = Vec::new();
    for n in 0..26 {
        let mut deployment = crate::tests::deployment(0, 1, 1);
        deployment.unredacted.name = DeploymentName(format!("app-{n}"));
        deployment.unredacted.scheduling.running = false;
        let id = e.submit(1, ALICE, op(vec![Mutation::Create(deployment.into())]))?[0].entity_id;
        deletes.push(Mutation::Delete {
            entity_type: EntityType::Deployment,
            id,
            version: 2,
        });
    }
    deletes.reverse();
    e.submit(1, ALICE, op(deletes))?;
    e.commit(&mut Log::default())?;
    let filter = DeletedFilter::default();
    let page = e.recently_deleted(ALICE, 2, filter)?;
    assert_eq!(page.total, 26);
    assert_eq!(page.items.len(), 25);
    assert_eq!(page.items[0].last.value.unredacted.id, 2);
    assert_eq!(page.items[24].last.value.unredacted.id, 26);
    e.close()?;
    let e = file.reopen();
    assert_eq!(
        e.recently_deleted(
            ALICE,
            2,
            DeletedFilter {
                limit: 201,
                ..filter
            }
        )?,
        page
    );
    let end = e.recently_deleted(
        ALICE,
        2,
        DeletedFilter {
            offset: 25,
            ..filter
        },
    )?;
    assert_eq!(end.items.len(), 1);
    assert_eq!(end.items[0].last.value.unredacted.id, 27);
    Ok(())
}

#[test]
fn member_inputs_follow_running_pins_while_reports_keep_their_history() -> Result<()> {
    use crate::{observability::WorkloadFilter, resources::InputRefs};
    let (_file, mut e) = File::create("member-inputs");
    bootstrap(&mut e)?;
    let secret = SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    };
    let plain = PlainValueRef {
        plain_value_id: 1,
        version: PositiveU32(1),
    };
    let asset = AssetRef {
        asset_id: 1,
        version: PositiveU32(1),
    };
    let mut d = crate::tests::deployment(2, 1, 1);
    d.unredacted.dependencies.assets.push(asset.clone());
    d.unredacted.dependencies.secrets.push(secret.clone());
    d.unredacted.dependencies.plain_values.push(plain.clone());
    let c = d.redacted.spec.as_container_mut();
    c.container.runtime.env_vars = std::collections::BTreeMap::from([
        (
            EnvKey("TOKEN".into()),
            ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 }),
        ),
        (
            EnvKey("NAME".into()),
            ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
                plain_value_index: 0,
            }),
        ),
        (
            EnvKey("FILE".into()),
            ContainerRuntimeEnvVars::AssetEnv(AssetEnv { asset_index: 0 }),
        ),
    ]);
    let mut source = crate::tests::source(&[1]);
    source.credential = Some(SecretRef {
        secret_id: 2,
        version: PositiveU32(1),
    });
    let mut i = Instance {
        id: 2,
        node_id: 1,
        instance_ordinal: 2,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id: 2,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    let sealed = crate::tests::content(Some(SpaceNumber(1)));
    let s = Secret::from(LogicalSecret {
        id: 1,
        space_id: Some(SpaceNumber(1)),
        purpose: None,
        ingress_hostname: None,
        sealed: Some(sealed.clone()),
    });
    let github = crate::tests::content(None);
    let token = Secret::from(LogicalSecret {
        id: 2,
        space_id: None,
        purpose: Some(SystemSecretPurpose::SourceCredential),
        sealed: Some(github.clone()),
        ..LogicalSecret::try_from(s.clone()).unwrap()
    });
    let value = PlainValue::from(LogicalPlainValue {
        id: 1,
        space_id: SpaceNumber(1),
        value: "v1".into(),
    });
    let file = Asset {
        id: 1,
        space_id: SpaceNumber(1),
        content_id: 1,
    };
    e.write(1, |w| {
        fixture_vault(w)?;
        fixture(
            w,
            vec![
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(s.into()),
                Mutation::Create(secret_placement(1, Some(SpaceNumber(1)), "token").into()),
                Mutation::Create(token.into()),
                Mutation::Create(secret_placement(2, None, "source.web").into()),
                Mutation::Create(value.clone().into()),
                Mutation::Create(plain_placement(1, 1, "name").into()),
                Mutation::Create(
                    AssetContent::from(LogicalAssetContent {
                        id: 1,
                        storage_key: NonEmptyString("a".repeat(64)),
                        sha256: [3; 32],
                        size_bytes: 1,
                        archive: None,
                        state: AssetContentState::Unclaimed(Unclaimed {
                            session_kind: UploadSessionKind::User,
                            session_id: 7,
                            expires_at: 10,
                        }),
                    })
                    .into(),
                ),
                Mutation::Create(file.into()),
                Mutation::Create(asset_placement(1, 1, "file").into()),
                Mutation::Create(config().into()),
                alice(1),
                Mutation::Create(source.clone().into()),
                Mutation::Create(d.into()),
                Mutation::Create(i.clone().into()),
                scheduler::status(2, 1, RunningStatus::Running),
            ],
        )
    })?;
    i.state = InstanceTarget::RunDraining;
    e.write(2, |w| {
        let claim = w.claim_asset(1, Caller::UserSession(7))?;
        fixture(
            w,
            vec![
                claim,
                w.put(i.clone())?,
                w.put(PlainValue::from(LogicalPlainValue {
                    value: "v2".into(),
                    ..LogicalPlainValue::try_from(value).unwrap()
                }))?,
                w.put(crate::tests::deployment(2, 1, 1))?,
                scheduler::status(2, 2, RunningStatus::Crashed),
            ],
        )
    })?;
    e.commit(&mut Log::default())?;
    let batch = InputRefs {
        secrets: vec![secret.clone()],
        plain_values: vec![plain.clone()],
    };
    let inputs = e.node_inputs(1, batch.clone())?;
    assert_eq!(inputs.secrets, [(secret, sealed.clone())]);
    assert_eq!(inputs.plain_values, [(plain, "v1".into())]);
    use datamodel::protocols::{ReleaseContext, ReleasePurpose, Requester};
    let mut context = ReleaseContext {
        cluster: e.verified().cluster_id,
        control_head: e.verified().control_head,
        observed_block: 1,
        requester: Requester::Node,
        requester_id: 1,
        expires_at: 30_000,
        instance_id: Some(2),
        purpose: ReleasePurpose::SourceFetch,
        reference: source.credential.clone().unwrap(),
    };
    assert_eq!(e.source_credential(1, &context)?, github);
    context.requester_id = 2;
    assert!(matches!(
        e.source_credential(1, &context),
        Err(Error::Denied)
    ));
    context.requester_id = 1;
    context.purpose = ReleasePurpose::RuntimeInput;
    assert!(matches!(
        e.source_credential(1, &context),
        Err(Error::Denied)
    ));
    context.purpose = ReleasePurpose::SourceFetch;
    context.reference.version = PositiveU32(2);
    assert!(matches!(
        e.source_credential(1, &context),
        Err(Error::Denied)
    ));
    context.reference.version = PositiveU32(1);
    context.instance_id = Some(99);
    assert!(matches!(
        e.source_credential(1, &context),
        Err(Error::Denied)
    ));
    context.instance_id = Some(2);
    source.available_to.clear();
    e.write(3, |w| fixture(w, vec![w.put(source.clone())?]))?;
    e.commit(&mut Log::default())?;
    assert!(matches!(
        e.source_credential(1, &context),
        Err(Error::Denied)
    ));
    source.available_to.push(SpaceNumber(1));
    e.write(3, |w| fixture(w, vec![w.put(source)?]))?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.source_credential(1, &context)?, github);

    let pinned = e.node_asset(1, asset.clone())?;
    assert_eq!(e.asset_content(pinned)?.0.unredacted.sha256, [3; 32]);
    let mut wrong = batch.clone();
    wrong.plain_values[0].version = PositiveU32(2);
    assert!(matches!(e.node_inputs(1, wrong), Err(Error::Denied)));
    assert!(matches!(
        e.node_inputs(2, batch.clone()),
        Err(Error::Denied)
    ));
    i.state = InstanceTarget::Terminate;
    e.write(3, |w| fixture(w, vec![w.put(i)?]))?;
    e.commit(&mut Log::default())?;
    assert!(matches!(e.node_inputs(1, batch), Err(Error::Denied)));
    assert!(matches!(e.node_asset(1, asset), Err(Error::Denied)));
    assert!(matches!(
        e.source_credential(1, &context),
        Err(Error::Denied)
    ));
    let report = e.run_report(ALICE, 3, 2, 1)?;
    assert_eq!(report.deployment.version, PositiveU32(1));
    assert_eq!((report.started_at, report.stopped_at), (1, Some(2)));
    assert_eq!(report.status, RunningStatus::Crashed);
    assert!(matches!(e.run_report(BOB, 3, 2, 1), Err(Error::Denied)));
    let p = e.permissions(ALICE, 3)?;
    let mut scope = WorkloadFilter {
        deployment_id: Some(2),
        instance_id: Some(2),
        ..Default::default()
    };
    assert_eq!(e.workload_nodes(&p, scope, false)?, [1]);
    scope.version = Some(2);
    assert!(matches!(
        e.workload_nodes(&p, scope, false),
        Err(Error::Denied)
    ));
    Ok(())
}

pub(super) fn deployment_rule(
    permissions: Vec<AuthzDeploymentPermission>,
    deployments: Option<Vec<u64>>,
) -> SpaceRule {
    SpaceRule {
        effect: allow(),
        kind: SpaceRuleKind::AuthzDeploymentRule(AuthzDeploymentRule {
            permissions,
            targets: deployments.map(|values| AuthzDeploymentValues { values }),
        }),
    }
}

#[test]
fn an_invite_holds_nothing_that_its_suggested_grants_name() -> Result<()> {
    use AuthzDeploymentPermission::*;
    let (_file, mut e) = File::create("auth-invite-suggestions");
    bootstrap(&mut e)?;
    let mut web = crate::tests::deployment(2, 1, 1);
    web.unredacted.scheduling.running = false;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                Mutation::Create(crate::tests::source(&[1]).into()),
                Mutation::Create(web.into()),
            ],
        )
    })?;
    let suggesting = |deployment| {
        let mut invite = super::invites::user_link();
        invite.unredacted.grants = vec![SuggestedGrant {
            suggestion: SuggestedGrantSuggestion::SuggestedSpaceGrant(SuggestedSpaceGrant {
                space_id: SpaceNumber(1),
                terms: SpaceGrantTerms {
                    grant: SpaceGrantTermsGrant::SpaceRules(SpaceRules {
                        rules: vec![deployment_rule(vec![View], Some(vec![deployment]))],
                    }),
                },
            }),
        }];
        invite
    };
    assert!(
        e.submit(1, ALICE, op(vec![Mutation::Create(suggesting(3).into())]))
            .is_err()
    );
    e.submit(1, ALICE, op(vec![Mutation::Create(suggesting(2).into())]))?;
    e.submit(
        1,
        ALICE,
        op(vec![Mutation::Delete {
            entity_type: EntityType::Deployment,
            id: 2,
            version: 2,
        }]),
    )?;
    e.commit(&mut Log::default())?;
    let id = e.live(USER_INVITE).next().unwrap();
    let mut revoked = e.latest::<UserInvite>(id)?.unwrap().value.unwrap();
    revoked.unredacted.status = UserInviteStatus::Revoked;
    let mut revoke = op(vec![update(revoked, 2)]);
    revoke.header.operation_id = crate::submission::REVOKE_LINK;
    e.submit(1, ALICE, revoke)?;
    Ok(())
}

#[test]
fn a_pin_of_a_secret_asks_the_view_permission_of_a_secret() -> Result<()> {
    let (_file, mut e) = File::create("auth-pin");
    bootstrap(&mut e)?;
    let token = Secret::from(LogicalSecret {
        id: 1,
        space_id: Some(SpaceNumber(1)),
        purpose: None,
        ingress_hostname: None,
        sealed: Some(crate::tests::content(Some(SpaceNumber(1)))),
    });
    e.write(1, |w| {
        fixture_vault(w)?;
        fixture(
            w,
            vec![
                Mutation::Create(allow_nodes().into()),
                alice(1),
                Mutation::Create(space(2, "prod").into()),
                Mutation::Create(local_admin(2, 10, 2).into()),
                Mutation::Create(crate::tests::source(&[1, 2]).into()),
                Mutation::Create(token.into()),
                Mutation::Create(secret_placement(1, Some(SpaceNumber(1)), "token").into()),
            ],
        )
    })?;
    let give = |rules| op(vec![Mutation::Create(space_grant(0, 10, rules).into())]);
    let write = vec![
        AuthzDeploymentPermission::View,
        AuthzDeploymentPermission::Write,
    ];
    e.submit(
        1,
        ALICE,
        give(vec![deployment_rule(write, None), use_source()]),
    )?;
    let pinning = |space| {
        let mut d = crate::tests::deployment(0, space, 1);
        d.unredacted.dependencies.secrets.push(SecretRef {
            secret_id: 1,
            version: PositiveU32(1),
        });
        d.unredacted.scheduling.running = false;
        let c = d.redacted.spec.as_container_mut();
        c.container.runtime.env_vars.insert(
            EnvKey("TOKEN".into()),
            ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 }),
        );
        bob(vec![Mutation::Create(d.into())])
    };
    // Bob administers prod. A pin there still needs access in default.
    for space in [1, 2] {
        assert!(matches!(
            e.submit(1, BOB, pinning(space)),
            Err(Error::Denied)
        ));
    }
    e.submit(
        1,
        ALICE,
        op(vec![Mutation::Create(
            secret_grant(10, vec![AuthzSecretPermission::View]).into(),
        )]),
    )?;
    for space in [1, 2] {
        e.submit(1, BOB, pinning(space))?;
    }
    Ok(())
}

#[test]
fn a_rule_of_exact_deployments_covers_those_and_no_create() -> Result<()> {
    use AuthzDeploymentPermission::*;
    let (_file, mut e) = File::create("auth-exact");
    bootstrap(&mut e)?;
    let stopped = |id, name: &str, version: &str| {
        let mut d = crate::tests::deployment(id, 1, 1);
        d.unredacted.scheduling.running = false;
        d.unredacted.name = DeploymentName(name.into());
        let c = d.redacted.spec.as_container_mut();
        let ContainerSource::RemoteImage(image) = &mut c.container.source else {
            unreachable!()
        };
        image.version = Some(NonEmptyString(version.into()));
        d.unredacted.spec.as_container_mut().input_digest =
            datamodel::signing::input_digest(&c.container.source);
        d
    };
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                Mutation::Create(crate::tests::source(&[1]).into()),
                Mutation::Create(stopped(2, "web", "1").into()),
                Mutation::Create(stopped(3, "api", "1").into()),
            ],
        )
    })?;
    let give = |rules| op(vec![Mutation::Create(space_grant(0, 10, rules).into())]);
    e.submit(
        1,
        ALICE,
        give(vec![
            deployment_rule(vec![View, Write], Some(vec![2])),
            use_source(),
        ]),
    )?;
    e.submit(1, BOB, bob(vec![update(stopped(2, "web", "2"), 2)]))?;
    assert!(matches!(
        e.submit(1, BOB, bob(vec![update(stopped(3, "api", "2"), 2)])),
        Err(Error::Denied)
    ));
    let create = || bob(vec![Mutation::Create(stopped(0, "new", "1").into())]);
    assert!(matches!(e.submit(1, BOB, create()), Err(Error::Denied)));
    let remove = || {
        bob(vec![Mutation::Delete {
            entity_type: EntityType::Deployment,
            id: 2,
            version: 3,
        }])
    };
    assert!(matches!(e.submit(1, BOB, remove()), Err(Error::Denied)));
    e.submit(
        1,
        ALICE,
        give(vec![deployment_rule(vec![View, Write], None)]),
    )?;
    e.submit(1, BOB, create())?;
    let mut deny = deployment_rule(vec![Write], Some(vec![2]));
    deny.effect = SpaceRuleEffect::AuthzDeny(AuthzDeny {
        delegated_only: false,
    });
    e.submit(1, ALICE, give(vec![deny]))?;
    assert!(matches!(
        e.submit(1, BOB, bob(vec![update(stopped(2, "web", "3"), 3)])),
        Err(Error::Denied)
    ));
    e.submit(1, BOB, bob(vec![update(stopped(3, "api", "2"), 2)]))?;
    Ok(())
}

#[test]
fn a_mount_asks_the_write_permission_of_its_source() -> Result<()> {
    use AuthzDeploymentPermission::*;
    let (_file, mut e) = File::create("auth-mount");
    bootstrap(&mut e)?;
    let stopped = |id, space, name: &str, version: &str| {
        let mut d = crate::tests::deployment(id, space, 1);
        d.unredacted.scheduling.running = false;
        d.unredacted.name = DeploymentName(name.into());
        let c = d.redacted.spec.as_container_mut();
        let ContainerSource::RemoteImage(image) = &mut c.container.source else {
            unreachable!()
        };
        image.version = Some(NonEmptyString(version.into()));
        d.unredacted.spec.as_container_mut().input_digest =
            datamodel::signing::input_digest(&c.container.source);
        d
    };
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(space(2, "payments").into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                alice(2),
                Mutation::Create(crate::tests::source(&[1, 2]).into()),
                Mutation::Create(stopped(2, 1, "db", "1").into()),
                Mutation::Create(stopped(3, 2, "web", "1").into()),
            ],
        )
    })?;
    let give = |rules| op(vec![Mutation::Create(space_grant(0, 10, rules).into())]);
    e.submit(
        1,
        ALICE,
        op(vec![Mutation::Create(
            SpaceGrant {
                space_id: SpaceNumber(2),
                ..space_grant(
                    0,
                    10,
                    vec![
                        deployment_rule(vec![View, Write], Some(vec![3])),
                        use_source(),
                    ],
                )
            }
            .into(),
        )]),
    )?;
    let web = |source: Option<u64>, image: &str, version| {
        let mut d = stopped(3, 2, "web", image);
        if let Some(deployment_id) = source {
            d.unredacted
                .dependencies
                .volumes
                .push(DeploymentVolume { deployment_id });
            let c = d.redacted.spec.as_container_mut();
            c.container
                .runtime
                .cross_deployment_mounts
                .push(CrossDeploymentMount {
                    volume_index: 0,
                    container_path: ContainerPath("/shared".into()),
                    permission: FilePermission::ReadWrite,
                });
        }
        bob(vec![update(d, version)])
    };
    // A source that does not exist is refused as one that is out of reach.
    for source in [2, 99] {
        assert!(matches!(
            e.submit(1, BOB, web(Some(source), "1", 2)),
            Err(Error::Denied)
        ));
    }
    e.submit(
        1,
        ALICE,
        give(vec![deployment_rule(vec![Write], Some(vec![2]))]),
    )?;
    e.submit(1, BOB, web(Some(2), "1", 2))?;

    let mut deny = deployment_rule(vec![Write], Some(vec![2]));
    deny.effect = SpaceRuleEffect::AuthzDeny(AuthzDeny {
        delegated_only: false,
    });
    e.submit(1, ALICE, give(vec![deny]))?;
    assert!(matches!(
        e.submit(1, BOB, web(Some(2), "2", 3)),
        Err(Error::Denied)
    ));
    e.submit(1, BOB, web(None, "2", 3))?;
    Ok(())
}

#[test]
fn a_space_is_visible_through_what_is_held_in_it_after_the_denies() -> Result<()> {
    use AuthzDeploymentPermission as D;
    use AuthzSecretPermission as S;
    let (_file, mut e) = File::create("auth-space-visible");
    bootstrap(&mut e)?;
    let mut web = crate::tests::deployment(2, 2, 1);
    web.unredacted.scheduling.running = false;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(space(2, "prod").into()),
                Mutation::Create(space(3, "test").into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                alice(2),
                alice(3),
                Mutation::Create(crate::tests::source(&[2]).into()),
                Mutation::Create(web.into()),
            ],
        )
    })?;
    let deny = |mut rule: SpaceRule| {
        rule.effect = SpaceRuleEffect::AuthzDeny(AuthzDeny {
            delegated_only: false,
        });
        rule
    };
    let secrets = || SpaceRule {
        effect: allow(),
        kind: SpaceRuleKind::AuthzSecretRule(AuthzSecretRule {
            permissions: vec![S::View],
        }),
    };
    let on_web = || deployment_rule(vec![D::View], Some(vec![2]));
    for (space, rule, visible) in [
        (2, on_web(), vec![2]),
        (1, secrets(), vec![1, 2]),
        (2, secrets(), vec![1, 2]),
        (3, secrets(), vec![1, 2, 3]),
        (3, deny(secrets()), vec![1, 2]),
        (2, deny(on_web()), vec![1, 2]),
        (2, deny(secrets()), vec![1]),
    ] {
        e.submit(
            1,
            ALICE,
            op(vec![Mutation::Create(
                SpaceGrant {
                    space_id: SpaceNumber(space),
                    ..space_grant(0, 10, vec![rule])
                }
                .into(),
            )]),
        )?;
        e.commit(&mut Log::default())?;
        let held = e.permissions(BOB, 1)?;
        assert_eq!(
            (1..=3)
                .filter(|&s| held.space_visible(s))
                .collect::<Vec<_>>(),
            visible
        );
    }
    Ok(())
}

#[test]
fn a_grant_states_each_permission_once_and_cannot_deny_access() -> Result<()> {
    use AuthzDeploymentPermission::*;
    let (_file, mut e) = File::create("auth-shape");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![Mutation::Create(space(1, "default").into()), alice(1)],
        )
    })?;
    let give = |rules| op(vec![Mutation::Create(space_grant(0, 10, rules).into())]);
    assert!(matches!(
        e.submit(1, ALICE, give(vec![])),
        Err(Error::Law(&law::SPACE_RULES_RULES_NOT_EMPTY))
    ));
    for rule in [
        deployment_rule(vec![View, View], None),
        deployment_rule(vec![], None),
    ] {
        assert!(matches!(
            e.submit(1, ALICE, give(vec![rule])),
            Err(Error::Law(&law::SPACE_RULE_PERMISSIONS_STATED_ONCE))
        ));
    }
    let access = |effect| SpaceRule {
        effect,
        kind: SpaceRuleKind::AuthzSpaceAccessRule(AuthzSpaceAccessRule {
            permissions: vec![AuthzSpaceAccessPermission::View],
        }),
    };
    assert!(matches!(
        e.submit(
            1,
            ALICE,
            give(vec![access(SpaceRuleEffect::AuthzDeny(AuthzDeny {
                delegated_only: true,
            }))])
        ),
        Err(Error::Law(&law::SPACE_RULE_ADMINISTRATION))
    ));
    e.submit(1, ALICE, give(vec![access(allow())]))?;
    Ok(())
}

#[test]
fn a_rule_a_template_and_a_binding_list_existing_local_targets() -> Result<()> {
    use AuthzDeploymentPermission::View;
    let (_file, mut e) = File::create("auth-local-targets");
    bootstrap(&mut e)?;
    let mut web = crate::tests::deployment(2, 1, 1);
    web.unredacted.scheduling.running = false;
    let mut db = crate::tests::deployment(3, 2, 1);
    db.unredacted.scheduling.running = false;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "dev").into()),
                Mutation::Create(space(2, "prod").into()),
                alice(1),
                alice(2),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(crate::tests::source(&[1, 2]).into()),
                Mutation::Create(web.into()),
                Mutation::Create(db.into()),
                Mutation::Create(
                    SpaceServiceAccount {
                        id: 1,
                        space_id: SpaceNumber(1),
                        name: Label("worker".into()),
                    }
                    .into(),
                ),
                Mutation::Create(
                    SpaceServiceAccount {
                        id: 2,
                        space_id: SpaceNumber(2),
                        name: Label("worker".into()),
                    }
                    .into(),
                ),
            ],
        )
    })?;
    let account = |ids| SpaceRule {
        effect: allow(),
        kind: SpaceRuleKind::AuthzServiceAccountRule(AuthzServiceAccountRule {
            permissions: vec![AuthzServiceAccountPermission::View],
            targets: Some(AuthzServiceAccountValues { values: ids }),
        }),
    };
    for r in [
        deployment_rule(vec![View], Some(vec![3])),
        deployment_rule(vec![View], Some(vec![99])),
        deployment_rule(vec![View], Some(vec![2, 2])),
        account(vec![2]),
        account(vec![99]),
        account(vec![1, 1]),
    ] {
        assert!(
            e.submit(
                1,
                ALICE,
                op(vec![Mutation::Create(space_grant(0, 10, vec![r]).into())])
            )
            .is_err()
        );
    }
    let mut local = SpaceGrantTemplate {
        id: 0,
        space_id: None,
        name: Identifier("read".into()),
        builtin: SpaceTemplateBuiltin::None,
        spec: SpaceRules {
            rules: vec![deployment_rule(vec![View], Some(vec![2])), account(vec![1])],
        },
    };
    assert!(
        e.submit(1, ALICE, op(vec![Mutation::Create(local.clone().into())]))
            .is_err()
    );
    local.space_id = Some(SpaceNumber(1));
    local.id = e.submit(1, ALICE, op(vec![Mutation::Create(local.clone().into())]))?[0].entity_id;
    let bind = |space_id, ids, accounts| {
        let binding = SpaceTemplateBinding {
            deployments: Some(AuthzDeploymentValues { values: ids }),
            service_accounts: Some(AuthzServiceAccountValues { values: accounts }),
            ..named_binding(local.id)
        };
        let mut grant = space_grant(0, 10, vec![]);
        grant.space_id = SpaceNumber(space_id);
        grant.terms.grant = SpaceGrantTermsGrant::SpaceTemplateBinding(binding);
        op(vec![Mutation::Create(grant.into())])
    };
    for bad in [
        bind(1, vec![3], vec![1]),
        bind(1, vec![2], vec![2]),
        bind(2, vec![3], vec![2]),
        bind(1, vec![], vec![1]),
    ] {
        assert!(e.submit(1, ALICE, bad).is_err());
    }
    e.submit(1, ALICE, bind(1, vec![2], vec![1]))?;
    local.spec.rules.pop();
    assert!(matches!(
        e.submit(1, ALICE, op(vec![update(local, 2)])),
        Err(Error::Law(&law::SPACE_TEMPLATE_BINDING_APPLICABLE_TARGETS))
    ));
    e.commit(&mut Log::default())?;
    let p = e.permissions(BOB, 1)?;
    assert!(
        p.deployment(View, 1, Some(2))
            && p.service_account(AuthzServiceAccountPermission::View, 1, Some(1))
    );
    assert!(
        !p.deployment(View, 2, Some(3))
            && !p.service_account(AuthzServiceAccountPermission::View, 2, Some(2))
    );
    Ok(())
}

#[test]
fn a_shared_template_cannot_give_a_bound_service_account_access_management() -> Result<()> {
    let (_file, mut e) = File::create("auth-local-account-template");
    bootstrap(&mut e)?;
    let mut template = SpaceGrantTemplate {
        id: 1,
        space_id: None,
        name: Identifier("reader".into()),
        builtin: SpaceTemplateBuiltin::None,
        spec: SpaceRules {
            rules: vec![use_source()],
        },
    };
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "dev").into()),
                alice(1),
                Mutation::Create(
                    SpaceServiceAccount {
                        id: 1,
                        space_id: SpaceNumber(1),
                        name: Label("worker".into()),
                    }
                    .into(),
                ),
                Mutation::Create(template.clone().into()),
            ],
        )
    })?;
    let mut grant = space_grant(0, 10, vec![]);
    grant.subjects = SpaceGrantSubjects::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
        service_accounts: vec![1],
    });
    grant.terms.grant = SpaceGrantTermsGrant::SpaceTemplateBinding(named_binding(1));
    e.submit(1, ALICE, op(vec![Mutation::Create(grant.into())]))?;
    template.spec.rules.push(SpaceRule {
        effect: allow(),
        kind: SpaceRuleKind::AuthzSpaceAccessRule(AuthzSpaceAccessRule {
            permissions: vec![AuthzSpaceAccessPermission::Manage],
        }),
    });
    assert!(matches!(
        e.submit(1, ALICE, op(vec![update(template, 2)])),
        Err(Error::Law(&law::SPACE_GRANT_SCOPE))
    ));
    Ok(())
}

#[test]
fn template_binding_intersects_each_family_and_an_empty_intersection_covers_nothing() {
    use AuthzDeploymentPermission::View;
    let result = crate::permissions::grants::expand(
        SpaceRules {
            rules: vec![
                deployment_rule(vec![View], Some(vec![2, 3])),
                deployment_rule(vec![View], Some(vec![5])),
                deployment_rule(vec![View], None),
                use_source(),
            ],
        },
        &SpaceTemplateBinding {
            deployments: Some(AuthzDeploymentValues { values: vec![3, 4] }),
            ..named_binding(1)
        },
    );
    assert_eq!(
        result,
        vec![
            deployment_rule(vec![View], Some(vec![3])),
            deployment_rule(vec![View], Some(vec![])),
            deployment_rule(vec![View], Some(vec![3, 4])),
            use_source()
        ]
    );
}

#[test]
fn recovery_alone_supplies_the_heads_to_appoint_a_space_admin() -> Result<()> {
    let (_file, mut e) = File::create("auth-recovery-only");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        found_access(w, vec![crate::builtin::space_admin().into()])
    })?;
    let recover = cluster_grant(
        0,
        10,
        vec![ClusterRule {
            effect: cluster_allow(),
            kind: ClusterRuleKind::AuthzSpaceAdministrationRule(AuthzSpaceAdministrationRule {
                permissions: vec![AuthzSpaceAdministrationPermission::Recover],
            }),
        }],
    );
    e.submit(
        1,
        ALICE,
        op(vec![create("dev"), Mutation::Create(recover.into())]),
    )?;
    e.commit(&mut Log::default())?;
    let p = e.permissions(BOB, 1)?;
    assert!(p.can_recover_space() && p.space_visible(1));
    assert!(!p.space_access(AuthzSpaceAccessPermission::View, 1));
    assert!(!p.space_access(AuthzSpaceAccessPermission::Manage, 1));
    assert!(!p.deployment(AuthzDeploymentPermission::View, 1, None));
    assert_eq!(
        e.signing_heads(10)?,
        vec![e.authorisation_head(0), e.authorisation_head(1)]
    );
    let mut grant = space_grant(0, 10, vec![]);
    grant.terms.grant = SpaceGrantTermsGrant::SpaceTemplateBinding(named_binding(1));
    e.submit(1, BOB, bob(vec![Mutation::Create(grant.into())]))?;
    e.commit(&mut Log::default())?;
    assert!(
        e.permissions(BOB, 1)?
            .space_access(AuthzSpaceAccessPermission::Manage, 1)
    );
    Ok(())
}

#[test]
fn explicit_recovery_never_authorises_a_second_mutation_in_the_same_write() -> Result<()> {
    let (_file, mut e) = File::create("auth-local-recover");
    bootstrap(&mut e)?;
    let mut template = crate::builtin::space_admin();
    e.write(1, |w| found_access(w, vec![template.clone().into()]))?;
    e.submit(1, ALICE, op(vec![create("dev"), create("prod")]))?;
    let mut workload = crate::tests::deployment(2, 1, 1);
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(config().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(crate::tests::source(&[1]).into()),
                Mutation::Create(workload.clone().into()),
            ],
        )
    })?;
    workload.unredacted.scheduling.running = false;
    let edit = || Mutation::Update {
        entity: workload.clone().into(),
        version: 2,
    };
    let mut grant = space_grant(0, 9, vec![]);
    grant.terms.grant = SpaceGrantTermsGrant::SpaceTemplateBinding(named_binding(template.id));
    let local = || Mutation::Create(secret_grant(10, vec![AuthzSecretPermission::View]).into());
    let recover = || Mutation::Create(grant.clone().into());
    for additional in [local(), edit()] {
        assert!(matches!(
            e.submit(1, ALICE, op(vec![recover(), additional])),
            Err(Error::Denied)
        ));
    }
    e.submit(1, ALICE, op(vec![recover()]))?;
    e.submit(1, ALICE, op(vec![edit()]))?;
    e.submit(1, ALICE, op(vec![local()]))?;
    template.id = 0;
    template.name = Identifier("editor".into());
    template.builtin = SpaceTemplateBuiltin::None;
    template.space_id = Some(SpaceNumber(2));
    assert!(matches!(
        e.submit(1, ALICE, op(vec![Mutation::Create(template.into())])),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn network_policies_are_held_for_the_destination_space_with_view_and_manage() -> Result<()> {
    use AuthzNetworkPolicyPermission::*;
    let (_file, mut e) = File::create("auth-network-policy");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(space(2, "apps").into()),
                alice(2),
                Mutation::Create(space(3, "other").into()),
            ],
        )
    })?;
    let policy = |id, source| NetworkPolicy {
        space_id: SpaceNumber(2),
        id,
        action: NetworkPolicyAction::Allow,
        source: NetworkPolicyPeer {
            target: NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
                space_id: SpaceNumber(source),
            }),
        },
        destination: NetworkPolicyPeer {
            target: NetworkPolicyPeerTarget::SpacePeer(SpacePeer {
                space_id: SpaceNumber(2),
            }),
        },
        ports: vec![],
    };
    let give = |permissions| {
        op(vec![Mutation::Create(
            SpaceGrant {
                space_id: SpaceNumber(2),
                ..space_grant(
                    0,
                    10,
                    vec![SpaceRule {
                        effect: allow(),
                        kind: SpaceRuleKind::AuthzNetworkPolicyRule(AuthzNetworkPolicyRule {
                            permissions,
                        }),
                    }],
                )
            }
            .into(),
        )])
    };
    let create = || bob(vec![Mutation::Create(policy(0, 1).into())]);
    e.submit(1, ALICE, give(vec![View]))?;
    assert!(matches!(e.submit(1, BOB, create()), Err(Error::Denied)));
    let mut only_manage = give(vec![Manage]);
    only_manage.changes.insert(
        0,
        Mutation::Delete {
            entity_type: EntityType::SpaceGrant,
            id: 3,
            version: 2,
        }
        .into(),
    );
    e.submit(1, ALICE, only_manage)?;
    let id = e.submit(1, BOB, create())?[0].entity_id;
    let edited = || bob(vec![update(policy(id, 3), 2)]);
    assert!(matches!(e.submit(1, BOB, edited()), Err(Error::Denied)));
    e.submit(1, ALICE, give(vec![View]))?;
    e.submit(1, BOB, edited())?;
    Ok(())
}

#[test]
fn a_change_of_the_profile_of_a_node_asks_cluster_configure() -> Result<()> {
    let (_file, mut e) = File::create("auth-node-profile");
    bootstrap(&mut e)?;
    let mut held = node();
    held.unredacted.id = 2;
    held.unredacted.signing_key = cluster::node_key(&cluster::pair(2));
    held.unredacted.operator.name = Label("worker".into());
    held.unredacted.reported.tls_key_fingerprint = [2; 32];
    held.unredacted.reported.wg_public_key = [2; 32];
    held.set_profile(Some(inline_profile("ops", "ssh-ed25519 AAAA")));
    e.write(1, |w| {
        fixture(w, vec![Mutation::Create(held.clone().into())])
    })?;
    let give = |kind| {
        op(vec![Mutation::Create(
            cluster_grant(
                0,
                10,
                vec![ClusterRule {
                    effect: cluster_allow(),
                    kind,
                }],
            )
            .into(),
        )])
    };
    e.submit(
        1,
        ALICE,
        give(ClusterRuleKind::AuthzNodeRule(AuthzNodeRule {
            permissions: vec![AuthzNodePermission::View, AuthzNodePermission::Update],
        })),
    )?;

    let edit = |mut n: Node| {
        n.set_profile(Some(inline_profile("ops", "ssh-ed25519 BBBB")));
        n
    };
    let mut removed = held.clone();
    removed.set_profile(None);
    let mut referenced = held.clone();
    referenced.set_profile_reference(1, 1);
    for change in [edit(held.clone()), removed, referenced] {
        assert!(matches!(
            e.submit(1, BOB, bob(vec![update(change, 2)])),
            Err(Error::Denied)
        ));
    }
    let mut renamed = held.clone();
    renamed.unredacted.operator.name = Label("renamed".into());
    e.submit(1, BOB, bob(vec![update(renamed.clone(), 2)]))?;
    let mut drained = renamed;
    drained.unredacted.status = NodeLifecycleStatus::MemberDraining;
    e.submit(1, BOB, bob(vec![update(drained.clone(), 3)]))?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<Node>(2)?.unwrap().value, Some(drained.clone()));
    assert!(matches!(
        e.submit(2, BOB, bob(vec![update(edit(drained.clone()), 4)])),
        Err(Error::Denied)
    ));

    e.submit(
        2,
        ALICE,
        give(ClusterRuleKind::AuthzClusterRule(AuthzClusterRule {
            permissions: vec![AuthzClusterPermission::Configure],
        })),
    )?;
    e.submit(2, BOB, bob(vec![update(edit(drained.clone()), 4)]))?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<Node>(2)?.unwrap().value, Some(edit(drained)));
    Ok(())
}

#[test]
fn a_write_of_the_leader_that_changes_the_profile_of_a_node_does_not_replay() -> Result<()> {
    let (_file, mut e) = File::create("leader-node-profile");
    let mut log = Log::default();
    let mut held = stored_node();
    held.set_profile(Some(inline_profile("ops", "ssh-ed25519 AAAA")));
    e.write(1, |w| fixture(w, vec![update(held.clone(), 2)]))?;
    e.commit(&mut log)?;
    let mut by_leader = |n: &Node, version| -> Result<()> {
        e.write(i64::from(version), |w| {
            let delta = w.prepare_changes(vec![update(n.clone(), version)])?;
            w.apply(
                EventHeader {
                    author_kind: AuthorKind::ControlPrincipal,
                    author: 2,
                    session: None,
                    author_time: w.time(),
                    nonce: None,
                    operation_id: datamodel::operation_id::system::PREPARE_CUSTODY,
                },
                None,
                delta,
            )?;
            Ok(())
        })?;
        e.commit(&mut log)?;
        Ok(())
    };
    let mut edited = held.clone();
    edited.set_profile(Some(inline_profile("ops", "ssh-ed25519 BBBB")));
    by_leader(&edited, 3)?;

    let (_file, mut replay) = File::create("leader-node-profile-replay");
    replay.replay(&log.blocks[0])?;
    assert!(matches!(
        replay.verify_next(&log.blocks[1]),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn custody_rotation_checks_space_references_visibility_and_denies() -> Result<()> {
    use AuthzCustodyPermission::Rotate;
    let (_file, mut e) = File::create("auth-rotate");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "one").into()),
                Mutation::Create(space(2, "two").into()),
                alice(1),
                alice(2),
            ],
        )
    })?;
    let give = |space, effect| {
        Mutation::Create(
            SpaceGrant {
                space_id: SpaceNumber(space),
                ..space_grant(
                    0,
                    10,
                    vec![SpaceRule {
                        effect,
                        kind: SpaceRuleKind::AuthzCustodyRule(AuthzCustodyRule {
                            permissions: vec![Rotate],
                        }),
                    }],
                )
            }
            .into(),
        )
    };
    e.submit(
        1,
        ALICE,
        op(vec![
            give(1, allow()),
            give(2, allow()),
            give(
                2,
                SpaceRuleEffect::AuthzDeny(AuthzDeny {
                    delegated_only: false,
                }),
            ),
        ]),
    )?;
    e.commit(&mut Log::default())?;
    let p = e.permissions(BOB, 1)?;
    assert!(p.custody(Rotate, key(Some(1))) && p.space_visible(1));
    assert!(!p.custody(Rotate, key(Some(2))) && !p.space_visible(2));
    assert!(!p.custody(Rotate, key(None)) && !p.secret(AuthzSecretPermission::Reveal, Some(1)));
    e.submit(
        2,
        ALICE,
        op(vec![Mutation::Create(admin_grant(0, 10).into())]),
    )?;
    e.commit(&mut Log::default())?;
    let p = e.permissions(BOB, 2)?;
    assert!(p.custody(Rotate, key(None)));
    assert!(!p.custody(Rotate, key(Some(2))));
    Ok(())
}

#[test]
fn custody_templates_separate_cluster_admins_spaces_and_delegation() -> Result<()> {
    use crate::permissions::Subject;
    use AuthzCustodyPermission::Rotate;
    let mut g = space_grant(1, 1, vec![]);
    g.terms.grant = SpaceGrantTermsGrant::SpaceTemplateBinding(named_binding(1));
    let mut cluster = admin_grant(1, 1);
    cluster.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(1);
    let mut space = crate::builtin::space_admin();
    let resolve = |subject, delegated, g: &SpaceGrant, space: &SpaceGrantTemplate| {
        Permissions::from_grants(
            subject,
            delegated,
            std::iter::once(Ok(datamodel::views::of(&cluster))),
            std::iter::once(Ok(datamodel::views::of(g))),
            |_| Ok(datamodel::views::of(&builtin::cluster_admin())),
            |_| Ok(datamodel::views::of(space)),
        )
    };
    let user = Subject::User(1);
    let p = resolve(user, false, &g, &space)?;
    assert!(p.custody(Rotate, key(None)) && !p.custody(Rotate, key(Some(1))));
    let agent = resolve(user, true, &g, &space)?;
    assert!(!agent.custody(Rotate, key(None)) && !agent.custody(Rotate, key(Some(1))));
    space.spec.rules = vec![SpaceRule {
        effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
            delegation_allowed: true,
        }),
        kind: SpaceRuleKind::AuthzCustodyRule(AuthzCustodyRule {
            permissions: vec![Rotate],
        }),
    }];
    let agent = resolve(user, true, &g, &space)?;
    g.subjects = SpaceGrantSubjects::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
        service_accounts: vec![1],
    });
    for p in [
        agent,
        resolve(Subject::SpaceServiceAccount(1), false, &g, &space)?,
    ] {
        assert!(p.custody(Rotate, key(Some(1))));
        assert!(!p.custody(Rotate, key(Some(2))) && !p.custody(Rotate, key(None)));
    }
    Ok(())
}

#[test]
fn a_system_secret_is_under_the_permissions_of_the_cluster() -> Result<()> {
    use AuthzSecretPermission::*;
    let (_file, mut e) = File::create("auth-system-secret");
    bootstrap(&mut e)?;
    let internal = Secret::from(LogicalSecret {
        id: 1,
        space_id: None,
        purpose: Some(SystemSecretPurpose::WorkloadCaKey),
        ingress_hostname: None,
        sealed: Some(crate::tests::content(None)),
    });
    e.write(1, |w| {
        fixture_vault(w)?;
        fixture(w, vec![Mutation::Create(internal.into())])
    })?;
    let internal = 1;
    e.write(1, |w| fixture(w, vec![alice(1)]))?;
    e.submit(
        1,
        ALICE,
        op(vec![Mutation::Create(
            secret_grant(10, vec![View, Reveal, Write, Delete]).into(),
        )]),
    )?;
    let request = |space: Option<u64>, directory_id| {
        let secret = Secret::from(LogicalSecret {
            id: 0,
            space_id: space.map(SpaceNumber),
            purpose: space
                .is_none()
                .then_some(SystemSecretPurpose::Administrator),
            ingress_hostname: None,
            sealed: None,
        });
        let mut placement = secret_placement(0, space.map(SpaceNumber), "key");
        placement.unredacted.directory_id = directory_id;
        let mut request = bob(vec![
            Mutation::Create(secret.into()),
            Mutation::Create(placement.into()),
        ]);
        request.header.operation_id = submission::SECRET_VALUE;
        request
    };
    let seal = |_: u64| Ok(crate::tests::content(None));
    let leader = datamodel::custody::Scope::Leader;
    let first = datamodel::custody::Scope::Space(SpaceNumber(1));
    assert!(matches!(
        e.submit_protected(2, BOB, request(None, None), leader, |_| unreachable!()),
        Err(Error::Denied)
    ));
    let ordinary = e.submit_protected(2, BOB, request(Some(1), None), first, |_| {
        Ok(crate::tests::content(Some(SpaceNumber(1))))
    })?[0]
        .entity_id;
    let cluster = |permissions| {
        op(vec![Mutation::Create(
            cluster_grant(
                0,
                10,
                vec![ClusterRule {
                    effect: cluster_allow(),
                    kind: ClusterRuleKind::AuthzClusterRule(AuthzClusterRule { permissions }),
                }],
            )
            .into(),
        )])
    };
    e.submit(2, ALICE, cluster(vec![AuthzClusterPermission::Configure]))?;
    assert!(matches!(
        e.submit_protected(2, BOB, request(None, Some(1)), leader, seal),
        Err(Error::Law(&law::SECRET_PLACEMENT_DIRECTORY_IN_SPACE))
    ));
    let system = e.submit_protected(2, BOB, request(None, None), leader, seal)?[0].entity_id;
    let removed = |id, version| {
        let mut changes = Vec::new();
        if id != internal {
            changes.push(Mutation::Delete {
                entity_type: EntityType::SecretPlacement,
                id,
                version,
            });
        }
        changes.push(Mutation::Delete {
            entity_type: EntityType::Secret,
            id,
            version,
        });
        bob(changes)
    };
    assert!(matches!(
        e.submit(2, BOB, removed(system, 2)),
        Err(Error::Denied)
    ));
    let version = |secret_id| SecretRef {
        secret_id,
        version: PositiveU32(1),
    };
    e.commit(&mut Log::default())?;
    e.reveal_secret(BOB, 3, version(ordinary))?;
    e.reveal_secret(BOB, 3, version(system))?;
    for caller in [ALICE, BOB] {
        assert!(matches!(
            e.reveal_secret(caller, 3, version(internal)),
            Err(Error::Denied)
        ));
    }
    e.submit(3, ALICE, cluster(vec![AuthzClusterPermission::View]))?;
    assert!(matches!(
        e.submit(3, BOB, removed(internal, 2)),
        Err(Error::Denied)
    ));
    e.submit(3, BOB, removed(system, 2))?;
    Ok(())
}

#[test]
fn an_update_and_a_delete_ask_the_view_permission_as_well() -> Result<()> {
    use AuthzClusterAccessPermission as A;
    use AuthzClusterPermission as C;
    let (_file, mut e) = File::create("auth-view-with-write");
    bootstrap(&mut e)?;
    e.write(1, |w| fixture(w, vec![Mutation::Create(config().into())]))?;
    let access = |permissions| ClusterRule {
        effect: cluster_allow(),
        kind: ClusterRuleKind::AuthzClusterAccessRule(AuthzClusterAccessRule { permissions }),
    };
    let cluster = |permissions| ClusterRule {
        effect: cluster_allow(),
        kind: ClusterRuleKind::AuthzClusterRule(AuthzClusterRule { permissions }),
    };
    let give = |rules| op(vec![Mutation::Create(cluster_grant(0, 10, rules).into())]);
    e.submit(
        1,
        ALICE,
        give(vec![access(vec![A::Manage]), cluster(vec![C::Configure])]),
    )?;
    let viewer = |id, permissions| cluster_grant(id, 9, vec![cluster(permissions)]);
    let made = e.submit(
        1,
        BOB,
        bob(vec![Mutation::Create(viewer(0, vec![C::View]).into())]),
    )?[0]
        .entity_id;
    let edited = || bob(vec![update(viewer(made, vec![C::View, C::Configure]), 2)]);
    let removed = |version| {
        bob(vec![Mutation::Delete {
            entity_type: EntityType::ClusterGrant,
            id: made,
            version,
        }])
    };
    let settings = || {
        let mut changed = config();
        private_host(&mut changed).keep_local_copy.value = BoolSettingValue::Bool(true);
        bob(vec![update(changed, 2)])
    };
    for request in [edited(), removed(2), settings()] {
        assert!(matches!(e.submit(1, BOB, request), Err(Error::Denied)));
    }
    e.submit(
        1,
        ALICE,
        give(vec![access(vec![A::View]), cluster(vec![C::View])]),
    )?;
    e.submit(1, BOB, settings())?;
    e.submit(1, BOB, edited())?;
    e.submit(1, BOB, removed(3))?;
    Ok(())
}

#[test]
fn ingress_authorizes_old_and_new_targets_separately_from_workload_writes() -> Result<()> {
    use AuthzDeploymentPermission::*;
    let (_file, mut e) = File::create("ingress-permission");
    bootstrap(&mut e)?;
    let mut api = crate::tests::deployment(3, 1, 1);
    api.unredacted.name = DeploymentName("api".into());
    let token = Secret::from(LogicalSecret {
        id: 1,
        space_id: Some(SpaceNumber(1)),
        purpose: None,
        ingress_hostname: None,
        sealed: Some(crate::tests::content(Some(SpaceNumber(1)))),
    });
    e.write(1, |w| {
        fixture_vault(w)?;
        fixture(
            w,
            vec![
                Mutation::Create(allow_nodes().into()),
                alice(1),
                Mutation::Create(crate::tests::source(&[1]).into()),
                Mutation::Create(domain_policy(1).into()),
                Mutation::Create(token.into()),
                Mutation::Create(secret_placement(1, Some(SpaceNumber(1)), "tls").into()),
                Mutation::Create(crate::tests::deployment(2, 1, 1).into()),
                Mutation::Create(api.into()),
            ],
        )
    })?;
    let grant = |perms, ids| {
        op(vec![Mutation::Create(
            space_grant(0, 10, vec![deployment_rule(perms, Some(ids))]).into(),
        )])
    };
    e.submit(1, ALICE, grant(vec![View, Write], vec![2]))?;
    let create = || bob(vec![Mutation::Create(crate::tests::https(2, "/").into())]);
    assert!(matches!(e.submit(1, BOB, create()), Err(Error::Denied)));
    e.submit(1, ALICE, grant(vec![ManageIngress], vec![2]))?;
    e.submit(1, BOB, create())?;
    let mut i = crate::tests::https(3, "/login");
    i.id = 1;
    let retarget = || bob(vec![update(i.clone(), 2)]);
    assert!(matches!(e.submit(1, BOB, retarget()), Err(Error::Denied)));
    let granted = e.submit(1, ALICE, grant(vec![ManageIngress], vec![3]))?;
    assert!(matches!(e.submit(1, BOB, retarget()), Err(Error::Denied)));
    e.submit(1, ALICE, grant(vec![View], vec![3]))?;
    e.submit(1, BOB, retarget())?;

    // Remove the old target's grant. Authority over the proposed target
    // alone cannot take a hostname back.
    e.submit(
        1,
        ALICE,
        op(vec![Mutation::Delete {
            entity_type: EntityType::SpaceGrant,
            id: granted[0].entity_id,
            version: 2,
        }]),
    )?;
    let mut back = crate::tests::https(2, "/");
    back.id = 1;
    assert!(matches!(
        e.submit(1, BOB, bob(vec![update(back, 3)])),
        Err(Error::Denied)
    ));
    e.submit(1, ALICE, grant(vec![ManageIngress], vec![3]))?;
    let IngressConfig::HttpsConfig(h) = &mut i.config else {
        unreachable!()
    };
    h.cert_source = Some(HttpsConfigCertSource::SecretCertSource(SecretCertSource {
        secret: SecretRef {
            secret_id: 1,
            version: PositiveU32(1),
        },
    }));
    let custom = || bob(vec![update(i.clone(), 3)]);
    assert!(matches!(e.submit(1, BOB, custom()), Err(Error::Denied)));
    e.submit(
        1,
        ALICE,
        op(vec![Mutation::Create(
            secret_grant(10, vec![AuthzSecretPermission::View]).into(),
        )]),
    )?;
    e.submit(1, BOB, custom())?;
    i.config = IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
        host_port: Some(Port(22)),
        target: IngressTarget {
            deployment_id: 3,
            container_port: Port(2222),
        },
    });
    let tunnel = || bob(vec![update(i.clone(), 4)]);
    assert!(matches!(e.submit(1, BOB, tunnel()), Err(Error::Denied)));
    e.submit(1, ALICE, grant(vec![UsePrivilegedPorts], vec![3]))?;
    assert!(
        matches!(e.submit(1, BOB, tunnel()), Err(Error::Law(l)) if l == &law::DEPLOYMENT_AND_SCHEDULING_PLACEMENTS_ALLOWED)
    );
    let mut ports = allow_nodes();
    ports.id = 2;
    ports.name = Name("privileged ingress".into());
    ports.builtin = NodeAccessBuiltin::None;
    ports.rule.selector.permissions =
        NodeAccessSelectorPermissions::ExactNodePermissions(ExactNodePermissions {
            permissions: vec![NodePermission::UsePrivilegedPorts],
        });
    e.write(1, |w| fixture(w, vec![Mutation::Create(ports.into())]))?;
    e.submit(1, BOB, tunnel())?;
    e.submit(
        1,
        BOB,
        bob(vec![Mutation::Delete {
            entity_type: EntityType::Ingress,
            id: 1,
            version: 5,
        }]),
    )?;
    Ok(())
}

#[test]
fn lost_receipt_cannot_duplicate_an_unsigned_grant() -> Result<()> {
    let (_file, mut engine) = File::create("grant-retry");
    bootstrap(&mut engine)?;
    let give = |nonce: u8| {
        let mut request = op(vec![Mutation::Create(space_management_grant(10).into())]).at(1);
        request.header.nonce = Some([nonce; 8]);
        request
    };
    assert!(engine.submit(1, BOB, give(1)).is_err());
    let first = engine.submit(1, ALICE, give(1))?;
    assert!(matches!(
        engine.submit(1, ALICE, give(1)),
        Err(Error::Denied)
    ));
    engine.commit(&mut Log::default())?;
    assert!(matches!(
        engine.submit(2, ALICE, give(1)),
        Err(Error::Denied)
    ));
    // There is no uniqueness law for an equivalent grant. A genuinely
    // new request is independent of the outcome of the first one.
    let second = engine.submit(2, ALICE, give(2))?;
    assert_ne!(first[0].entity_id, second[0].entity_id);
    Ok(())
}

#[test]
fn shared_source_withdrawal_is_per_space_even_on_the_same_worker() -> Result<()> {
    use datamodel::protocols::{ReleaseContext, ReleasePurpose, Requester};
    let (_file, mut e) = File::create("source-withdrawal");
    bootstrap(&mut e)?;
    let mut source = crate::tests::source(&[1, 2]);
    let pin = SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    };
    source.credential = Some(pin.clone());
    let token = LogicalSecret {
        id: 1,
        space_id: None,
        purpose: Some(SystemSecretPurpose::SourceCredential),
        ingress_hostname: None,
        sealed: Some(crate::tests::content(None)),
    };
    let assignment = |id| Instance {
        id,
        node_id: 1,
        instance_ordinal: id as u32,
        state: InstanceTarget::RunServing,
        deployment: DeploymentRef {
            deployment_id: id,
            version: PositiveU32(1),
        },
        pending_resource: None,
        ending: None,
    };
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "staging").into()),
                Mutation::Create(space(2, "production").into()),
            ],
        )?;
        fixture_keys(w, 2)?;
        fixture(
            w,
            vec![
                Mutation::Create(config().into()),
                Mutation::Create(allow_nodes().into()),
                alice(1),
                alice(2),
                Mutation::Create(Secret::from(token.clone()).into()),
                Mutation::Create(secret_placement(1, None, "source.registry").into()),
                Mutation::Create(source.clone().into()),
                Mutation::Create(crate::tests::deployment(2, 1, 1).into()),
                Mutation::Create(crate::tests::deployment(3, 2, 1).into()),
                Mutation::Create(assignment(2).into()),
                Mutation::Create(assignment(3).into()),
            ],
        )
    })?;
    e.commit(&mut Log::default())?;
    let mut fetch = ReleaseContext {
        cluster: e.verified().cluster_id,
        control_head: e.verified().control_head,
        observed_block: 1,
        requester: Requester::Node,
        requester_id: 1,
        expires_at: 30_000,
        instance_id: Some(2),
        purpose: ReleasePurpose::SourceFetch,
        reference: pin,
    };
    e.source_credential(1, &fetch)?;
    fetch.instance_id = Some(3);
    e.source_credential(1, &fetch)?;

    source.available_to = vec![SpaceNumber(2)];
    e.write(2, |w| fixture(w, vec![w.put(source.clone())?]))?;
    e.commit(&mut Log::default())?;
    fetch.instance_id = Some(2);
    assert!(matches!(e.source_credential(1, &fetch), Err(Error::Denied)));
    assert!(matches!(
        e.deployment_source(ALICE, 3, 2),
        Err(Error::Denied)
    ));
    fetch.instance_id = Some(3);
    e.source_credential(1, &fetch)?;
    e.deployment_source(ALICE, 3, 3)?;

    // A rotated credential follows the current definition even when the
    // deployment still pins v1 of the source for input verification.
    source.credential.as_mut().unwrap().version = PositiveU32(2);
    let mut rotated = token;
    rotated.sealed.as_mut().unwrap().encrypted_value.0[0] ^= 1;
    e.write(3, |w| {
        fixture(w, vec![w.put(Secret::from(rotated))?, w.put(source)?])
    })?;
    e.commit(&mut Log::default())?;
    assert!(matches!(e.source_credential(1, &fetch), Err(Error::Denied)));
    fetch.reference.version = PositiveU32(2);
    e.source_credential(1, &fetch)?;
    fetch.instance_id = Some(2);
    assert!(matches!(e.source_credential(1, &fetch), Err(Error::Denied)));
    Ok(())
}

#[test]
fn source_administration_and_use_do_not_confer_access_to_a_space_secret() -> Result<()> {
    let (_file, mut e) = File::create("source-authority");
    bootstrap(&mut e)?;
    let mut definition = crate::tests::source(&[]);
    definition.space_id = Some(SpaceNumber(1));
    let manage = SpaceRule {
        effect: allow(),
        kind: SpaceRuleKind::AuthzSpaceSourceRule(AuthzSpaceSourceRule {
            permissions: vec![
                AuthzSpaceSourcePermission::View,
                AuthzSpaceSourcePermission::Manage,
            ],
        }),
    };
    let token = Secret::from(LogicalSecret {
        id: 1,
        space_id: Some(SpaceNumber(1)),
        purpose: None,
        ingress_hostname: None,
        sealed: Some(crate::tests::content(Some(SpaceNumber(1)))),
    });
    e.write(1, |w| {
        fixture_vault(w)?;
        fixture(
            w,
            vec![
                alice(1),
                Mutation::Create(space_grant(2, 10, vec![manage, use_source()]).into()),
                Mutation::Create(token.into()),
                Mutation::Create(secret_placement(1, Some(SpaceNumber(1)), "registry").into()),
                Mutation::Create(definition.clone().into()),
            ],
        )
    })?;
    e.commit(&mut Log::default())?;
    definition.credential = Some(SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    });
    let attach = || bob(vec![update(definition.clone(), 2)]);
    assert!(matches!(e.submit(2, BOB, attach()), Err(Error::Denied)));
    e.submit(
        2,
        ALICE,
        op(vec![Mutation::Create(
            secret_grant(10, vec![AuthzSecretPermission::Reveal]).into(),
        )]),
    )?;
    e.commit(&mut Log::default())?;
    e.submit(3, BOB, attach())?;
    Ok(())
}

#[test]
fn rotating_a_source_signer_preserves_existing_inputs_but_requires_current_approval_for_a_change()
-> Result<()> {
    use ring::signature::{Ed25519KeyPair, KeyPair};

    let (_file, mut e) = File::create("source-signer");
    bootstrap(&mut e)?;
    let cluster = e.verified().cluster_id;
    let old = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let new = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap();
    let definition = |signer: &Ed25519KeyPair| Source {
        verification: SourceVerification::SignedInput(SignedInput {
            signing_keys: vec![signer.public_key().as_ref().try_into().unwrap()],
        }),
        ..crate::tests::source(&[1])
    };
    let approved = |signer: &Ed25519KeyPair, version: u32, manifest: u8| {
        let mut d = crate::tests::deployment(2, 1, 1);
        let input = d.unredacted.spec.as_container_mut();
        input.source_ref.version = PositiveU32(version);
        input.artifact_sha256 = Some([manifest; 32]);
        let digest = datamodel::signing::source_input(
            cluster,
            &input.source_ref,
            input.input_digest,
            input.artifact_sha256,
        );
        input.input_signature = Some(signer.sign(&digest).as_ref().try_into().unwrap());
        d
    };
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "apps").into()),
                Mutation::Create(config().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(definition(&old).into()),
                Mutation::Create(approved(&old, 1, 42).into()),
            ],
        )
    })?;
    e.commit(&mut Log::default())?;
    e.write(2, |w| fixture(w, vec![w.put(definition(&new))?]))?;
    e.commit(&mut Log::default())?;
    let mut restart = approved(&old, 1, 42);
    restart.unredacted.scheduling.restart_generation = 1;
    e.write(3, |w| fixture(w, vec![w.put(restart)?]))?;
    e.commit(&mut Log::default())?;
    let change = |e: &mut Engine, signer, version| {
        let mut updated = approved(signer, version, 43);
        updated.unredacted.scheduling.restart_generation = 1;
        e.write(4, |w| fixture(w, vec![w.put(updated)?]))
    };
    assert!(matches!(
        change(&mut e, &old, 1),
        Err(Error::Law(&law::DEPLOYMENT_AUTHORISED_ORIGIN))
    ));
    assert!(matches!(
        change(&mut e, &old, 2),
        Err(Error::Law(&law::DEPLOYMENT_SIGNED_INPUT))
    ));
    change(&mut e, &new, 2)?;
    e.commit(&mut Log::default())?;
    Ok(())
}
