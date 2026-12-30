use super::*;
use datamodel::entities::reported::*;
use datamodel::{
    block::{BlockSeal, StreamHead},
    materialised::BlockMeta,
};
use engine::{Caller, Identity};

pub(super) fn https(deployment_id: u64) -> Ingress {
    Ingress {
        id: 1,
        hostname: Hostname("app.example".into()),
        listen: vec![],
        config: IngressConfig::HttpsConfig(HttpsConfig {
            cert_source: None,
            routes: vec![HttpsRoute {
                path_prefix: "/".into(),
                target: IngressTarget {
                    deployment_id,
                    container_port: Port(8080),
                },
                strip_prefix: false,
                backend_protocol: HttpBackendProtocol::Http1,
                max_request_body_bytes: None,
                flush_interval_ms: None,
            }],
        }),
    }
}

pub(super) fn attempt(ingress: &Ingress) -> AcmeIssuanceAttempt {
    AcmeIssuanceAttempt {
        id: 1,
        hostname: ingress.hostname.clone(),
        attempt: PositiveU32(1),
        method: AcmeChallenge::Http01,
        initiator: 1,
        answering_nodes: vec![1],
        state: AcmeIssuanceState::Requested,
        challenge: None,
        certificate: None,
        failure: None,
        ready_reports: vec![],
    }
}

fn head(seq: u64) -> BlockMeta {
    let stream = StreamHead {
        hash: [0; 32],
        state_root: [0; 32],
    };
    BlockMeta {
        block_seq: PositiveU64(seq),
        epoch: 1,
        time: 1,
        seal: BlockSeal {
            write_seq: seq,
            core: stream.clone(),
            reported: stream,
            signature: vec![1],
        },
    }
}

#[test]
fn retarget_rechecks_deployment_view_and_removes_attempts_in_the_same_block() -> Result<()> {
    let file =
        Fixture(std::env::temp_dir().join(format!("ingress-view-{}.mat", std::process::id())));
    let page = PageSize::new(16384).unwrap();
    Engine::create(&file.0, page)?.close()?;
    let mut forest = Forest::default();
    let user = User::from(LogicalUser {
        id: 1,
        web_authn_id: vec![1],
        status: UserStatus::Active,
        invite: None,
    });
    let session = UserSession::from(LogicalUserSession {
        user_key_id: None,
        id: 1,
        session_id: NonEmptyString("session".into()),
        user_id: 1,
        lifetime: 100,
        status: datamodel::entities::reported::UserSessionStatus::Active,
        requesting_address: String::new(),
        user_agent: String::new(),
        token_hash: None,
    });
    let grant = SpaceGrant {
        id: 1,
        space_id: SpaceNumber(2),
        name: None,
        disabled: false,
        subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![1] }),
        terms: SpaceGrantTerms {
            grant: SpaceGrantTermsGrant::SpaceRules(SpaceRules {
                rules: vec![SpaceRule {
                    effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
                        delegation_allowed: false,
                    }),
                    kind: SpaceRuleKind::AuthzDeploymentRule(AuthzDeploymentRule {
                        permissions: vec![AuthzDeploymentPermission::View],
                        targets: Some(AuthzDeploymentValues { values: vec![3] }),
                    }),
                }],
            }),
        },
    };
    let route = https(3);
    let mut other = deployment(4, 2, 1);
    other.unredacted.name = DeploymentName("other".into());
    let paths = [
        vec![2, 2, 9, 1],
        vec![1, 9, hostname_key(&route.hostname.0) >> 11, 2, 1],
    ];
    file.publish(
        &mut forest,
        vec![
            (1, user.into()),
            (
                1,
                UserProfile::from(LogicalUserProfile {
                    user_id: 1,
                    name: None,
                    email: None,
                })
                .into(),
            ),
            (1, session.into()),
            (1, grant.into()),
            (1, node().into()),
            (1, deployment(3, 2, 1).into()),
            (1, other.into()),
            (1, attempt(&route).into()),
            (1, route.into()),
        ],
    )?;
    let scope = |f: &Forest| -> Result<Scope> {
        let e = Engine::open(&file.0, page)?;
        let view = f.scope(
            &e,
            Identity {
                kind: datamodel::protocols::SessionKind::User,
                cluster: [0; 32],
                write_trust: datamodel::control::WriteTrust::TrustedLeader,
                observed_block: 0,
                caller: Caller::UserSession(1),
                principal_id: 1,
                expires_at: 100,
            },
            1,
        )?;
        e.close()?;
        Ok(view)
    };
    let before = scope(&forest)?;
    let shown = forest
        .snapshot(&head(1), &before, 0)
        .block
        .unwrap()
        .core
        .unwrap();
    for p in &paths {
        assert!(shown.changes.iter().any(|c| c.path == *p && !c.removed));
    }
    let delta = file.publish(&mut forest, vec![(2, https(4).into())])?;
    assert!(delta.rescope);
    let after = scope(&forest)?;
    let hidden = forest
        .update(&head(2), &delta, &before, &after, 0)
        .unwrap()
        .block
        .unwrap()
        .core
        .unwrap();
    for p in paths {
        assert!(hidden.changes.iter().any(|c| c.path == p && c.removed));
    }
    Ok(())
}

#[test]
fn ingress_certificate_pin_releases_on_deletion() -> Result<()> {
    let file =
        Fixture(std::env::temp_dir().join(format!("ingress-pin-{}.mat", std::process::id())));
    Engine::create(&file.0, PageSize::new(16384).unwrap())?.close()?;
    let mut forest = Forest::default();
    let mut ingress = https(3);
    let IngressConfig::HttpsConfig(h) = &mut ingress.config else {
        unreachable!()
    };
    h.cert_source = Some(HttpsConfigCertSource::SecretCertSource(SecretCertSource {
        secret: SecretRef {
            secret_id: 1,
            version: PositiveU32(1),
        },
    }));
    let secret = Secret::from(LogicalSecret {
        id: 1,
        space_id: Some(SpaceNumber(2)),
        purpose: None,
        ingress_hostname: None,
        sealed: Some(super::sealed()),
    });
    let placement = SecretPlacement::from(LogicalSecretPlacement {
        secret_id: 1,
        space_id: Some(SpaceNumber(2)),
        key: FileName("cert".into()),
        directory_id: None,
    });
    file.publish(
        &mut forest,
        vec![
            (1, node().into()),
            (1, deployment(3, 2, 1).into()),
            (1, secret.clone().into()),
            (1, placement.into()),
            (1, ingress.clone().into()),
        ],
    )?;
    file.publish(&mut forest, vec![(2, secret.into())])?;
    let pinned = vec![2, 2, 3, 1, 2, 1];
    let C::SecretWrapper(v) = forest.branches[&(SECRET, 1)].core[&pinned].as_ref() else {
        panic!()
    };
    assert!(v.value.redacted.sealed.is_none());
    file.commit(&mut forest, vec![(2, ingress.into())], true)?;
    assert!(!forest.branches[&(SECRET, 1)].core.contains_key(&pinned));
    Ok(())
}

#[test]
fn issued_certificate_follows_current_publisher_after_reopen() -> Result<()> {
    use engine::resources::InputRefs;
    let file =
        Fixture(std::env::temp_dir().join(format!("ingress-acme-{}.mat", std::process::id())));
    let page = PageSize::new(16384).unwrap();
    Engine::create(&file.0, page)?.close()?;
    let mut forest = Forest::default();
    let route = https(3);
    let pin = SecretRef {
        secret_id: 9,
        version: PositiveU32(1),
    };
    let mut issued = attempt(&route);
    issued.state = AcmeIssuanceState::Issued;
    issued.certificate = Some(AcmeIssuedCertificate {
        secret: pin.clone(),
        not_before: 0,
        not_after: 9_000_000_000,
        certificate_chain: vec![2, 4, 6],
    });
    let secret = Secret::from(LogicalSecret {
        id: pin.secret_id,
        purpose: Some(SystemSecretPurpose::IngressCertificate),
        ingress_hostname: Some(route.hostname.clone()),
        space_id: None,
        // The resource check returns the sealed bytes and public chain.
        sealed: Some(CustodialSealed {
            key_id: 1,
            encrypted_value: NonEmptyBytes(vec![1]),
            wrap_hash: [1; 32],
            sealed_dek_wrap: GuardSeal {
                guard_key_version: PositiveU32(1),
                ciphertext: NonEmptyBytes(vec![2]),
                nonce: NonEmptyBytes(vec![3]),
            },
        }),
    });
    let mut other = node();
    other.unredacted.id = 2;
    other.unredacted.operator.name = Label("other".into());
    other.unredacted.signing_key = NodeSigningKey::ed25519(&[3; 32]);
    other.unredacted.reported.tls_key_fingerprint = [3; 32];
    other.unredacted.reported.wg_public_key = [2; 32];
    let mut old = deployment(3, 2, 1);
    let mut new = deployment(4, 2, 2);
    old.unredacted.scheduling.running = false;
    new.unredacted.scheduling.running = false;
    new.unredacted.name = DeploymentName("other".into());
    file.publish(
        &mut forest,
        vec![
            (1, founding_write().into()),
            (1, node().into()),
            (1, other.into()),
            (1, old.into()),
            (1, new.into()),
            (1, secret.into()),
            (1, route.into()),
            (1, issued.into()),
        ],
    )?;
    // The issued attempt still names node 1, even after node 2 takes over.
    let check = |publisher, former| -> Result<()> {
        let mut e = Engine::open(&file.0, page)?;
        e.start_primary(1, 1, 1)?;
        let refs = InputRefs {
            secrets: vec![pin.clone()],
            ..Default::default()
        };
        let inputs = e.node_inputs(publisher, refs.clone())?;
        assert_eq!(
            inputs.certificates[&(pin.secret_id, pin.version)],
            [2, 4, 6]
        );
        assert!(matches!(
            e.node_inputs(former, refs),
            Err(engine::Error::Denied)
        ));
        e.close()
    };
    check(1, 2)?;
    file.publish(&mut forest, vec![(2, https(4).into())])?;
    check(2, 1)
}
