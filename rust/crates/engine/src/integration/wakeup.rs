use super::*;
use crate::tests::{deployment, https};
use AcmeIssuanceState::*;

#[test]
fn only_accepted_work_opens_a_batch_and_rejections_preserve_it() -> Result<()> {
    let (_file, mut e) = File::create("implicit");
    let mut log = Log::default();
    e.wake(1)?;
    e.operate(2,header(), |_| Ok(vec![]))?;
    assert!(e.submit(3,op(vec![create("default")]), |_,_| Err(Error::Denied)).is_err());
    assert!(!e.has_pending_writes());
    assert!(e.commit(&mut log)?.is_none());
    e.submit(4,op(vec![create("default")]), |_,_| Ok(()))?;
    assert!(e.submit(5,op(vec![create("default")]), |_,_| Ok(())).is_err());
    assert!(e.latest::<Space>(1)?.is_none());
    e.operate(6,header(), |w| {
        assert_eq!(w.view().require::<Space>(1)?, space(1,"default"));
        Ok(vec![Mutation::Create(space(w.next_id(SPACE), "extra").into())])
    })?;
    assert_eq!(e.commit(&mut log)?.unwrap().time,4);
    assert_eq!(log.blocks.len(),1);
    assert_eq!(e.latest::<Space>(2)?.unwrap().value, Some(space(2,"extra")));
    assert!(!e.has_pending_writes());
    Ok(())
}

#[test]
fn wake_checks_the_clock_even_with_an_older_pending_write() -> Result<()> {
    let (_file, mut e) = File::create("drain-clock");
    scheduler::rollover(&mut e)?;
    e.submit(200,op(vec![create("other")]), |_,_| Ok(()))?;
    e.wake(30_099)?;
    assert_eq!(e.next_wakeup(),Some(30_100));
    e.wake(30_100)?;
    assert_eq!(e.next_wakeup(),None);
    assert_eq!(e.commit(&mut Log::default())?.unwrap().time,200);
    assert_eq!(e.latest::<Instance>(2)?.unwrap().value.unwrap().state,InstanceTarget::Terminate);
    Ok(())
}

fn with_route(e: &mut Engine) -> Result<()> {
    let mut d = deployment(2,1,1);
    d.spec.networking.ingress.push(https("/"));
    e.operate(10,header(), |_| Ok(vec![
        Mutation::Create(space(0,"system").into()),
        Mutation::Create(space(1,"default").into()),
        Mutation::Create(node().into()),
        Mutation::Create(allow_nodes().into()),
        Mutation::Create(domain_policy(1).into()),
        Mutation::Create(d.into()),
    ]))?;
    e.node_connected(20,1,"addr".into())?;
    assert_eq!(e.next_wakeup(),None);
    e.set_secrets_unlocked(20,true)?;
    assert_eq!(e.next_wakeup(),Some(20));
    e.wake(20)?;
    e.commit(&mut Log::default())?;
    let a = e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    assert_eq!(a.state,Requested);
    assert_eq!(a.answering_nodes,[1]);
    assert_eq!(e.next_wakeup(),Some(300_010));
    Ok(())
}

#[test]
fn timeout_retry_and_discard_recompute_the_deadline_from_the_head() -> Result<()> {
    let (_file,mut e) = File::create("cert-timeout");
    with_route(&mut e)?;
    e.wake(300_009)?;
    assert!(!e.has_pending_writes());
    e.wake(300_010)?;
    assert_eq!(e.next_wakeup(),Some(360_010));
    e.discard();
    e.wake(300_020)?;
    assert_eq!(e.next_wakeup(),Some(360_020));
    e.commit(&mut Log::default())?;
    let a=e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    assert_eq!(a.state,Failed);
    assert_eq!(a.failure.unwrap().retry_after,360_020);
    e.wake(360_020)?;
    e.commit(&mut Log::default())?;
    assert!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.is_none());
    let a=e.latest::<AcmeIssuanceAttempt>(2)?.unwrap().value.unwrap();
    assert_eq!(a.attempt,PositiveU32(2));
    assert_eq!(a.state,Requested);
    Ok(())
}

#[test]
fn startup_disconnects_stale_sessions_and_fails_their_open_orders() -> Result<()> {
    let (file,mut e) = File::create("cert-restart");
    with_route(&mut e)?;
    e.close()?;
    let mut e=file.reopen();
    assert_eq!(e.next_wakeup(),None);
    e.start_primary(1,2,50)?;
    e.commit(&mut Log::default())?;
    assert!(!e.latest::<NodeObservedStatus>(1)?.unwrap().value.unwrap().is_connected);
    assert_eq!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap().state,Failed);
    e.set_secrets_unlocked(100,true)?;
    assert_eq!(e.next_wakeup(),Some(60_050));
    e.wake(60_050)?;
    assert_eq!(e.next_wakeup(),None);
    assert!(!e.has_pending_writes());
    e.node_connected(60_060,1,"new".into())?;
    assert_eq!(e.next_wakeup(),Some(60_060));
    Ok(())
}

fn attempt(a: &AcmeIssuanceAttempt, version: u32) -> Mutation {
    Mutation::Update { entity:a.clone().into(),version }
}

#[test]
fn issuer_reports_ready_and_issues_then_renewal_waits_for_a_publisher() -> Result<()> {
    let (_file,mut e) = File::create("cert-issued");
    with_route(&mut e)?;
    let mut a=e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap();
    a.state=ChallengePosted;
    a.challenge=Some(AcmeChallengeAnswer {
        token: NonEmptyString("token".into()),
        key_authorization: NonEmptyString("token.thumbprint".into()),
    });
    let report = |a: &AcmeIssuanceAttempt,version| scheduler::report(submission::ACME_ATTEMPT_REPORT,vec![attempt(a,version)]);
    let mut wrong=report(&a,2);
    wrong.header.author=2;
    assert!(matches!(e.submit(30,wrong, |_,_| Ok(())),Err(Error::Denied)));
    e.submit(30,report(&a,2),|_,_| Ok(()))?;
    a.ready_reports.push(AcmeChallengeReadyReport{node:1,time:40});
    e.submit(40,report(&a,3),|_,_| Ok(()))?;
    e.commit(&mut Log::default())?;
    let row=e.latest::<AcmeIssuanceAttempt>(1)?.unwrap();
    assert_eq!(row.metadata.authorship.version,PositiveU32(4));
    a = row.value.unwrap();
    assert_eq!(a.state,ChallengeReady);
    a.state=Issued;
    a.certificate=Some(AcmeIssuedCertificate {
        secret: SecretRef{secret_id:1<<52,version:PositiveU32(1)},
        not_before:100,not_after:3100,
    });
    let plaintext=b"test certificate and private key";
    let request = || scheduler::report(submission::ACME_ATTEMPT_CERTIFICATE,vec![
        Mutation::Create(Secret {
            id:0,space_id:SpaceNumber(0),
            fs:SecretFs{key:FileName("internal.acme.cert.example.org".into()),directory_id:None},
            value:Some(NonEmptyBytes(plaintext.to_vec())),sealed:None,
        }.into()),attempt(&a,5),
    ]);
    assert!(e.submit_certificate(50,request(),|_,_| Ok(()),|_,_,_,_|Err(Error::Denied)).is_err());
    assert!(!e.has_pending_writes());
    e.submit_certificate(60,request(),|_,_| Ok(()),|id,name,cert,bytes|{
        assert_eq!(id,1);
        assert_eq!(name,&a.hostname);
        assert_eq!(cert.secret.secret_id,id);
        assert_eq!(bytes,plaintext);
        Ok(SealedSecret{ smk_version:PositiveU32(1),ciphertext:NonEmptyBytes(vec![1,2]),nonce:NonEmptyBytes(vec![3]) })
    })?;
    assert_eq!(e.next_wakeup(),Some(2100));
    e.node_disconnected(70,1)?;
    let block=e.commit(&mut Log::default())?.unwrap();
    let mut encoded = Vec::new(); encode_block(&block,&mut encoded); assert!(!encoded.windows(plaintext.len()).any(|s| s==plaintext));
    assert_eq!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap().certificate.unwrap().secret.secret_id,1);
    e.wake(2100)?;
    assert!(!e.has_pending_writes());
    assert_eq!(e.next_wakeup(),None);
    e.node_connected(2200,1,"new".into())?;
    assert_eq!(e.next_wakeup(),Some(2200));
    e.wake(2200)?;
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<AcmeIssuanceAttempt>(2)?.unwrap().value.unwrap().state,Requested);
    assert_eq!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap().state,Issued);
    Ok(())
}

#[test]
fn a_deleted_route_still_has_a_claim_until_the_last_instance_finishes() -> Result<()> {
    let (_file,mut e) = File::create("cert-pinned");
    with_route(&mut e)?;
    e.submit(30,op(vec![Mutation::Delete {entity_type:EntityType::Deployment,id:2,version:2}]),|_,_| Ok(()))?;
    assert_eq!(e.next_wakeup(),Some(300_010));
    let stopped = scheduler::report(submission::INSTANCE_STATUSES,vec![scheduler::status(2,1,RunningStatus::Stopped)]);
    e.submit(40,stopped,|_,_| Ok(()))?;
    assert_eq!(e.next_wakeup(),Some(40));
    e.wake(40)?;
    assert_eq!(e.next_wakeup(),None);
    e.commit(&mut Log::default())?;
    assert_eq!(e.latest::<AcmeIssuanceAttempt>(1)?.unwrap().value.unwrap().state,Failed);
    Ok(())
}
