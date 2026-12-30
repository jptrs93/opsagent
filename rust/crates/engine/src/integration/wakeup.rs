use super::*;
use crate::tests::{deployment, https};
use AcmeIssuanceState::*;

const KEY_AUTHORIZATION: &str = "token.tttttttttttttttttttttttttttttttttttttttttt_";

#[test]
fn only_accepted_work_opens_a_batch_and_rejections_preserve_it() -> Result<()> {
    let (_file, mut e) = File::create("implicit");
    let mut log = Log::default();
    e.wake(1)?;
    e.write(2, |_| Ok(()))?;
    assert!(
        e.submit_fixture(3, op(vec![create("default")]), |_, _| Err(Error::Denied))
            .is_err()
    );
    assert!(!e.has_pending_writes());
    assert!(e.commit(&mut log)?.is_none());
    e.submit_fixture(4, op(vec![create("default")]), |_, _| Ok(()))?;
    assert!(
        e.submit_fixture(5, op(vec![create("default")]), |_, _| Ok(()))
            .is_err()
    );
    assert!(e.latest::<Space>(1)?.is_none());
    e.write(6, |w| {
        assert_eq!(w.view().require::<Space>(1)?, space(1, "default"));
        let id = w.next_id(SPACE);
        fixture(w, vec![Mutation::Create(space(id, "extra").into())])
    })?;
    assert_eq!(e.commit(&mut log)?.unwrap().time, 4);
    assert_eq!(log.blocks.len(), 1);
    assert_eq!(
        e.latest::<Space>(2)?.unwrap().value,
        Some(space(2, "extra"))
    );
    assert!(!e.has_pending_writes());
    Ok(())
}

#[test]
fn wake_checks_the_clock_even_with_an_older_pending_write() -> Result<()> {
    let (_file, mut e) = File::create("drain-clock");
    scheduler::rollover(&mut e)?;
    e.submit_fixture(200, op(vec![create("other")]), |_, _| Ok(()))?;
    e.wake(30_099)?;
    assert_eq!(e.next_wakeup(), Some(30_100));
    e.wake(30_100)?;
    assert_eq!(e.next_wakeup(), None);
    assert_eq!(e.commit(&mut Log::default())?.unwrap().time, 200);
    assert_eq!(
        e.latest::<Instance>(2)?.unwrap().value.unwrap().state,
        InstanceTarget::Terminate
    );
    Ok(())
}

fn with_route(e: &mut Engine) -> Result<()> {
    route_on(e, 1)
}

fn route_on(e: &mut Engine, node: u64) -> Result<()> {
    let d = deployment(0, 1, node);
    e.write(10, |w| {
        fixture(
            w,
            vec![
                Mutation::Create(space(1, "default").into()),
                Mutation::Create(allow_nodes().into()),
                Mutation::Create(crate::tests::source(&[1]).into()),
            ],
        )
    })?;
    e.submit_fixture(
        10,
        op(vec![
            Mutation::Create(domain_policy(0).into()),
            Mutation::Create(d.into()),
        ]),
        |_, _| Ok(()),
    )?;
    e.submit_fixture(
        10,
        op(vec![Mutation::Create(https(2, "/").into())]),
        |_, _| Ok(()),
    )?;
    e.node_connected(20, node, "addr".into())?;
    assert_eq!(e.next_wakeup(), None);
    e.set_secrets_unlocked(20, true)?;
    assert_eq!(e.next_wakeup(), Some(20));
    e.wake(20)?;
    e.commit(&mut Log::default())?;
    let a = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    assert_eq!(a.state, Requested);
    assert_eq!(a.answering_nodes, [node]);
    assert_eq!(e.next_wakeup(), Some(300_010));
    Ok(())
}

#[test]
fn timeout_retry_and_discard_recompute_the_deadline_from_the_head() -> Result<()> {
    let (_file, mut e) = File::create("cert-timeout");
    with_route(&mut e)?;
    e.wake(300_009)?;
    assert!(!e.has_pending_writes());
    e.wake(300_010)?;
    assert_eq!(e.next_wakeup(), Some(360_010));
    e.discard();
    e.wake(300_020)?;
    assert_eq!(e.next_wakeup(), Some(360_020));
    e.commit(&mut Log::default())?;
    let a = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    assert_eq!(a.state, Failed);
    assert_eq!(a.failure.unwrap().retry_after, 360_020);
    e.wake(360_020)?;
    e.commit(&mut Log::default())?;
    assert!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.is_none());
    let a = e.latest::<AcmeIssuanceAttempt>(2)?.unwrap().value.unwrap();
    assert_eq!(a.attempt, PositiveU32(2));
    assert_eq!(a.state, Requested);
    Ok(())
}

#[test]
fn invalidating_node_runtime_disconnects_the_issuer_and_fails_the_order() -> Result<()> {
    let (_file, mut e) = File::create("cert-invalidate");
    with_route(&mut e)?;
    e.invalidate_node_runtime(30, 1)?;
    e.commit(&mut Log::default())?;
    let status = e.latest::<NodeObservedStatus>(1)?.unwrap().value.unwrap();
    assert!(!status.unredacted.is_connected);
    assert!(status.redacted.remote_address.is_empty());
    let attempt = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    assert_eq!(attempt.state, Failed);
    assert_eq!(e.next_wakeup(), Some(60_030));
    Ok(())
}

#[test]
fn startup_disconnects_stale_sessions_and_fails_their_open_orders() -> Result<()> {
    let (file, mut e) = File::create("cert-restart");
    with_route(&mut e)?;
    e.close()?;
    let mut e = file.reopen();
    assert_eq!(e.next_wakeup(), None);
    e.start_primary(1, 1, 50)?;
    e.commit(&mut Log::default())?;
    assert!(
        !e.latest::<NodeObservedStatus>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .is_connected
    );
    assert_eq!(
        e.latest::<AcmeIssuanceAttempt>(1)?
            .unwrap()
            .value
            .unwrap()
            .state,
        Failed
    );
    e.set_secrets_unlocked(100, true)?;
    assert_eq!(e.next_wakeup(), Some(60_050));
    e.wake(60_050)?;
    assert_eq!(e.next_wakeup(), None);
    assert!(!e.has_pending_writes());
    e.node_connected(60_060, 1, "new".into())?;
    assert_eq!(e.next_wakeup(), Some(60_060));
    Ok(())
}

fn attempt(a: &AcmeIssuanceAttempt, version: u32) -> Mutation {
    Mutation::Update {
        entity: a.clone().into(),
        version,
    }
}

#[test]
fn a_challenge_answer_states_its_token_and_its_key_authorization() -> Result<()> {
    let (_file, mut e) = File::create("cert-challenge");
    with_route(&mut e)?;
    let mut a = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    a.state = ChallengePosted;
    let answered = |token: &str, key_authorization: &str| {
        let mut a = a.clone();
        a.challenge = Some(AcmeChallengeAnswer {
            token: AcmeToken(token.into()),
            key_authorization: AcmeKeyAuthorization(key_authorization.into()),
        });
        scheduler::report(submission::ACME_ATTEMPT_REPORT, vec![attempt(&a, 2)])
    };
    let long = "t".repeat(257);
    for token in ["", "to ken", "token.", "tok\n", &long] {
        assert!(matches!(
            e.submit_fixture(30, answered(token, KEY_AUTHORIZATION), |_, _| Ok(())),
            Err(Error::Law(&law::ACME_TOKEN_FORM))
        ));
    }
    let thumbprint = &KEY_AUTHORIZATION[6..];
    for key_authorization in [
        String::new(),
        "token".into(),
        format!(".{thumbprint}"),
        format!("token.{}", &thumbprint[1..]),
        format!("token.{thumbprint}t"),
        format!("token.{}=", &thumbprint[1..]),
        format!("to ken.{thumbprint}"),
        format!("token.token.{thumbprint}"),
        format!("{long}.{thumbprint}"),
    ] {
        assert!(matches!(
            e.submit_fixture(30, answered("token", &key_authorization), |_, _| Ok(())),
            Err(Error::Law(&law::ACME_KEY_AUTHORIZATION_FORM))
        ));
    }
    e.submit_fixture(30, answered("token", KEY_AUTHORIZATION), |_, _| Ok(()))?;
    Ok(())
}

#[test]
fn issuer_reports_ready_and_issues_then_renewal_waits_for_a_publisher() -> Result<()> {
    let (_file, mut e) = File::create("cert-issued");
    with_route(&mut e)?;
    e.write(20, |w| fixture_keys(w, 0))?;
    let mut a = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    a.state = ChallengePosted;
    a.challenge = Some(AcmeChallengeAnswer {
        token: AcmeToken("token".into()),
        key_authorization: AcmeKeyAuthorization(KEY_AUTHORIZATION.into()),
    });
    let report = |a: &AcmeIssuanceAttempt, version| {
        scheduler::report(submission::ACME_ATTEMPT_REPORT, vec![attempt(a, version)])
    };
    let mut wrong = report(&a, 2);
    wrong.header.author = 2;
    assert!(matches!(
        e.submit_fixture(30, wrong, |_, _| Ok(())),
        Err(Error::Denied)
    ));
    e.submit_fixture(30, report(&a, 2), |_, _| Ok(()))?;
    a.ready_reports
        .push(AcmeChallengeReadyReport { node: 1, time: 40 });
    e.submit_fixture(40, report(&a, 3), |_, _| Ok(()))?;
    e.commit(&mut Log::default())?;
    let row = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap();
    assert_eq!(row.metadata.authorship.version, PositiveU32(4));
    a = row.value.unwrap();
    assert_eq!(a.state, ChallengeReady);
    a.state = Issued;
    a.certificate = Some(AcmeIssuedCertificate {
        certificate_chain: b"public certificate".to_vec(),
        secret: SecretRef {
            secret_id: 1 << 52,
            version: PositiveU32(1),
        },
        not_before: 100,
        not_after: 3100,
    });
    let stated = |a: &AcmeIssuanceAttempt| {
        scheduler::report(
            submission::ACME_ATTEMPT_CERTIFICATE,
            vec![
                Mutation::Create(
                    Secret::from(LogicalSecret {
                        id: 0,
                        space_id: None,
                        purpose: Some(SystemSecretPurpose::IngressCertificate),
                        ingress_hostname: Some(a.hostname.clone()),
                        sealed: None,
                    })
                    .into(),
                ),
                attempt(a, 5),
            ],
        )
    };
    let request = || stated(&a);
    assert!(
        e.submit_certificate(50, Caller::Node(1), request(), |_, _, _| Err(Error::Denied))
            .is_err()
    );
    assert!(!e.has_pending_writes());
    let mut long = a.clone();
    long.certificate.as_mut().unwrap().certificate_chain = vec![1; 65537];
    assert!(matches!(
        e.submit_certificate(50, Caller::Node(1), stated(&long), |_, _, _| Ok(
            crate::tests::ingress_content()
        )),
        Err(Error::Law(
            &law::ACME_ISSUED_CERTIFICATE_CERTIFICATE_CHAIN_MAX
        ))
    ));
    assert!(!e.has_pending_writes());
    e.submit_certificate(60, Caller::Node(1), request(), |id, name, cert| {
        assert_eq!(id, 1);
        assert_eq!(name, &a.hostname);
        assert_eq!(cert.secret.secret_id, id);
        assert_eq!(cert.certificate_chain, b"public certificate");
        Ok(crate::tests::ingress_content())
    })?;
    assert_eq!(e.next_wakeup(), Some(2100));
    e.node_disconnected(70, 1)?;
    let block = e.commit(&mut Log::default())?.unwrap();
    let mut encoded = Vec::new();
    encode_block(&block, &mut encoded);
    let chain = b"public certificate";
    assert!(encoded.windows(chain.len()).any(|s| s == chain));
    assert_eq!(
        e.latest::<AcmeIssuanceAttempt>(1)?
            .unwrap()
            .value
            .unwrap()
            .certificate
            .unwrap()
            .secret
            .secret_id,
        1
    );
    let fetch_certificate = |engine: &Engine| {
        engine.node_inputs(
            1,
            crate::resources::InputRefs {
                secrets: vec![SecretRef {
                    secret_id: 1,
                    version: PositiveU32(1),
                }],
                plain_values: vec![],
            },
        )
    };
    let inputs = fetch_certificate(&e)?;
    assert_eq!(inputs.certificates[&(1, PositiveU32(1))], chain);
    assert_eq!(inputs.secrets[0].1, crate::tests::ingress_content());
    e.wake(2100)?;
    assert!(!e.has_pending_writes());
    assert_eq!(e.next_wakeup(), None);
    e.node_connected(2200, 1, "new".into())?;
    assert_eq!(e.next_wakeup(), Some(2200));
    e.wake(2200)?;
    e.commit(&mut Log::default())?;
    assert_eq!(fetch_certificate(&e)?.secrets.len(), 1);
    assert_eq!(
        e.latest::<AcmeIssuanceAttempt>(2)?
            .unwrap()
            .value
            .unwrap()
            .state,
        Requested
    );
    assert_eq!(
        e.latest::<AcmeIssuanceAttempt>(1)?
            .unwrap()
            .value
            .unwrap()
            .state,
        Issued
    );
    Ok(())
}

#[test]
fn stopping_retains_publication_but_deleting_ingress_withdraws_it_immediately() -> Result<()> {
    let (_file, mut e) = File::create("cert-pinned");
    with_route(&mut e)?;
    let mut stopped = deployment(2, 1, 1);
    stopped.unredacted.scheduling.running = false;
    e.submit_fixture(
        30,
        op(vec![Mutation::Update {
            entity: stopped.into(),
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(e.next_wakeup(), Some(300_010));
    assert!(matches!(
        e.submit_fixture(
            30,
            op(vec![Mutation::Delete {
                entity_type: EntityType::Deployment,
                id: 2,
                version: 3
            }]),
            |_, _| Ok(())
        ),
        Err(Error::Referenced {
            series: DEPLOYMENT,
            id: 2,
            ..
        })
    ));
    e.submit_fixture(
        40,
        op(vec![Mutation::Delete {
            entity_type: EntityType::Ingress,
            id: 1,
            version: 2,
        }]),
        |_, _| Ok(()),
    )?;
    assert_eq!(e.next_wakeup(), Some(40));
    e.wake(40)?;
    assert_eq!(e.next_wakeup(), None);
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<AcmeIssuanceAttempt>(1)?
            .unwrap()
            .value
            .unwrap()
            .state,
        Failed
    );
    Ok(())
}

#[test]
fn one_timer_tracks_both_operators_and_rechecks_after_locking() -> Result<()> {
    let (_file, mut e) = File::create("wake-both");
    scheduler::rollover(&mut e)?;
    assert_eq!(e.next_wakeup(), Some(30_100));
    let mut d = deployment(0, 1, 1);
    d.unredacted.name = DeploymentName("public".into());
    e.submit_fixture(
        200,
        op(vec![
            Mutation::Create(domain_policy(0).into()),
            Mutation::Create(d.into()),
        ]),
        |_, _| Ok(()),
    )?;
    e.submit_fixture(
        200,
        op(vec![Mutation::Create(https(3, "/").into())]),
        |_, _| Ok(()),
    )?;
    e.node_connected(210, 1, "addr".into())?;
    e.set_secrets_unlocked(220, true)?;
    assert_eq!(e.next_wakeup(), Some(220));
    e.set_secrets_unlocked(221, false)?;
    e.commit(&mut Log::default())?;
    e.wake(222)?;
    assert!(!e.has_pending_writes());
    assert_eq!(e.next_wakeup(), Some(30_100));

    e.set_secrets_unlocked(230, true)?;
    e.wake(230)?;
    assert_eq!(e.next_wakeup(), Some(30_100));
    e.wake(30_100)?;
    assert_eq!(e.next_wakeup(), Some(300_230));
    e.commit(&mut Log::default())?;
    assert_eq!(
        e.latest::<Instance>(2)?.unwrap().value.unwrap().state,
        InstanceTarget::Terminate
    );
    assert_eq!(
        e.latest::<AcmeIssuanceAttempt>(1)?
            .unwrap()
            .value
            .unwrap()
            .state,
        Requested
    );
    Ok(())
}

#[test]
fn an_initiator_failure_obeys_the_retry_limit_and_replays_without_a_timer() -> Result<()> {
    let (file, mut e) = File::create("cert-report");
    with_route(&mut e)?;
    e.sync()?;
    let mut a = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    a.state = Failed;
    a.failure = Some(AcmeIssuanceFailure {
        reason: AcmeFailureReason::OrderRefused,
        retry_after: 360_011,
    });
    let report = |a: &AcmeIssuanceAttempt| {
        scheduler::report(submission::ACME_ATTEMPT_REPORT, vec![attempt(a, 2)])
    };
    assert!(e.submit_fixture(40, report(&a), |_, _| Ok(())).is_err());
    assert_eq!(e.next_wakeup(), Some(300_010));
    a.failure.as_mut().unwrap().retry_after = 50_000;
    e.submit_fixture(41, report(&a).at(41), |_, _| Ok(()))?;
    let block = e.commit(&mut Log::default())?.unwrap();
    assert_eq!(e.next_wakeup(), Some(50_000));
    drop(e);
    let mut recovered = file.reopen();
    recovered.replay(&block)?;
    assert!(!recovered.has_pending_writes());
    assert_eq!(recovered.next_wakeup(), None);
    assert_eq!(
        recovered.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value,
        Some(a)
    );
    recovered.start_primary(1, 1, 45)?;
    recovered.set_secrets_unlocked(46, true)?;
    assert_eq!(recovered.next_wakeup(), Some(50_000));
    Ok(())
}

#[test]
fn an_initiator_that_is_not_the_node_of_the_primary_fails_its_order_with_a_report_alone()
-> Result<()> {
    let failed = |e: &Engine, node| -> Result<AcmeIssuanceAttempt> {
        let mut a = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
        assert_eq!((a.initiator, a.state), (node, Requested));
        a.state = Failed;
        a.failure = Some(AcmeIssuanceFailure {
            reason: AcmeFailureReason::OrderRefused,
            retry_after: 50_000,
        });
        Ok(a)
    };
    let stated = |operation_id, a: &AcmeIssuanceAttempt| {
        let mut request = scheduler::report(operation_id, vec![attempt(a, 2)]);
        request.header.author = a.initiator;
        if operation_id == submission::ACME_ATTEMPT_FAILURE && a.initiator == 1 {
            request.header.author_kind = datamodel::block::AuthorKind::ControlPrincipal;
            request.header.author = 2;
        }
        request
    };

    let (_file, mut e) = File::create("cert-remote-failure");
    let mut worker = cluster::member_node(&cluster::pair(7), 7, true);
    worker.unredacted.id = 7;
    e.write(10, |w| fixture(w, vec![Mutation::Create(worker.into())]))?;
    route_on(&mut e, 7)?;
    let a = failed(&e, 7)?;
    assert!(matches!(
        e.submit_fixture(41, stated(submission::ACME_ATTEMPT_FAILURE, &a), |_, _| Ok(
            ()
        )),
        Err(Error::Denied)
    ));
    assert!(!e.has_pending_writes());
    e.submit_fixture(41, stated(submission::ACME_ATTEMPT_REPORT, &a), |_, _| {
        Ok(())
    })?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value, Some(a));

    let (_file, mut e) = File::create("cert-primary-failure");
    with_route(&mut e)?;
    let a = failed(&e, 1)?;
    e.submit_fixture(41, stated(submission::ACME_ATTEMPT_FAILURE, &a), |_, _| {
        Ok(())
    })?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value, Some(a));
    Ok(())
}

#[test]
fn route_edits_leave_workloads_and_compatible_orders_alone() -> Result<()> {
    let (_file, mut e) = File::create("ingress-edits");
    with_route(&mut e)?;
    let before = e.latest::<Instance>(2)?;
    let mut i = https(2, "/login");
    i.id = 1;
    let change = |i: Ingress, version| {
        op(vec![Mutation::Update {
            entity: i.into(),
            version,
        }])
    };
    e.submit_fixture(30, change(i.clone(), 2), |_, _| Ok(()))?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<Instance>(2)?, before);
    assert!(e.latest::<Instance>(3)?.is_none());
    assert_eq!(e.indexes().entities.versions[&(DEPLOYMENT, 2)], 1);
    assert_eq!(e.indexes().entities.versions[&(INGRESS, 1)], 2);
    assert_eq!(e.next_wakeup(), Some(300_010));
    let IngressConfig::HttpsConfig(h) = &mut i.config else {
        unreachable!()
    };
    h.cert_source = Some(HttpsConfigCertSource::AcmeCertSource(AcmeCertSource {
        challenge: AcmeChallenge::TlsAlpn01,
    }));
    e.submit_fixture(40, change(i, 3), |_, _| Ok(()))?;
    let mut old = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    old.state = ChallengePosted;
    old.challenge = Some(AcmeChallengeAnswer {
        token: AcmeToken("token".into()),
        key_authorization: AcmeKeyAuthorization(KEY_AUTHORIZATION.into()),
    });
    let late = scheduler::report(submission::ACME_ATTEMPT_REPORT, vec![attempt(&old, 2)]);
    assert!(matches!(
        e.submit_fixture(40, late, |_, _| Ok(())),
        Err(Error::Denied)
    ));
    assert_eq!(e.next_wakeup(), Some(40));
    e.wake(40)?;
    e.wake(40)?;
    e.commit(&mut Log::default())?;
    // Requesting a replacement tombstones the failed attempt.
    assert!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.is_none());
    assert_eq!(
        e.version::<AcmeIssuanceAttempt>(1, 2)?
            .unwrap()
            .value
            .unwrap()
            .state,
        Failed
    );
    let fresh = e.latest::<AcmeIssuanceAttempt>(2)?.unwrap().value.unwrap();
    assert_eq!(
        (fresh.method, fresh.state),
        (AcmeChallenge::TlsAlpn01, Requested)
    );
    assert_eq!(e.latest::<Instance>(2)?, before);
    Ok(())
}
