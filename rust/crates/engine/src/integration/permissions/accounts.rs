use super::*;
use crate::permissions::{Permissions, Subject};
use AuthzClusterServiceAccountPermission as Cluster;
use AuthzServiceAccountPermission as Local;

fn cluster_account(id: u64, name: &str) -> ClusterServiceAccount {
    ClusterServiceAccount {
        id,
        name: Label(name.into()),
    }
}

fn account_fixture(e: &mut Engine) -> Result<()> {
    bootstrap(e)?;
    e.write(1, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "test").into()),
                Mutation::Create(space(2, "production").into()),
                Mutation::Create(config().into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(crate::tests::source(&[1, 2]).into()),
                Mutation::Create(cluster_account(1, "runner").into()),
                Mutation::Create(cluster_account(2, "builder").into()),
                Mutation::Create(
                    SpaceServiceAccount {
                        id: 1,
                        name: Label("runner".into()),
                        space_id: SpaceNumber(1),
                    }
                    .into(),
                ),
                alice(1),
                alice(2),
                Mutation::Create(local_admin(3, 10, 1).into()),
            ],
        )
    })?;
    e.commit(&mut Log::default())?;
    Ok(())
}

fn exact(id: u64) -> AuthzExactClusterServiceAccounts {
    AuthzExactClusterServiceAccounts {
        service_accounts: vec![id],
    }
}

fn target_rule(permissions: Vec<Cluster>, ids: Vec<u64>) -> ClusterRule {
    ClusterRule {
        effect: cluster_allow(),
        kind: ClusterRuleKind::AuthzClusterServiceAccountRule(AuthzClusterServiceAccountRule {
            permissions,
            targets: Some(AuthzClusterServiceAccountValues { values: ids }),
        }),
    }
}

fn grant_account(rules: Vec<ClusterRule>) -> ClusterGrant {
    ClusterGrant {
        subjects: ClusterGrantSubjects::AuthzExactClusterServiceAccounts(exact(1)),
        ..cluster_grant(0, 10, rules)
    }
}

#[test]
fn cluster_and_space_accounts_with_the_same_id_are_independent_subjects() -> Result<()> {
    let cluster = grant_account(vec![target_rule(vec![Cluster::RunAs], vec![2])]);
    let space = SpaceGrant {
        subjects: SpaceGrantSubjects::AuthzExactClusterServiceAccounts(exact(1)),
        ..space_grant(0, 10, vec![use_source()])
    };
    let local = SpaceGrant {
        subjects: SpaceGrantSubjects::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
            service_accounts: vec![1],
        }),
        ..secret_grant(10, vec![AuthzSecretPermission::View])
    };
    let permissions = |subject| {
        Permissions::from_grants(
            subject,
            false,
            [Ok(datamodel::views::of(&cluster))].into_iter(),
            [&space, &local]
                .map(|g| Ok(datamodel::views::of(g)))
                .into_iter(),
            |_| unreachable!(),
            |_| unreachable!(),
        )
    };
    let a = permissions(Subject::ClusterServiceAccount(1))?;
    assert!(a.cluster_service_account(Cluster::View, Some(1)));
    assert!(!a.cluster_service_account(Cluster::RunAs, Some(1)));
    assert!(a.cluster_service_account(Cluster::RunAs, Some(2)));
    assert!(!a.cluster_service_account(Cluster::RunAs, None));
    assert!(!a.service_account(Local::RunAs, 1, Some(1)));
    assert!(a.source(AuthzSourcePermission::Use, 1, 1));
    assert!(!a.source(AuthzSourcePermission::Use, 2, 1));
    assert!(!a.secret(AuthzSecretPermission::View, Some(1)));
    let b = permissions(Subject::SpaceServiceAccount(1))?;
    assert!(!b.cluster_service_account(Cluster::View, Some(1)));
    assert!(!b.cluster_service_account(Cluster::RunAs, Some(2)));
    assert!(b.service_account(Local::RunAs, 1, Some(1)));
    assert!(!b.source(AuthzSourcePermission::Use, 1, 1));
    assert!(b.secret(AuthzSecretPermission::View, Some(1)));
    Ok(())
}

#[test]
fn a_space_admin_needs_run_as_on_both_cluster_accounts_and_on_deletion() -> Result<()> {
    let (_file, mut e) = File::create("cluster-run-as");
    account_fixture(&mut e)?;
    let deployment = |id, account| {
        let mut d = crate::tests::deployment(id, 1, 1);
        d.unredacted.scheduling.running = false;
        d.unredacted.spec.as_container_mut().service_account = account;
        d
    };
    let create = || {
        bob(vec![Mutation::Create(
            deployment(0, Some(ServiceAccountRef::cluster(1))).into(),
        )])
    };
    assert!(matches!(e.submit(2, BOB, create()), Err(Error::Denied)));
    let run_as = |ids| cluster_grant(0, 10, vec![target_rule(vec![Cluster::RunAs], ids)]);
    let grant_id =
        e.submit(2, ALICE, op(vec![Mutation::Create(run_as(vec![1]).into())]))?[0].entity_id;
    let id = e.submit(2, BOB, create())?[0].entity_id;
    let switch = || {
        bob(vec![update(
            deployment(id, Some(ServiceAccountRef::cluster(2))),
            2,
        )])
    };
    assert!(matches!(e.submit(2, BOB, switch()), Err(Error::Denied)));
    let change_grant = |version, ids| {
        op(vec![update(
            ClusterGrant {
                id: grant_id,
                ..run_as(ids)
            },
            version,
        )])
    };
    e.submit(2, ALICE, change_grant(2, vec![2]))?;
    assert!(matches!(e.submit(2, BOB, switch()), Err(Error::Denied)));
    assert!(matches!(
        e.submit(2, BOB, bob(vec![update(deployment(id, None), 2)])),
        Err(Error::Denied)
    ));
    let delete = |version| {
        bob(vec![Mutation::Delete {
            entity_type: EntityType::Deployment,
            id,
            version,
        }])
    };
    assert!(matches!(e.submit(2, BOB, delete(2)), Err(Error::Denied)));
    e.submit(2, ALICE, change_grant(3, vec![1, 2]))?;
    e.submit(2, BOB, switch())?;
    e.submit(2, BOB, delete(3))?;
    e.commit(&mut Log::default())?;
    Ok(())
}

#[test]
fn account_grants_cannot_acquire_access_or_recovery_through_templates() -> Result<()> {
    let (_file, mut e) = File::create("cluster-grant-limit");
    account_fixture(&mut e)?;
    let recover = ClusterRule {
        effect: cluster_allow(),
        kind: ClusterRuleKind::AuthzSpaceAdministrationRule(AuthzSpaceAdministrationRule {
            permissions: vec![AuthzSpaceAdministrationPermission::Recover],
        }),
    };
    let mut template = ClusterGrantTemplate {
        id: 0,
        name: Identifier("automation".into()),
        builtin: ClusterTemplateBuiltin::None,
        spec: ClusterRules {
            rules: vec![target_rule(vec![Cluster::View], vec![2])],
        },
    };
    template.id = e.submit(
        2,
        ALICE,
        op(vec![Mutation::Create(template.clone().into())]),
    )?[0]
        .entity_id;
    let mut bind = grant_account(vec![]);
    bind.terms.grant = ClusterGrantTermsGrant::ClusterGrantTemplateId(template.id);
    e.submit(2, ALICE, op(vec![Mutation::Create(bind.into())]))?;
    for elevated in [recover, template_rule()] {
        let direct = grant_account(vec![elevated.clone()]);
        assert!(matches!(
            e.submit(2, ALICE, op(vec![Mutation::Create(direct.into())])),
            Err(Error::Law(&law::CLUSTER_GRANT_SCOPE))
        ));
        template.spec.rules = vec![elevated];
        assert!(matches!(
            e.submit(2, ALICE, op(vec![update(template.clone(), 2)])),
            Err(Error::Law(&law::CLUSTER_GRANT_SCOPE))
        ));
    }
    let mut local = SpaceGrantTemplate {
        id: 0,
        name: Identifier("reader".into()),
        builtin: SpaceTemplateBuiltin::None,
        space_id: None,
        spec: SpaceRules {
            rules: vec![use_source()],
        },
    };
    local.id = e.submit(2, ALICE, op(vec![Mutation::Create(local.clone().into())]))?[0].entity_id;
    let mut bind = space_grant(0, 10, vec![]);
    bind.subjects = SpaceGrantSubjects::AuthzExactClusterServiceAccounts(exact(1));
    bind.terms.grant = SpaceGrantTermsGrant::SpaceTemplateBinding(named_binding(local.id));
    e.submit(2, ALICE, op(vec![Mutation::Create(bind.into())]))?;
    local.spec.rules.push(SpaceRule {
        effect: allow(),
        kind: SpaceRuleKind::AuthzSpaceAccessRule(AuthzSpaceAccessRule {
            permissions: vec![AuthzSpaceAccessPermission::Manage],
        }),
    });
    assert!(matches!(
        e.submit(2, ALICE, op(vec![update(local, 2)])),
        Err(Error::Law(&law::SPACE_GRANT_SCOPE))
    ));
    Ok(())
}

#[test]
fn account_names_and_exact_grant_references_respect_the_account_type() -> Result<()> {
    let (_file, mut e) = File::create("cluster-account-names");
    account_fixture(&mut e)?;
    let create = |entity| op(vec![Mutation::Create(entity)]);
    assert!(matches!(
        e.submit(2, ALICE, create(cluster_account(0, "runner").into())),
        Err(Error::Law(
            &law::CLUSTER_SERVICE_ACCOUNT_SERVICE_ACCOUNT_NAME
        ))
    ));
    let local = |id| SpaceServiceAccount {
        id: 0,
        name: Label("runner".into()),
        space_id: SpaceNumber(id),
    };
    assert!(matches!(
        e.submit(2, ALICE, create(local(1).into())),
        Err(Error::Law(&law::SPACE_SERVICE_ACCOUNT_SERVICE_ACCOUNT_NAME))
    ));
    e.submit(2, ALICE, create(local(2).into()))?;
    for ids in [vec![], vec![1, 1], vec![99]] {
        let bad = grant_account(vec![target_rule(vec![Cluster::View], ids)]);
        assert!(e.submit(2, ALICE, create(bad.into())).is_err());
    }
    let good = grant_account(vec![target_rule(vec![Cluster::View], vec![2])]);
    e.submit(2, ALICE, create(good.into()))?;
    for id in [1, 2] {
        let delete = op(vec![Mutation::Delete {
            entity_type: EntityType::ClusterServiceAccount,
            id,
            version: 2,
        }]);
        assert!(e.submit(2, ALICE, delete).is_err());
    }
    e.submit(
        2,
        ALICE,
        op(vec![Mutation::Delete {
            entity_type: EntityType::SpaceServiceAccount,
            id: 1,
            version: 2,
        }]),
    )?;
    Ok(())
}

#[test]
fn an_instance_session_binds_the_account_kind_and_can_act_in_another_granted_space() -> Result<()> {
    use datamodel::protocols::SessionKind;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    let (_file, mut e) = File::create("cluster-account-session");
    account_fixture(&mut e)?;
    let mut d = crate::tests::deployment(0, 1, 1);
    d.unredacted.spec.as_container_mut().service_account = Some(ServiceAccountRef::cluster(1));
    let grant = SpaceGrant {
        subjects: SpaceGrantSubjects::AuthzExactClusterServiceAccounts(exact(1)),
        space_id: SpaceNumber(2),
        ..secret_grant(9, vec![AuthzSecretPermission::Write])
    };
    let created = e.submit(
        2,
        ALICE,
        op(vec![
            Mutation::Create(d.into()),
            Mutation::Create(grant.into()),
        ]),
    )?;
    let key = Ed25519KeyPair::from_seed_unchecked(&[19; 32]).unwrap();
    let create = |account| {
        let session = InstanceSession::from(LogicalInstanceSession {
            signing_public_key: Some(key.public_key().as_ref().try_into().unwrap()),
            id: 0,
            instance_id: 2,
            node_id: 1,
            service_account: account,
            secret_hash: [1; 32],
        });
        let mut proposal = op(vec![Mutation::Create(session.into())]);
        proposal.header.author_kind = AuthorKind::Node;
        proposal.header.author = 1;
        proposal.header.session = None;
        proposal.header.operation_id = submission::CREATE_INSTANCE_SESSION;
        proposal
    };
    assert!(matches!(
        e.submit(2, Caller::Node(1), create(ServiceAccountRef::space(1))),
        Err(Error::Denied)
    ));
    let receipt = e.submit(2, Caller::Node(1), create(ServiceAccountRef::cluster(1)))?;
    e.commit(&mut Log::default())?;
    let id = receipt[0].entity_id;
    let caller = Caller::InstanceSession(id);
    assert_eq!(
        e.session_identity(caller, 3)?.kind,
        SessionKind::ClusterInstance
    );
    let write = |kind, space| {
        let directory = VaultDirectory::from(LogicalVaultDirectory {
            id: 0,
            parent_id: None,
            key: FileName("worker".into()),
            space_id: SpaceNumber(space),
        });
        let mut proposal = op(vec![Mutation::Create(directory.into())]);
        proposal.header.author_kind = kind;
        proposal.header.author = 1;
        proposal.header.session = Some(EventHeaderSession::InstanceSessionId(id));
        proposal
    };
    e.write(3, |w| {
        assert!(matches!(
            w.authorize(caller, &write(AuthorKind::SpaceServiceAccount, 2)),
            Err(Error::Denied)
        ));
        assert!(matches!(
            w.authorize(caller, &write(AuthorKind::ClusterServiceAccount, 1)),
            Err(Error::Denied)
        ));
        w.authorize(caller, &write(AuthorKind::ClusterServiceAccount, 2))
    })?;
    e.submit(
        3,
        ALICE,
        op(vec![Mutation::Delete {
            entity_type: EntityType::SpaceGrant,
            id: created[1].entity_id,
            version: 2,
        }]),
    )?;
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.session_identity(caller, 4)?.kind,
        SessionKind::ClusterInstance
    );
    assert!(matches!(
        e.write(4, |w| w
            .authorize(caller, &write(AuthorKind::ClusterServiceAccount, 2))),
        Err(Error::Denied)
    ));
    Ok(())
}
