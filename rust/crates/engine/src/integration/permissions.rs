use super::*;
use AuthzEntityKind as Kind;
use AuthzVerb as Verb;

fn allow() -> AuthzRuleEffect {
    AuthzRuleEffect::AuthzAllow(AuthzAllow {
        delegation_allowed: false,
    })
}

fn selector() -> AuthzSelector {
    AuthzSelector {
        permissions: AuthzPermissionSelector {
            exact_verbs: None,
            all_verbs_excluding: Some(vec![]),
        },
        spaces: AuthzSpaceSelector {
            exact_spaces: None,
            all_spaces_excluding: Some(vec![]),
        },
        entity_types: AuthzEntityTypeSelector {
            exact_entity_types: None,
            all_entity_types_excluding: Some(vec![]),
        },
        entity_refs: AuthzEntityRefSelector {
            exact_entity_refs: None,
            all_entity_refs_excluding: Some(vec![]),
        },
    }
}

pub(super) fn template_rule() -> AuthzTemplateRule {
    let s = selector();
    AuthzTemplateRule {
        effect: AuthzTemplateRuleEffect::AuthzAllow(AuthzAllow {
            delegation_allowed: false,
        }),
        selector: AuthzTemplateSelector {
            permissions: AuthzTemplateSelectorPermissions::AuthzPermissionSelector(s.permissions),
            spaces: AuthzTemplateSelectorSpaces::AuthzSpaceSelector(s.spaces),
            entity_types: AuthzTemplateSelectorEntityTypes::AuthzEntityTypeSelector(s.entity_types),
            entity_refs: AuthzTemplateSelectorEntityRefs::AuthzEntityRefSelector(s.entity_refs),
        },
    }
}

pub(super) fn admin_grant(id: u64, user: u64) -> AuthzGrant {
    AuthzGrant {
        id,
        name: None,
        disabled: false,
        builtin: AuthzGrantBuiltin::None,
        users: AuthzUserSelector {
            exact_users: Some(vec![user]),
            all_users_excluding: None,
            exact_service_accounts: None,
        },
        grant: AuthzGrantGrant::AuthzRule(AuthzRule {
            effect: allow(),
            selector: selector(),
        }),
    }
}

const ALICE: Caller = Caller::UserSession(7);
const BOB: Caller = Caller::UserSession(8);

pub(super) fn bootstrap(e: &mut Engine) -> Result<()> {
    let mut initial = vec![admin_grant(1, 9).into()];
    for (id, session, name) in [(9, 7, "alice"), (10, 8, "bob")] {
        initial.push(
            User {
                id,
                name: Some(NonEmptyString(name.into())),
                email: None,
                authentication: UserAuthentication {
                    web_authn_id: vec![id as u8],
                    credentials: vec![],
                },
                password_hash: None,
                status: UserStatus::Active,
                invite: None,
            }
            .into(),
        );
        initial.push(
            UserSession {
                id: session,
                user_id: id,
                session_id: NonEmptyString(name.into()),
                token_hash: Some(NonEmptyBytes(vec![id as u8])),
                requesting_address: "local".into(),
                user_agent: "client".into(),
                expires_at: 100,
                revoked_at: None,
            }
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

fn space_grant(user: u64) -> AuthzGrant {
    let mut grant = admin_grant(0, user);
    let AuthzGrantGrant::AuthzRule(rule) = &mut grant.grant else {
        unreachable!()
    };
    rule.selector.entity_types = AuthzEntityTypeSelector {
        exact_entity_types: Some(vec![Kind::Space]),
        all_entity_types_excluding: None,
    };
    rule.selector.permissions = AuthzPermissionSelector {
        exact_verbs: Some(vec![Verb::Create]),
        all_verbs_excluding: None,
    };
    grant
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
    assert!(bootstrap(&mut e).is_err());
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
        e.submit(3, BOB, bob(vec![rename(1, "renamed", 2)])),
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
        Err(Error::Invalid(
            "cannot remove the last cluster administrator"
        ))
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
    broad.users.exact_users = None;
    broad.users.all_users_excluding = Some(vec![10]);
    e.submit(1, ALICE, op(vec![Mutation::Create(broad.clone().into())]))?;
    assert!(matches!(
        e.submit(1, BOB, bob(vec![create("web")])),
        Err(Error::Denied)
    ));
    broad.id = 2;
    broad.users.all_users_excluding = Some(vec![]);
    e.submit(1, ALICE, op(vec![update(broad, 2)]))?;
    e.submit(1, BOB, bob(vec![create("web")]))?;
    let mut deny = space_grant(10);
    let AuthzGrantGrant::AuthzRule(rule) = &mut deny.grant else {
        unreachable!()
    };
    rule.effect = AuthzRuleEffect::AuthzDeny(AuthzDeny {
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
    let mut rule = template_rule();
    rule.selector.permissions = AuthzTemplateSelectorPermissions::AuthzArgument(AuthzArgument {
        argument_id: PositiveU32(1),
    });
    let mut template = AuthzGrantTemplate {
        id: 0,
        name: Identifier("delegate".into()),
        builtin: false,
        spec: AuthzGrantTemplateSpec {
            rules: vec![rule],
            arguments: vec![AuthzTemplateArgument {
                id: PositiveU32(1),
                name: Identifier("verbs".into()),
                kind: AuthzArgumentKind::Permission,
            }],
        },
    };
    let mut grant = admin_grant(1, 10);
    grant.grant = AuthzGrantGrant::AuthzTemplateGrant(AuthzTemplateGrant {
        template_id: 1,
        args: vec![AuthzArgumentBinding {
            argument_id: PositiveU32(1),
            values: AuthzArgumentBindingValues::AuthzPermissionValues(AuthzPermissionValues {
                values: vec![Verb::Create, Verb::Update],
            }),
        }],
    });
    e.submit(
        1,
        ALICE,
        op(vec![
            Mutation::Create(template.clone().into()),
            update(grant, 2),
        ]),
    )?;
    template.id = 1;
    let mut invalid = template.clone();
    invalid.spec.rules[0] = template_rule();
    invalid.spec.arguments.clear();
    assert!(matches!(
        e.submit(1, BOB, bob(vec![update(invalid, 2)])),
        Err(Error::Invalid("wrong number of template bindings"))
    ));
    template.spec.rules[0].selector.entity_types =
        AuthzTemplateSelectorEntityTypes::AuthzEntityTypeSelector(AuthzEntityTypeSelector {
            exact_entity_types: Some(vec![Kind::Space]),
            all_entity_types_excluding: None,
        });
    assert!(matches!(
        e.submit(1, BOB, bob(vec![update(template, 2)])),
        Err(Error::Invalid(
            "cannot remove the last cluster administrator"
        ))
    ));
    e.submit(1, BOB, bob(vec![create("web")]))?;
    Ok(())
}

#[test]
fn delegation_requires_an_explicit_allow_and_honours_agent_only_denies() -> Result<()> {
    let (_file, mut e) = File::create("auth-delegate");
    bootstrap(&mut e)?;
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
    let AuthzGrantGrant::AuthzRule(rule) = &mut grant.grant else {
        unreachable!()
    };
    rule.effect = AuthzRuleEffect::AuthzAllow(AuthzAllow {
        delegation_allowed: true,
    });
    e.submit(2, ALICE, op(vec![Mutation::Create(grant.clone().into())]))?;
    e.submit(2, caller, agent_create("web"))?;
    let AuthzGrantGrant::AuthzRule(rule) = &mut grant.grant else {
        unreachable!()
    };
    rule.effect = AuthzRuleEffect::AuthzDeny(AuthzDeny {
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
    d.spec.service_account = Some(1);
    let mut all = space_grant(9);
    all.users.exact_users = None;
    all.users.all_users_excluding = Some(vec![]);
    e.submit(
        1,
        ALICE,
        op(vec![
            Mutation::Create(d.into()),
            Mutation::Create(all.into()),
        ]),
    )?;
    let instance = InstanceSession {
        id: 0,
        instance_id: 2,
        node_id: 1,
        service_account_id: 1,
        secret_hash: [1; 32],
    };
    let create_session = |account| {
        let mut request = op(vec![Mutation::Create(
            InstanceSession {
                service_account_id: account,
                ..instance.clone()
            }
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
    grant.users.exact_users = None;
    grant.users.exact_service_accounts = Some(vec![1]);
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
fn secret_creation_requires_reveal_before_the_sealer_runs() -> Result<()> {
    let (_file, mut e) = File::create("auth-secret");
    bootstrap(&mut e)?;
    let mut grant = space_grant(10);
    let AuthzGrantGrant::AuthzRule(rule) = &mut grant.grant else {
        unreachable!()
    };
    rule.selector.entity_types.exact_entity_types = Some(vec![Kind::Secret]);
    e.submit(
        1,
        ALICE,
        op(vec![
            create("default"),
            Mutation::Create(grant.clone().into()),
        ]),
    )?;
    let request = || {
        let secret = Secret {
            id: 0,
            space_id: SpaceNumber(1),
            fs: SecretFs {
                key: FileName("key".into()),
                directory_id: None,
            },
            value: Some(NonEmptyBytes(vec![4])),
            sealed: None,
        };
        let mut request = bob(vec![Mutation::Create(secret.into())]);
        request.header.operation_id = submission::SECRET_VALUE;
        request
    };
    assert!(matches!(
        e.submit_secret(2, BOB, request(), |_, _| unreachable!()),
        Err(Error::Denied)
    ));
    let AuthzGrantGrant::AuthzRule(rule) = &mut grant.grant else {
        unreachable!()
    };
    rule.selector.permissions.exact_verbs = Some(vec![Verb::Reveal]);
    e.submit(2, ALICE, op(vec![Mutation::Create(grant.into())]))?;
    e.submit_secret(2, BOB, request(), |id, bytes| {
        assert_eq!(id, 1);
        assert_eq!(bytes, &[4]);
        Ok(SealedSecret {
            smk_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![9]),
            nonce: NonEmptyBytes(vec![3]),
        })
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
        user.id = id;
        user.status = UserStatus::Active;
        user.password_hash = None;
        user.authentication.web_authn_id.clear();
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
        e.latest::<User>(id)?.unwrap().value.unwrap().status,
        UserStatus::Active
    );
    let grant = e
        .latest::<AuthzGrant>(accepted[1].entity_id)?
        .unwrap()
        .value
        .unwrap();
    assert_eq!(grant.users.exact_users, Some(vec![id]));
    Ok(())
}

#[test]
fn settings_cannot_use_the_cluster_private_key_as_a_credential() -> Result<()> {
    let (_file, mut e) = File::create("internal-settings");
    bootstrap(&mut e)?;
    e.bootstrap_cluster(1, node(), |_, _| {
        Ok(SealedSecret {
            smk_version: PositiveU32(1),
            ciphertext: NonEmptyBytes(vec![9]),
            nonce: NonEmptyBytes(vec![3]),
        })
    })?;
    e.commit(&mut Log::default())?;
    let (secret_id, _) = e.cluster_secret(crate::cluster::Slot::CaKey)?;
    let mut settings = config();
    settings.settings.repo.github_token = Some(SecretRef {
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
    let secret = Secret {
        id: 0,
        space_id: SpaceNumber(1),
        fs: SecretFs {
            key: FileName("repo".into()),
            directory_id: None,
        },
        value: Some(NonEmptyBytes(vec![4])),
        sealed: None,
    };
    let mut request = op(vec![Mutation::Create(secret.clone().into())]);
    request.header.operation_id = submission::SECRET_VALUE;
    let sealed = SealedSecret {
        smk_version: PositiveU32(1),
        ciphertext: NonEmptyBytes(vec![9]),
        nonce: NonEmptyBytes(vec![3]),
    };
    e.submit_secret(2, ALICE, request, |_, _| Ok(sealed.clone()))?;
    let mut settings = config();
    settings.settings.repo.github_token = Some(SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    });
    e.write(2, |w| fixture(w, vec![Mutation::Create(settings.into())]))?;
    e.commit(&mut Log::default())?;
    // Rotating the secret leaves the repository pinned to version one.
    let mut rotation = op(vec![update(Secret { id: 1, ..secret }, 2)]);
    rotation.header.operation_id = submission::SECRET_VALUE;
    e.submit_secret(3, ALICE, rotation, |_, _| {
        Ok(SealedSecret {
            ciphertext: NonEmptyBytes(vec![10]),
            ..sealed.clone()
        })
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
        matches!(e.deployment_source(ALICE,2,id)?,ContainerSpecSource::RemoteImage(i) if i.image=="nginx")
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
fn deployment_history_and_deleted_pages_observe_committed_scope() -> Result<()> {
    use DeploymentChange::{Status, Version};
    let (file, mut e) = File::create("deployment-history");
    bootstrap(&mut e)?;
    let mut grant = admin_grant(2, 10);
    let AuthzGrantGrant::AuthzRule(rule) = &mut grant.grant else {
        unreachable!()
    };
    rule.selector.spaces = AuthzSpaceSelector {
        exact_spaces: Some(vec![SpaceNumber(1)]),
        all_spaces_excluding: None,
    };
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
    other.scheduling.running = false;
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
    let status = |updated_at| InstanceStatus {
        instance_id: 2,
        updated_at,
        preparer: None,
        runner: None,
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
    deployment.scheduling.running = false;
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
        if v2.value == deployment && new.value.updated_at == 10 && old.value.updated_at == 99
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
    assert_eq!(page.items[0].last.value.id, 3);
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
    for repo in ["  ", &"x".repeat(513)] {
        assert!(matches!(
            e.reset_nix_store(1, ALICE, repo),
            Err(Error::Invalid(_))
        ));
    }
    assert!(!e.has_pending_writes());
    for (repo, id, version) in [(" repo ", 1, 1), ("other", 2, 1), ("repo", 1, 2)] {
        let m = &e.reset_nix_store(1, ALICE, repo)?[0];
        assert_eq!(
            (m.entity_type, m.entity_id, m.version),
            (NIX_STORE_RESET, id, version)
        );
    }
    assert!(e.latest::<NixStoreReset>(1)?.is_none());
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
    assert_eq!(e.history::<NixStoreReset>(1)?.len(), 2);
    e.start_primary(1, 1, 2)?;
    let third = &e.reset_nix_store(2, ALICE, "repo")?[0];
    assert_eq!((third.entity_id, third.version), (1, 3));
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<NixStoreReset>(1)?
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
        deployment.name = NonEmptyString(format!("app-{n}"));
        deployment.scheduling.running = false;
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
    assert_eq!(page.items[0].last.value.id, 2);
    assert_eq!(page.items[24].last.value.id, 26);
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
    assert_eq!(end.items[0].last.value.id, 27);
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
    let DeploymentSpecWorkload::ContainerSpec(c) = &mut d.spec.workload;
    c.source = ContainerSpecSource::RemoteImage(RemoteImage {
        image: "ghcr.io/org/pkg".into(),
    });
    c.runtime.env_vars = std::collections::BTreeMap::from([
        (
            EnvKey("TOKEN".into()),
            ContainerRuntimeEnvVars::SecretEnv(SecretEnv {
                secret: secret.clone(),
            }),
        ),
        (
            EnvKey("NAME".into()),
            ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
                plain_value: plain.clone(),
            }),
        ),
        (
            EnvKey("FILE".into()),
            ContainerRuntimeEnvVars::AssetEnv(AssetEnv {
                asset: asset.clone(),
            }),
        ),
    ]);
    let mut config = config();
    config.settings.repo.github_token = Some(secret.clone());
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
    let sealed = SealedSecret {
        smk_version: PositiveU32(1),
        ciphertext: NonEmptyBytes(vec![8]),
        nonce: NonEmptyBytes(vec![2]),
    };
    let s = Secret {
        id: 1,
        space_id: SpaceNumber(1),
        fs: SecretFs {
            key: FileName("token".into()),
            directory_id: None,
        },
        value: None,
        sealed: Some(sealed.clone()),
    };
    let value = PlainValue {
        id: 1,
        space_id: SpaceNumber(1),
        fs: PlainValueFs {
            key: FileName("name".into()),
            directory_id: None,
        },
        value: "v1".into(),
    };
    let file = Asset {
        id: 1,
        space_id: SpaceNumber(1),
        fs: AssetFs {
            key: FileName("file".into()),
            directory_id: None,
        },
        content_id: 1,
    };
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(node().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(s.into()),
                Mutation::Create(value.clone().into()),
                Mutation::Create(
                    AssetContent {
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
                    }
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
                w.put(PlainValue {
                    value: "v2".into(),
                    ..value
                })?,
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
    assert_eq!(e.node_github(1)?.unwrap().1, sealed);
    let pinned = e.node_asset(1, asset.clone())?;
    assert_eq!(e.asset_content(pinned)?.0.sha256, [3; 32]);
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
