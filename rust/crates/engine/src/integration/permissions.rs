use super::*;

fn allow() -> AuthzRuleEffect {
    AuthzRuleEffect::AuthzAllow(AuthzAllow {
        delegation_allowed: false,
    })
}

pub(super) fn every_rule() -> Vec<AuthzRule> {
    let [cluster_admin, _] = crate::builtin::templates();
    let binding = AuthzTemplateGrant {
        template_id: cluster_admin.id,
        args: vec![],
    };
    crate::permissions::grants::expand(&cluster_admin, &binding)
        .unwrap()
        .into_iter()
        .filter(|rule| rule.effect == allow())
        .collect()
}

pub(super) fn template_rule() -> AuthzTemplateRule {
    AuthzTemplateRule {
        effect: AuthzTemplateRuleEffect::AuthzAllow(AuthzAllow {
            delegation_allowed: false,
        }),
        kind: AuthzTemplateRuleKind::AuthzAccessRule(AuthzAccessRule {
            permissions: vec![AuthzAccessPermission::View, AuthzAccessPermission::Write],
        }),
    }
}

pub(super) fn grant_of(id: u64, user: u64, rules: Vec<AuthzRule>) -> AuthzGrant {
    AuthzGrant {
        id,
        name: None,
        disabled: false,
        builtin: AuthzGrantBuiltin::None,
        users: AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: vec![user] }),
        grant: AuthzGrantGrant::AuthzRules(AuthzRules { rules }),
    }
}

pub(super) fn admin_grant(id: u64, user: u64) -> AuthzGrant {
    grant_of(id, user, every_rule())
}

pub(super) fn rules_mut(grant: &mut AuthzGrant) -> &mut Vec<AuthzRule> {
    let AuthzGrantGrant::AuthzRules(r) = &mut grant.grant else {
        unreachable!()
    };
    &mut r.rules
}

fn exact_spaces(spaces: &[u64]) -> AuthzSpaceValues {
    AuthzSpaceValues {
        values: spaces.iter().copied().map(SpaceNumber).collect(),
    }
}

fn all_users(excluding: Vec<u64>) -> AuthzGrantUsers {
    AuthzGrantUsers::AuthzAllUsers(AuthzAllUsers { excluding })
}

fn secret_grant(user: u64, permissions: Vec<AuthzSecretPermission>) -> AuthzGrant {
    grant_of(
        0,
        user,
        vec![AuthzRule {
            effect: allow(),
            kind: AuthzRuleKind::AuthzSecretRule(AuthzSecretRule {
                permissions,
                spaces: AuthzSecretRuleSpaces::AuthzSpaceValues(exact_spaces(&[1])),
            }),
        }],
    )
}

const ALICE: Caller = Caller::UserSession(7);
const BOB: Caller = Caller::UserSession(8);

pub(super) fn bootstrap(e: &mut Engine) -> Result<()> {
    let mut initial = vec![admin_grant(1, 9).into()];
    for (id, session, name) in [(9, 7, "alice"), (10, 8, "bob")] {
        initial.push(
            User::from(LogicalUser {
                id,
                name: Some(NonEmptyString(name.into())),
                email: None,
                web_authn_id: vec![id as u8],
                password_hash: None,
                status: UserStatus::Active,
                invite: None,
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
                expires_at: 100,
                revoked_at: None,
            })
            .into(),
        );
    }
    e.bootstrap_access(0, initial)?;
    e.commit(&mut Log::default())?;
    Ok(())
}

fn bob(changes: Vec<Mutation>) -> Operation {
    let mut request = op(changes);
    request.header.author = 10;
    request.header.session = Some(EventHeaderSession::UserSessionId(8));
    request
}

pub(super) fn space_grant(user: u64) -> AuthzGrant {
    grant_of(
        0,
        user,
        vec![AuthzRule {
            effect: allow(),
            kind: AuthzRuleKind::AuthzSpaceRule(AuthzSpaceRule {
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
    let mut forged = bob(vec![create("web")]);
    forged.header.author = 9;
    assert!(matches!(e.submit(1, BOB, forged), Err(Error::Denied)));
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
fn grants_follow_the_operation_block_and_rebuilt_index() -> Result<()> {
    let (file, mut e) = File::create("auth-staging");
    bootstrap(&mut e)?;
    let attempt = || bob(vec![create("web")]);
    let give = || op(vec![Mutation::Create(space_grant(10).into())]);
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
    e.submit(3, BOB, attempt())?;
    assert!(matches!(
        e.submit(3, BOB, bob(vec![Mutation::Create(space_grant(10).into())])),
        Err(Error::Denied)
    ));
    let mut disabled = space_grant(10);
    disabled.id = 2;
    disabled.disabled = true;
    e.submit(3, ALICE, op(vec![update(disabled, 2)]))?;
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
        entity_type: EntityType::AuthzGrant,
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
    let mut broad = space_grant(10);
    broad.users = all_users(vec![10]);
    e.submit(1, ALICE, op(vec![Mutation::Create(broad.clone().into())]))?;
    assert!(matches!(
        e.submit(1, BOB, bob(vec![create("web")])),
        Err(Error::Denied)
    ));
    broad.id = 2;
    broad.users = all_users(vec![]);
    e.submit(1, ALICE, op(vec![update(broad, 2)]))?;
    e.submit(1, BOB, bob(vec![create("web")]))?;
    let mut deny = space_grant(10);
    rules_mut(&mut deny)[0].effect = AuthzRuleEffect::AuthzDeny(AuthzDeny {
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
    let scoped = |scope| AuthzTemplateRule {
        kind: AuthzTemplateRuleKind::AuthzDeploymentTemplateRule(AuthzDeploymentTemplateRule {
            permissions: vec![AuthzDeploymentPermission::View],
            scope,
        }),
        ..template_rule()
    };
    let mut template = AuthzGrantTemplate {
        id: 0,
        name: Identifier("delegate".into()),
        builtin: false,
        spec: AuthzGrantTemplateSpec {
            rules: vec![
                template_rule(),
                AuthzTemplateRule {
                    kind: AuthzTemplateRuleKind::AuthzSpaceRule(AuthzSpaceRule {
                        permissions: vec![AuthzSpacePermission::Manage],
                    }),
                    ..template_rule()
                },
                scoped(AuthzDeploymentTemplateRuleScope::AuthzArgument(
                    AuthzArgument {
                        argument_id: PositiveU32(1),
                    },
                )),
            ],
            arguments: vec![AuthzTemplateArgument {
                id: PositiveU32(1),
                name: Identifier("spaces".into()),
                kind: AuthzArgumentKind::Space,
            }],
        },
    };
    let created = e.submit(
        1,
        ALICE,
        op(vec![
            create("default"),
            Mutation::Create(template.clone().into()),
        ]),
    )?;
    template.id = created[1].entity_id;
    let mut grant = admin_grant(1, 10);
    grant.grant = AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
        template_id: template.id,
        args: vec![AuthzArgumentBinding {
            argument_id: PositiveU32(1),
            values: AuthzArgumentBindingValues::AuthzSpaceValues(AuthzSpaceValues {
                values: vec![SpaceNumber(created[0].entity_id)],
            }),
        }],
    });
    e.submit(1, ALICE, op(vec![update(grant, 2)]))?;
    let mut invalid = template.clone();
    invalid.spec.rules[2] = scoped(AuthzDeploymentTemplateRuleScope::AuthzSpaceValues(
        exact_spaces(&[1]),
    ));
    invalid.spec.arguments.clear();
    assert!(matches!(
        e.submit(1, BOB, bob(vec![update(invalid, 2)])),
        Err(Error::Law(
            &law::AUTHZ_TEMPLATE_GRANT_EVERY_BINDING_DECLARED
        ))
    ));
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
    });
    e.write(1, |w| fixture(w, vec![Mutation::Create(agent.into())]))?;
    let caller = Caller::AgentSession(7);
    let agent_create = |name| {
        let mut request = op(vec![create(name)]);
        request.header.session = Some(EventHeaderSession::AgentSessionId(7));
        request
    };
    assert!(matches!(
        e.submit(2, caller, agent_create("web")),
        Err(Error::Denied)
    ));
    let mut grant = space_grant(9);
    rules_mut(&mut grant)[0].effect = AuthzRuleEffect::AuthzAllow(AuthzAllow {
        delegation_allowed: true,
    });
    e.submit(2, ALICE, op(vec![Mutation::Create(grant.clone().into())]))?;
    e.submit(2, caller, agent_create("web"))?;
    rules_mut(&mut grant)[0].effect = AuthzRuleEffect::AuthzDeny(AuthzDeny {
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
                Mutation::Create(node().into()),
                Mutation::Create(config().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(
                    ServiceAccount {
                        id: 1,
                        name: Label("worker".into()),
                    }
                    .into(),
                ),
            ],
        )
    })?;
    let mut d = crate::tests::deployment(0, 1, 1);
    d.unredacted.spec.as_container_mut().service_account = Some(1);
    let mut all = space_grant(9);
    all.users = all_users(vec![]);
    e.submit(
        1,
        ALICE,
        op(vec![
            Mutation::Create(d.into()),
            Mutation::Create(all.into()),
        ]),
    )?;
    let instance = InstanceSession::from(LogicalInstanceSession {
        signing_public_key: None,
        id: 0,
        instance_id: 2,
        node_id: 1,
        service_account_id: 1,
        secret_hash: [1; 32],
    });
    let create_session = |account| {
        let mut request = op(vec![Mutation::Create(
            InstanceSession::from(LogicalInstanceSession {
                signing_public_key: None,
                service_account_id: account,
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
        let mut request = op(vec![create("worker")]);
        request.header.author_kind = AuthorKind::ServiceAccount;
        request.header.author = 1;
        request.header.session = Some(EventHeaderSession::InstanceSessionId(1));
        request
    };
    assert!(matches!(e.submit(2, caller, request()), Err(Error::Denied)));
    let mut grant = space_grant(9);
    grant.users = AuthzGrantUsers::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
        service_accounts: vec![1],
    });
    e.submit(2, ALICE, op(vec![Mutation::Create(grant.into())]))?;
    e.submit(2, caller, request())?;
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
    placement.state = InstanceTarget::Finalized;
    placement.ending = Some(InstanceEnding::Confirmed);
    e.write(5, |w| fixture(w, vec![w.put(placement)?]))?;
    e.commit(&mut Log::default())?;
    assert!(matches!(e.session_identity(caller, 6), Err(Error::Denied)));
    Ok(())
}

#[test]
fn secret_creation_is_authorized_before_the_sealer_runs() -> Result<()> {
    use AuthzSecretPermission::*;
    let (_file, mut e) = File::create("auth-secret");
    bootstrap(&mut e)?;
    e.submit(1, ALICE, op(vec![create("default")]))?;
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
            key: FileName("key".into()),
            directory_id: None,
            value: Some(NonEmptyBytes(vec![4])),
            sealed: None,
        });
        let mut request = bob(vec![Mutation::Create(secret.into())]);
        request.header.operation_id = submission::SECRET_VALUE;
        request
    };
    assert!(matches!(
        e.submit_secret(2, BOB, request(), |_, _| unreachable!()),
        Err(Error::Denied)
    ));
    e.submit(
        2,
        ALICE,
        op(vec![Mutation::Create(secret_grant(10, vec![Write]).into())]),
    )?;
    e.submit_secret(2, BOB, request(), |id, bytes| {
        assert_eq!(id, 1);
        assert_eq!(bytes, &[4]);
        Ok(crate::tests::content(Some(SpaceNumber(1))))
    })?;
    Ok(())
}

#[test]
fn the_admin_approves_the_invited_user_and_issues_their_grant_together() -> Result<()> {
    let (_file, mut e) = File::create("auth-approval");
    bootstrap(&mut e)?;
    let link = || Mutation::Create(invites::user_link().into());
    assert!(matches!(
        e.submit(1, BOB, bob(vec![link()])),
        Err(Error::Denied)
    ));
    e.submit(1, ALICE, op(vec![link()]))?;
    let id = e.submit(2, Caller::UserInvite(1), invites::accept("Lee"))?[0].entity_id;
    let decision = || {
        let mut user = invites::invited("Lee");
        user.unredacted.id = id;
        user.unredacted.status = UserStatus::Active;
        user.redacted.password_hash = None;
        user.redacted.web_authn_id.clear();
        vec![update(user, 2), Mutation::Create(space_grant(id).into())]
    };
    let mut unauthorized = bob(decision());
    unauthorized.header.operation_id = submission::USER_APPROVAL;
    assert!(matches!(e.submit(3, BOB, unauthorized), Err(Error::Denied)));
    let mut approve = op(decision());
    approve.header.operation_id = submission::USER_APPROVAL;
    let accepted = e.submit(3, ALICE, approve)?;
    let block = e.commit(&mut Log::default())?.unwrap();
    let events = block.core.unwrap().events;
    let approval = events.last().unwrap();
    assert_eq!(approval.header.author, 9);
    assert_eq!(approval.mutations.len(), 2);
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
        .latest::<AuthzGrant>(accepted[1].entity_id)?
        .unwrap()
        .value
        .unwrap();
    assert_eq!(
        grant.users,
        AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: vec![id] })
    );
    Ok(())
}

#[test]
fn settings_cannot_use_the_cluster_private_key_as_a_credential() -> Result<()> {
    let (_file, mut e) = File::create("internal-settings");
    bootstrap(&mut e)?;
    e.bootstrap_cluster(1, node(), true, |_, _| {
        Ok(SecretSealed::PrimarySealed(PrimarySealed {
            master_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![9]),
            nonce: NonEmptyBytes(vec![3]),
        }))
    })?;
    e.commit(&mut Log::default())?;
    let (secret_id, _) = e.cluster_secret(crate::cluster::Slot::CaKey)?;
    let mut settings = config();
    settings.unredacted.settings.repo.github_token = Some(SecretRef {
        secret_id,
        version: PositiveU32(1),
    });
    assert!(matches!(
        e.write(2, |w| fixture(w, vec![Mutation::Create(settings.into())])),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn github_query_uses_committed_access_and_the_configured_secret_version() -> Result<()> {
    let (_file, mut e) = File::create("github-query");
    bootstrap(&mut e)?;
    let query = Query::GithubCheckTokenUsage;
    e.submit(1, ALICE, op(vec![create("default")]))?;
    assert!(matches!(e.query(1, ALICE, query), Err(Error::Denied)));
    e.commit(&mut Log::default())?;
    assert!(matches!(
        e.query(1, ALICE, query)?,
        QueryReply::GithubToken(None)
    ));
    let secret = Secret::from(LogicalSecret {
        id: 0,
        space_id: None,
        key: FileName("repo".into()),
        directory_id: None,
        value: Some(NonEmptyBytes(vec![4])),
        sealed: None,
    });
    let mut request = op(vec![Mutation::Create(secret.clone().into())]);
    request.header.operation_id = submission::SECRET_VALUE;
    let sealed = SecretSealed::PrimarySealed(PrimarySealed {
        master_key_version: PositiveU32(1),
        ciphertext: NonEmptyBytes(vec![9]),
        nonce: NonEmptyBytes(vec![3]),
    });
    e.submit_secret(2, ALICE, request, |_, _| Ok(sealed.clone()))?;
    let mut settings = config();
    settings.unredacted.settings.repo.github_token = Some(SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    });
    e.write(2, |w| fixture(w, vec![Mutation::Create(settings.into())]))?;
    e.commit(&mut Log::default())?;
    // Rotating the secret leaves the repository pinned to version one.
    let mut rotation = op(vec![update(
        Secret::from(LogicalSecret {
            id: 1,
            ..LogicalSecret::try_from(secret).unwrap()
        }),
        2,
    )]);
    rotation.header.operation_id = submission::SECRET_VALUE;
    e.submit_secret(3, ALICE, rotation, |_, _| {
        Ok(SecretSealed::PrimarySealed(PrimarySealed {
            ciphertext: NonEmptyBytes(vec![10]),
            master_key_version: PositiveU32(1),
            nonce: NonEmptyBytes(vec![2]),
        }))
    })?;
    assert!(matches!(e.query(3, BOB, query), Err(Error::Denied)));
    e.submit(
        3,
        ALICE,
        op(vec![Mutation::Create(admin_grant(0, 10).into())]),
    )?;
    assert!(matches!(e.query(3, BOB, query), Err(Error::Denied)));
    e.commit(&mut Log::default())?;
    assert!(matches!(
        e.query(4, BOB, query)?,
        QueryReply::GithubToken(Some((1, _)))
    ));
    let mut grant = admin_grant(2, 10);
    grant.disabled = true;
    e.submit(4, ALICE, op(vec![update(grant, 2)]))?;
    assert!(matches!(
        e.query(4, BOB, query)?,
        QueryReply::GithubToken(Some((1, _)))
    ));
    e.commit(&mut Log::default())?;
    assert!(matches!(e.query(5, BOB, query), Err(Error::Denied)));
    assert!(matches!(e.query(100, ALICE, query), Err(Error::Denied)));
    assert!(
        matches!(e.query(5, ALICE, query)?, QueryReply::GithubToken(Some((1, value))) if value == sealed)
    );
    assert!(!e.has_pending_writes());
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
                Mutation::Create(node().into()),
                Mutation::Create(config().into()),
                Mutation::Create(allow_nodes().into()),
            ],
        )
    })?;
    let deployment = crate::tests::deployment(0, 1, 1);
    let id = e.submit(1, ALICE, op(vec![Mutation::Create(deployment.into())]))?[0].entity_id;
    e.commit(&mut Log::default())?;
    assert!(
        matches!(e.deployment_source(ALICE,2,id)?,ContainerSource::RemoteImage(i) if i.image.0=="nginx")
    );
    assert!(matches!(
        e.deployment_source(BOB, 2, id),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn a_verified_password_cannot_issue_a_session_against_an_edited_account() -> Result<()> {
    let (_file, mut e) = File::create("auth-revision");
    bootstrap(&mut e)?;
    let user = e.own_record(ALICE, 1)?;
    e.change_account(
        1,
        ALICE,
        account::Change::Password(user.revision, Some("hash".into())),
    )?;
    e.commit(&mut Log::default())?;
    let record = e.password_record("alice".into())?.unwrap();
    e.change_account(2, ALICE, account::Change::Rename("renamed".into()))?;
    assert!(matches!(
        e.issue_session(2, record.revision, "stale".into(), [0; 32], None),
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
    Ok(())
}

#[test]
fn a_required_passkey_closes_password_sign_in_and_decides_the_credentials_of_a_link() -> Result<()>
{
    let (_file, mut e) = File::create("auth-require-passkey");
    bootstrap(&mut e)?;
    let mut log = Log::default();
    let mut link = invites::user_link();
    link.unredacted.id = 1;
    link.unredacted.max_uses = Some(PositiveU32(4));
    let recovery = |id| {
        Mutation::Create(
            UserRecovery::from(LogicalUserRecovery {
                id,
                user_id: 10,
                link_key: "r".repeat(32),
                expires_at: 90,
                redeemed_at: None,
                revoked_at: None,
            })
            .into(),
        )
    };
    let required = |on, version| {
        let mut c = config();
        c.unredacted.settings.auth.require_passkey.value = BoolSettingValue::Bool(on);
        update(c, version)
    };
    let key = |id: u8| WebAuthnKey {
        credential_id: NonEmptyBytes(vec![id]),
        public_key: NonEmptyBytes([vec![4], vec![id; 64]].concat()),
    };
    let joining = |name: &str, password: bool| {
        let mut user = invites::invited(name);
        if !password {
            user.redacted.password_hash = None;
        }
        user.redacted.web_authn_id = name.as_bytes().to_vec();
        user
    };
    let hash = || Some(NonEmptyString("hash".into()));
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(config().into()),
                Mutation::Create(link.into()),
                recovery(1),
            ],
        )
    })?;
    let own = e.own_record(ALICE, 1)?;
    e.change_account(
        1,
        ALICE,
        account::Change::Password(own.revision, Some("hash".into())),
    )?;
    e.commit(&mut log)?;
    let own = e.own_record(ALICE, 1)?;
    e.change_account(
        1,
        ALICE,
        account::Change::Register(own.revision, key(20)),
    )?;
    e.commit(&mut log)?;

    assert!(!e.auth_policy()?.passkey_required);
    let record = e.password_record("alice".into())?.unwrap();
    assert!(matches!(
        e.accept_credentials(2, 1, joining("key", false), Some(key(21))),
        Err(Error::Denied)
    ));
    e.accept_credentials(2, 1, joining("word", true), None)?;
    assert!(matches!(
        e.replace_link_credentials(2, 1, None, Some(key(22)), |_| Ok(())),
        Err(Error::Denied)
    ));
    e.replace_link_credentials(2, 1, hash(), None, |_| Ok(()))?;

    // Alice holds a key by now, and a fixture with no control record
    // takes no unsigned write of a user with a key.
    let settings = |w: &mut WriteContext<'_>, changes| {
        let delta = w.prepare_changes(changes)?;
        w.apply(w.primary_header(submission::ENTITY_WRITES), None, delta)?;
        Ok(())
    };
    e.write(3, |w| settings(w, vec![required(true, 2), recovery(2)]))?;
    e.commit(&mut log)?;
    assert!(e.auth_policy()?.passkey_required);
    assert!(matches!(
        e.password_record("alice".into()),
        Err(Error::Denied)
    ));
    assert!(matches!(
        e.issue_session(3, record.revision, "late".into(), [0; 32], None),
        Err(Error::Denied)
    ));
    assert!(matches!(
        e.accept_credentials(3, 1, joining("late", true), None),
        Err(Error::Denied)
    ));
    e.accept_credentials(3, 1, joining("key", false), Some(key(21)))?;
    e.accept_credentials(3, 1, joining("both", true), Some(key(23)))?;
    assert!(matches!(
        e.replace_link_credentials(3, 2, hash(), None, |_| Ok(())),
        Err(Error::Denied)
    ));
    e.replace_link_credentials(3, 2, None, Some(key(22)), |_| Ok(()))?;
    assert!(matches!(
        e.change_account(3, ALICE, account::Change::DeleteKey(vec![20])),
        Err(Error::Denied)
    ));

    e.write(4, |w| settings(w, vec![required(false, 3)]))?;
    e.commit(&mut log)?;
    e.password_record("alice".into())?.unwrap();
    e.issue_session(4, record.revision, "late".into(), [0; 32], None)?;
    e.change_account(4, ALICE, account::Change::DeleteKey(vec![20]))?;
    Ok(())
}

#[test]
fn a_passkey_is_a_user_key_from_registration_to_removal() -> Result<()> {
    let (_file, mut e) = File::create("auth-passkey-user-key");
    bootstrap(&mut e)?;
    let mut log = Log::default();
    let key = |id: u8| WebAuthnKey {
        credential_id: NonEmptyBytes(vec![id]),
        public_key: NonEmptyBytes([vec![4], vec![id; 64]].concat()),
    };
    let own = e.own_record(ALICE, 1)?;
    e.change_account(
        1,
        ALICE,
        account::Change::Password(own.revision, Some("hash".into())),
    )?;
    e.commit(&mut log)?;
    let own = e.own_record(ALICE, 2)?;
    let (account, _) =
        e.change_account(2, ALICE, account::Change::Register(own.revision, key(20)))?;
    e.commit(&mut log)?;
    let [held] = account.passkeys.as_slice() else {
        panic!("one passkey")
    };
    assert_eq!((held.id.as_slice(), held.created_at), (&[20][..], 2));
    assert_eq!(held.last_used_at, None);
    assert_eq!(e.own_record(ALICE, 3)?.keys, [vec![20]]);

    let record = e.passkey_record(vec![20])?;
    let stored = record.permanent.unwrap();
    assert_eq!((stored.user_id, stored.revoked_at), (9, None));
    let Caller::UserSession(session) = e
        .issue_session(5, record.revision, "passkey".into(), [1; 32], Some(stored.id))?
        .caller
    else {
        panic!("a user session")
    };
    e.commit(&mut log)?;
    let row = e.latest::<UserSession>(session)?.unwrap().value.unwrap();
    assert_eq!(row.unredacted.user_key_id, Some(stored.id));
    assert_eq!(e.account(ALICE, 6)?.passkeys[0].last_used_at, Some(5));

    let (account, _) = e.change_account(7, ALICE, account::Change::DeleteKey(vec![20]))?;
    e.commit(&mut log)?;
    assert!(account.passkeys.is_empty());
    let revoked = e.latest::<UserKey>(stored.id)?.unwrap().value.unwrap();
    assert_eq!(revoked.revoked_at, Some(7));
    assert!(matches!(e.passkey_record(vec![20]), Err(Error::Denied)));
    assert!(matches!(
        e.issue_session(8, record.revision, "late".into(), [2; 32], Some(stored.id)),
        Err(Error::Denied)
    ));

    let own = e.own_record(ALICE, 8)?;
    e.change_account(8, ALICE, account::Change::Register(own.revision, key(21)))?;
    e.write(9, |w| {
        let link = Mutation::Create(
            UserRecovery::from(LogicalUserRecovery {
                id: 1,
                user_id: 9,
                link_key: "r".repeat(32),
                expires_at: 90,
                redeemed_at: None,
                revoked_at: None,
            })
            .into(),
        );
        let delta = w.prepare_changes(vec![link])?;
        w.apply(w.primary_header(submission::ENTITY_WRITES), None, delta)?;
        Ok(())
    })?;
    e.commit(&mut log)?;
    let second = e.passkey_record(vec![21])?.permanent.unwrap();
    e.replace_link_credentials(10, 1, Some(NonEmptyString("new".into())), None, |_| Ok(()))?;
    e.commit(&mut log)?;
    let revoked = e.latest::<UserKey>(second.id)?.unwrap().value.unwrap();
    assert_eq!(revoked.revoked_at, Some(10));
    Ok(())
}

#[test]
fn deployment_history_and_deleted_pages_observe_committed_scope() -> Result<()> {
    use DeploymentChange::{Status, Version};
    let (file, mut e) = File::create("deployment-history");
    bootstrap(&mut e)?;
    let mut grant = admin_grant(2, 10);
    for rule in rules_mut(&mut grant) {
        use AuthzRuleKind::*;
        match &mut rule.kind {
            AuthzDeploymentRule(r) => {
                r.scope = AuthzDeploymentRuleScope::AuthzSpaceValues(exact_spaces(&[1]))
            }
            AuthzSecretRule(r) => {
                r.spaces = AuthzSecretRuleSpaces::AuthzSpaceValues(exact_spaces(&[1]))
            }
            AuthzPlainValueRule(r) => {
                r.spaces = AuthzPlainValueRuleSpaces::AuthzSpaceValues(exact_spaces(&[1]))
            }
            AuthzAssetRule(r) => {
                r.spaces = AuthzAssetRuleSpaces::AuthzSpaceValues(exact_spaces(&[1]))
            }
            _ => {}
        }
    }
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
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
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
    let events = &block.core.as_ref().unwrap().events;
    assert_eq!(events.len(), 3);
    for event in events {
        assert_eq!(
            event.header.operation_id,
            datamodel::operation_id::client::RESET_NIX_STORE
        );
        assert_eq!(event.header.author, 9);
        assert_eq!(
            event.header.session,
            Some(EventHeaderSession::UserSessionId(7))
        );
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
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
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
    c.container.source = ContainerSource::RemoteImage(RemoteImage {
        image: NonEmptyString("ghcr.io/org/pkg".into()),
        version: Some(NonEmptyString("1".into())),
    });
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
    let mut config = config();
    config.unredacted.settings.repo.github_token = Some(SecretRef {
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
        key: FileName("token".into()),
        directory_id: None,
        value: None,
        sealed: Some(sealed.clone()),
    });
    let github = SecretSealed::PrimarySealed(PrimarySealed {
        master_key_version: PositiveU32(1),
        nonce: NonEmptyBytes(vec![2]),
        ciphertext: NonEmptyBytes(vec![8]),
    });
    let token = Secret::from(LogicalSecret {
        id: 2,
        space_id: None,
        sealed: Some(github.clone()),
        ..LogicalSecret::try_from(s.clone()).unwrap()
    });
    let value = PlainValue::from(LogicalPlainValue {
        id: 1,
        space_id: SpaceNumber(1),
        key: FileName("name".into()),
        directory_id: None,
        value: "v1".into(),
    });
    let file = Asset::from(LogicalAsset {
        id: 1,
        space_id: SpaceNumber(1),
        key: FileName("file".into()),
        directory_id: None,
        content_id: 1,
    });
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(s.into()),
                Mutation::Create(token.into()),
                Mutation::Create(value.clone().into()),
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
                Mutation::Create(config.into()),
                Mutation::Create(d.into()),
                Mutation::Create(i.clone().into()),
                scheduler::status(2, 1, RunningStatus::Running),
            ],
        )
    })?;
    i.state = InstanceTarget::RunDraining;
    e.write(2, |w| {
        let claim = w.claim_asset(1, header().session.as_ref())?;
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
    assert_eq!(e.node_github(1)?.unwrap().1, github);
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
    assert!(matches!(e.node_github(1), Err(Error::Denied)));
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

fn deployment_rule(
    permissions: Vec<AuthzDeploymentPermission>,
    deployments: Option<Vec<u64>>,
) -> AuthzRule {
    AuthzRule {
        effect: allow(),
        kind: AuthzRuleKind::AuthzDeploymentRule(AuthzDeploymentRule {
            permissions,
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
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(web.into()),
            ],
        )
    })?;
    let suggesting = |deployment| {
        let mut invite = super::invites::user_link();
        invite.unredacted.grants = vec![UserInviteGrants::AuthzRules(AuthzRules {
            rules: vec![deployment_rule(vec![View], Some(vec![deployment]))],
        })];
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
    revoked.unredacted.revoked_at = Some(1);
    let mut revoke = op(vec![update(revoked, 2)]);
    revoke.header.operation_id = crate::submission::VIEWED_UPDATES;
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
        key: FileName("token".into()),
        directory_id: None,
        value: None,
        sealed: Some(crate::tests::content(Some(SpaceNumber(1)))),
    });
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(token.into()),
            ],
        )
    })?;
    let give = |rules| op(vec![Mutation::Create(grant_of(0, 10, rules).into())]);
    let write = vec![
        AuthzDeploymentPermission::View,
        AuthzDeploymentPermission::Write,
    ];
    e.submit(1, ALICE, give(vec![deployment_rule(write, None)]))?;
    let pinning = || {
        let mut d = crate::tests::deployment(0, 1, 1);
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
    assert!(matches!(e.submit(1, BOB, pinning()), Err(Error::Denied)));
    e.submit(
        1,
        ALICE,
        op(vec![Mutation::Create(
            secret_grant(10, vec![AuthzSecretPermission::View]).into(),
        )]),
    )?;
    e.submit(1, BOB, pinning())?;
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
        d
    };
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(stopped(2, "web", "1").into()),
                Mutation::Create(stopped(3, "api", "1").into()),
            ],
        )
    })?;
    let give = |rules| op(vec![Mutation::Create(grant_of(0, 10, rules).into())]);
    e.submit(
        1,
        ALICE,
        give(vec![deployment_rule(vec![View, Write], Some(vec![2]))]),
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
    deny.effect = AuthzRuleEffect::AuthzDeny(AuthzDeny {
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
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(web.into()),
            ],
        )
    })?;
    let deny = |mut rule: AuthzRule| {
        rule.effect = AuthzRuleEffect::AuthzDeny(AuthzDeny {
            delegated_only: false,
        });
        rule
    };
    let secrets = |spaces| AuthzRule {
        effect: allow(),
        kind: AuthzRuleKind::AuthzSecretRule(AuthzSecretRule {
            permissions: vec![S::View],
            spaces,
        }),
    };
    let manage = || AuthzRule {
        effect: allow(),
        kind: AuthzRuleKind::AuthzSpaceRule(AuthzSpaceRule {
            permissions: vec![AuthzSpacePermission::Manage],
        }),
    };
    use AuthzSecretRuleSpaces as Spaces;
    let all_spaces = Spaces::AuthzAllSpaces(AuthzAllSpaces {});
    let listed = |spaces| Spaces::AuthzSpaceValues(exact_spaces(spaces));
    let on_web = || deployment_rule(vec![D::View], Some(vec![2]));
    for (rule, visible) in [
        (on_web(), vec![2]),
        (secrets(all_spaces), vec![1, 2, 3]),
        (deny(secrets(listed(&[3]))), vec![1, 2]),
        (deny(on_web()), vec![1, 2]),
        (deny(secrets(listed(&[2]))), vec![1]),
        (manage(), vec![1, 2, 3]),
        (deny(manage()), vec![1]),
    ] {
        e.submit(
            1,
            ALICE,
            op(vec![Mutation::Create(grant_of(0, 10, vec![rule]).into())]),
        )?;
        e.commit(&mut Log::default())?;
        let held = e.permissions(BOB, 1)?;
        let seen: Vec<u64> = (1..=3).filter(|&s| held.space_visible(s)).collect();
        assert_eq!(seen, visible);
    }
    Ok(())
}

#[test]
fn a_grant_states_each_permission_once_and_cannot_deny_access() -> Result<()> {
    use AuthzDeploymentPermission::*;
    let (_file, mut e) = File::create("auth-shape");
    bootstrap(&mut e)?;
    let give = |rules| op(vec![Mutation::Create(grant_of(0, 10, rules).into())]);
    assert!(matches!(
        e.submit(1, ALICE, give(vec![])),
        Err(Error::Law(&law::AUTHZ_RULES_RULES_NOT_EMPTY))
    ));
    for rule in [
        deployment_rule(vec![View, View], None),
        deployment_rule(vec![], None),
    ] {
        assert!(matches!(
            e.submit(1, ALICE, give(vec![rule])),
            Err(Error::Law(&law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE))
        ));
    }
    let access = |effect| AuthzRule {
        effect,
        kind: AuthzRuleKind::AuthzAccessRule(AuthzAccessRule {
            permissions: vec![AuthzAccessPermission::View],
        }),
    };
    assert!(matches!(
        e.submit(
            1,
            ALICE,
            give(vec![access(AuthzRuleEffect::AuthzDeny(AuthzDeny {
                delegated_only: true,
            }))])
        ),
        Err(Error::Law(&law::AUTHZ_RULE_CANNOT_DENY_ACCESS))
    ));
    e.submit(1, ALICE, give(vec![access(allow())]))?;
    Ok(())
}

#[test]
fn a_rule_a_template_and_a_binding_list_existing_deployments_and_service_accounts() -> Result<()> {
    use AuthzArgumentBindingValues as Values;
    use AuthzDeploymentPermission::View;
    use AuthzDeploymentTemplateRuleScope as Deployments;
    use AuthzServiceAccountTemplateRuleServiceAccounts as Accounts;
    let (_file, mut e) = File::create("auth-lists");
    bootstrap(&mut e)?;
    let mut stopped = crate::tests::deployment(2, 1, 1);
    stopped.unredacted.scheduling.running = false;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(stopped.into()),
                Mutation::Create(
                    ServiceAccount {
                        id: 1,
                        name: Label("worker".into()),
                    }
                    .into(),
                ),
            ],
        )
    })?;
    let invalid = |e: &mut Engine, request, law: &Law| match e.submit(1, ALICE, request) {
        Err(Error::Law(found)) if found == law => {}
        other => panic!("expected the refusal {law:?}, found {other:?}"),
    };
    let missing = |e: &mut Engine, request, series| match e.submit(1, ALICE, request) {
        Err(Error::Missing { series: s, id: 99 }) if s == series => {}
        other => panic!("expected a missing reference, found {other:?}"),
    };

    let account_rule = |service_accounts: Option<Vec<u64>>| AuthzRule {
        effect: allow(),
        kind: AuthzRuleKind::AuthzServiceAccountRule(AuthzServiceAccountRule {
            permissions: vec![AuthzServiceAccountPermission::View],
            service_accounts: match service_accounts {
                Some(values) => AuthzServiceAccountRuleServiceAccounts::AuthzServiceAccountValues(
                    AuthzServiceAccountValues { values },
                ),
                None => AuthzServiceAccountRuleServiceAccounts::AuthzAllServiceAccounts(
                    AuthzAllServiceAccounts {},
                ),
            },
        }),
    };
    let give = |rule| op(vec![Mutation::Create(grant_of(0, 10, vec![rule]).into())]);
    invalid(
        &mut e,
        give(deployment_rule(vec![View], Some(vec![]))),
        &law::AUTHZ_DEPLOYMENT_VALUES_VALUES_NOT_EMPTY,
    );
    invalid(
        &mut e,
        give(account_rule(Some(vec![]))),
        &law::AUTHZ_SERVICE_ACCOUNT_VALUES_VALUES_NOT_EMPTY,
    );
    missing(
        &mut e,
        give(deployment_rule(vec![View], Some(vec![2, 99]))),
        DEPLOYMENT,
    );
    missing(
        &mut e,
        give(account_rule(Some(vec![1, 99]))),
        SERVICE_ACCOUNT,
    );
    e.submit(
        1,
        ALICE,
        give(deployment_rule(vec![View], Some(vec![2, 2]))),
    )?;
    e.submit(1, ALICE, give(account_rule(Some(vec![1]))))?;
    e.submit(1, ALICE, give(account_rule(None)))?;

    let template = |name: &str, kind, argument: Option<AuthzArgumentKind>| {
        op(vec![Mutation::Create(
            AuthzGrantTemplate {
                id: 0,
                name: Identifier(name.into()),
                builtin: false,
                spec: AuthzGrantTemplateSpec {
                    arguments: argument
                        .map(|kind| AuthzTemplateArgument {
                            id: PositiveU32(1),
                            name: Identifier("target".into()),
                            kind,
                        })
                        .into_iter()
                        .collect(),
                    rules: vec![AuthzTemplateRule {
                        kind,
                        ..template_rule()
                    }],
                },
            }
            .into(),
        )])
    };
    let on_deployments = |permissions, deployments| {
        AuthzTemplateRuleKind::AuthzDeploymentTemplateRule(AuthzDeploymentTemplateRule {
            permissions,
            scope: deployments,
        })
    };
    let on_accounts = |service_accounts| {
        AuthzTemplateRuleKind::AuthzServiceAccountTemplateRule(AuthzServiceAccountTemplateRule {
            permissions: vec![AuthzServiceAccountPermission::View],
            service_accounts,
        })
    };
    let deployments = |values| Deployments::AuthzDeploymentValues(AuthzDeploymentValues { values });
    let accounts =
        |values| Accounts::AuthzServiceAccountValues(AuthzServiceAccountValues { values });
    let argument = || AuthzArgument {
        argument_id: PositiveU32(1),
    };
    for permissions in [vec![], vec![View, View]] {
        invalid(
            &mut e,
            template(
                "fixed",
                on_deployments(permissions, deployments(vec![2])),
                None,
            ),
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        );
    }
    invalid(
        &mut e,
        template(
            "fixed",
            on_deployments(vec![View], deployments(vec![])),
            None,
        ),
        &law::AUTHZ_DEPLOYMENT_VALUES_VALUES_NOT_EMPTY,
    );
    invalid(
        &mut e,
        template("fixed", on_accounts(accounts(vec![])), None),
        &law::AUTHZ_SERVICE_ACCOUNT_VALUES_VALUES_NOT_EMPTY,
    );
    missing(
        &mut e,
        template(
            "fixed",
            on_deployments(vec![View], deployments(vec![99])),
            None,
        ),
        DEPLOYMENT,
    );
    missing(
        &mut e,
        template("fixed", on_accounts(accounts(vec![99])), None),
        SERVICE_ACCOUNT,
    );
    e.submit(
        1,
        ALICE,
        template(
            "fixed_deployments",
            on_deployments(vec![View], deployments(vec![2, 2])),
            None,
        ),
    )?;
    e.submit(
        1,
        ALICE,
        template("fixed_accounts", on_accounts(accounts(vec![1])), None),
    )?;

    let by_deployment = e.submit(
        1,
        ALICE,
        template(
            "by_deployment",
            on_deployments(vec![View], Deployments::AuthzArgument(argument())),
            Some(AuthzArgumentKind::Deployment),
        ),
    )?[0]
        .entity_id;
    let by_account = e.submit(
        1,
        ALICE,
        template(
            "by_account",
            on_accounts(Accounts::AuthzArgument(argument())),
            Some(AuthzArgumentKind::ServiceAccount),
        ),
    )?[0]
        .entity_id;
    let bound = |template_id, values| {
        let mut grant = grant_of(0, 10, vec![]);
        grant.grant = AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
            template_id,
            args: vec![AuthzArgumentBinding {
                argument_id: PositiveU32(1),
                values,
            }],
        });
        op(vec![Mutation::Create(grant.into())])
    };
    let to_deployments = |values| Values::AuthzDeploymentValues(AuthzDeploymentValues { values });
    let to_accounts =
        |values| Values::AuthzServiceAccountValues(AuthzServiceAccountValues { values });
    invalid(
        &mut e,
        bound(by_deployment, to_deployments(vec![])),
        &law::AUTHZ_DEPLOYMENT_VALUES_VALUES_NOT_EMPTY,
    );
    invalid(
        &mut e,
        bound(by_account, to_accounts(vec![])),
        &law::AUTHZ_SERVICE_ACCOUNT_VALUES_VALUES_NOT_EMPTY,
    );
    missing(
        &mut e,
        bound(by_deployment, to_deployments(vec![99])),
        DEPLOYMENT,
    );
    missing(
        &mut e,
        bound(by_account, to_accounts(vec![99])),
        SERVICE_ACCOUNT,
    );
    e.submit(1, ALICE, bound(by_deployment, to_deployments(vec![2, 2])))?;
    e.submit(1, ALICE, bound(by_account, to_accounts(vec![1])))?;
    Ok(())
}

#[test]
fn a_template_argument_scopes_rules_of_its_kind_alone() -> Result<()> {
    let (_file, mut e) = File::create("auth-arguments");
    bootstrap(&mut e)?;
    let argument = || AuthzArgument {
        argument_id: PositiveU32(1),
    };
    let template = |kind, rules| AuthzGrantTemplate {
        id: 0,
        name: Identifier("scoped".into()),
        builtin: false,
        spec: AuthzGrantTemplateSpec {
            arguments: vec![AuthzTemplateArgument {
                id: PositiveU32(1),
                name: Identifier("target".into()),
                kind,
            }],
            rules,
        },
    };
    let in_space = || AuthzTemplateRule {
        kind: AuthzTemplateRuleKind::AuthzSecretTemplateRule(AuthzSecretTemplateRule {
            permissions: vec![AuthzSecretPermission::View],
            spaces: AuthzSecretTemplateRuleSpaces::AuthzArgument(argument()),
        }),
        ..template_rule()
    };
    let on_deployments = || AuthzTemplateRule {
        kind: AuthzTemplateRuleKind::AuthzDeploymentTemplateRule(AuthzDeploymentTemplateRule {
            permissions: vec![AuthzDeploymentPermission::View],
            scope: AuthzDeploymentTemplateRuleScope::AuthzArgument(argument()),
        }),
        ..template_rule()
    };
    let submit = |e: &mut Engine, t: AuthzGrantTemplate| {
        e.submit(
            1,
            ALICE,
            op(vec![create("default"), Mutation::Create(t.into())]),
        )
    };
    for (kind, rules) in [
        (AuthzArgumentKind::Deployment, vec![in_space()]),
        (AuthzArgumentKind::ServiceAccount, vec![on_deployments()]),
        (
            AuthzArgumentKind::Deployment,
            vec![in_space(), on_deployments()],
        ),
    ] {
        assert!(matches!(
            submit(&mut e, template(kind, rules)),
            Err(Error::Law(
                &law::AUTHZ_GRANT_TEMPLATE_SPEC_ARGUMENTS_DECLARED
            ))
        ));
    }
    assert!(matches!(
        submit(
            &mut e,
            template(AuthzArgumentKind::Space, vec![template_rule()])
        ),
        Err(Error::Law(&law::AUTHZ_GRANT_TEMPLATE_SPEC_ARGUMENTS_USED))
    ));
    submit(
        &mut e,
        template(AuthzArgumentKind::Space, vec![in_space(), on_deployments()]),
    )?;
    let mut by_deployment = template(AuthzArgumentKind::Deployment, vec![on_deployments()]);
    by_deployment.name = Identifier("by_deployment".into());
    e.submit(1, ALICE, op(vec![Mutation::Create(by_deployment.into())]))
        .map(|_| ())
}

#[test]
fn network_policies_are_held_for_the_cluster_with_view_and_manage() -> Result<()> {
    use AuthzNetworkPolicyPermission::*;
    let (_file, mut e) = File::create("auth-network-policy");
    bootstrap(&mut e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(space(2, "apps").into()),
                Mutation::Create(space(3, "other").into()),
            ],
        )
    })?;
    let policy = |id, source| NetworkPolicy {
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
            grant_of(
                0,
                10,
                vec![AuthzRule {
                    effect: allow(),
                    kind: AuthzRuleKind::AuthzNetworkPolicyRule(AuthzNetworkPolicyRule {
                        permissions,
                    }),
                }],
            )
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
            entity_type: EntityType::AuthzGrant,
            id: 2,
            version: 2,
        },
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
fn a_system_secret_is_under_the_permissions_of_the_cluster() -> Result<()> {
    use AuthzSecretPermission::*;
    let (_file, mut e) = File::create("auth-system-secret");
    bootstrap(&mut e)?;
    let internal = Secret::from(LogicalSecret {
        id: 1,
        space_id: None,
        key: FileName("internal.cluster.ca.key".into()),
        directory_id: None,
        value: None,
        sealed: Some(SecretSealed::PrimarySealed(PrimarySealed {
            master_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![9]),
            nonce: NonEmptyBytes(vec![3]),
        })),
    });
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(internal.into()),
            ],
        )
    })?;
    let internal = 1;
    let secrets = |spaces| {
        op(vec![Mutation::Create(
            grant_of(
                0,
                10,
                vec![AuthzRule {
                    effect: allow(),
                    kind: AuthzRuleKind::AuthzSecretRule(AuthzSecretRule {
                        permissions: vec![View, Reveal, Write, Delete],
                        spaces,
                    }),
                }],
            )
            .into(),
        )])
    };
    assert!(matches!(
        e.submit(
            1,
            ALICE,
            secrets(AuthzSecretRuleSpaces::AuthzSpaceValues(exact_spaces(&[])))
        ),
        Err(Error::Law(&law::AUTHZ_SPACE_VALUES_VALUES_NOT_EMPTY))
    ));
    e.submit(
        1,
        ALICE,
        secrets(AuthzSecretRuleSpaces::AuthzAllSpaces(AuthzAllSpaces {})),
    )?;
    let request = |space: Option<u64>, directory_id| {
        let secret = Secret::from(LogicalSecret {
            id: 0,
            space_id: space.map(SpaceNumber),
            key: FileName("key".into()),
            directory_id,
            value: Some(NonEmptyBytes(vec![4])),
            sealed: None,
        });
        let mut request = bob(vec![Mutation::Create(secret.into())]);
        request.header.operation_id = submission::SECRET_VALUE;
        request
    };
    let seal = |_: u64, _: &[u8]| {
        Ok(SecretSealed::PrimarySealed(PrimarySealed {
            master_key_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![9]),
            nonce: NonEmptyBytes(vec![3]),
        }))
    };
    assert!(matches!(
        e.submit_secret(2, BOB, request(None, None), |_, _| unreachable!()),
        Err(Error::Denied)
    ));
    let ordinary = e.submit_secret(2, BOB, request(Some(1), None), |_, _| {
        Ok(crate::tests::content(Some(SpaceNumber(1))))
    })?[0]
        .entity_id;
    let cluster = |permissions| {
        op(vec![Mutation::Create(
            grant_of(
                0,
                10,
                vec![AuthzRule {
                    effect: allow(),
                    kind: AuthzRuleKind::AuthzClusterRule(AuthzClusterRule { permissions }),
                }],
            )
            .into(),
        )])
    };
    e.submit(2, ALICE, cluster(vec![AuthzClusterPermission::Configure]))?;
    assert!(matches!(
        e.submit_secret(2, BOB, request(None, Some(1)), seal),
        Err(Error::Law(&law::SECRET_SYSTEM_SECRET_HAS_NO_DIRECTORY))
    ));
    let system = e.submit_secret(2, BOB, request(None, None), seal)?[0].entity_id;
    let removed = |id, version| {
        bob(vec![Mutation::Delete {
            entity_type: EntityType::Secret,
            id,
            version,
        }])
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
    use AuthzAccessPermission as A;
    use AuthzClusterPermission as C;
    let (_file, mut e) = File::create("auth-view-with-write");
    bootstrap(&mut e)?;
    e.write(1, |w| fixture(w, vec![Mutation::Create(config().into())]))?;
    let access = |permissions| AuthzRule {
        effect: allow(),
        kind: AuthzRuleKind::AuthzAccessRule(AuthzAccessRule { permissions }),
    };
    let cluster = |permissions| AuthzRule {
        effect: allow(),
        kind: AuthzRuleKind::AuthzClusterRule(AuthzClusterRule { permissions }),
    };
    let give = |rules| op(vec![Mutation::Create(grant_of(0, 10, rules).into())]);
    e.submit(
        1,
        ALICE,
        give(vec![access(vec![A::Write]), cluster(vec![C::Configure])]),
    )?;
    let viewer = |id, permissions| grant_of(id, 9, vec![cluster(permissions)]);
    let made = e.submit(
        1,
        BOB,
        bob(vec![Mutation::Create(viewer(0, vec![C::View]).into())]),
    )?[0]
        .entity_id;
    let edited = || bob(vec![update(viewer(made, vec![C::View, C::Configure]), 2)]);
    let removed = |version| {
        bob(vec![Mutation::Delete {
            entity_type: EntityType::AuthzGrant,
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
        key: FileName("tls".into()),
        directory_id: None,
        value: None,
        sealed: Some(crate::tests::content(Some(SpaceNumber(1)))),
    });
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(domain_policy(1).into()),
                Mutation::Create(token.into()),
                Mutation::Create(crate::tests::deployment(2, 1, 1).into()),
                Mutation::Create(api.into()),
            ],
        )
    })?;
    let grant = |perms, ids| {
        op(vec![Mutation::Create(
            grant_of(0, 10, vec![deployment_rule(perms, Some(ids))]).into(),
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
            entity_type: EntityType::AuthzGrant,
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
