use client::{Client, Error, ExchangeId, Frame, Message, msg, payload::*, protocol};
use futures_executor::block_on;
use futures_util::FutureExt;

#[test]
fn key_login_challenge_and_proof_round_trip() {
    let (client, mut driver) = Client::connect();
    let mut login = client.key_login().unwrap();
    let start = driver.outgoing.try_recv().unwrap();
    assert!(matches!(
        start.message,
        Message::KeyLogin(msg::KeyLogin::Begin(_))
    ));
    let challenge = msg::KeyLogin::Challenge(KeyChallenge {
        tenant: [1; 32],
        challenge: [2; 32],
    });
    let response = Frame {
        id: start.id,
        message: challenge.clone().into(),
    };
    driver
        .receive(Frame::decode(&response.encode()).unwrap())
        .unwrap();
    assert_eq!(block_on(login.next()).unwrap(), challenge);
    let proof = msg::KeyLogin::Proof(KeyAssertion {
        username: "alice".into(),
        public_key: vec![3; 32],
        signature: vec![4; 64],
    });
    login.send(proof.clone()).unwrap();
    let frame = driver.outgoing.try_recv().unwrap();
    assert_eq!(
        Frame::decode(&frame.encode()).unwrap(),
        Frame {
            id: start.id,
            message: proof.into()
        }
    );
}

#[test]
fn a_session_release_binds_the_observed_block_recipient_and_signer() {
    use datamodel::{
        control::WriteTrust,
        entities::core::{PositiveU32, SecretRef},
    };
    use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

    let pin = SecretRef {
        secret_id: 11,
        version: PositiveU32(3),
    };
    for write_trust in [WriteTrust::VerifiedWrites, WriteTrust::TrustedLeader] {
        for (kind, requester) in [
            (SessionKind::User, Requester::UserSigningKey),
            (SessionKind::Agent, Requester::AgentSigningKey),
            (SessionKind::Instance, Requester::InstanceSession),
            (SessionKind::ClusterInstance, Requester::InstanceSession),
        ] {
            let (client, mut driver) = Client::connect();
            assert!(
                client
                    .resume_session(Credential { secret: vec![1] })
                    .now_or_never()
                    .is_none()
            );
            let id = driver.outgoing.try_recv().unwrap().id;
            driver
                .receive(Frame {
                    id,
                    message: msg::ResumeSession::Authenticated(SessionInfo {
                        cluster: [9; 32],
                        write_trust,
                        observed_block: 5,
                        kind,
                        session_id: 7,
                        expires_at: i64::MAX,
                        principal_id: 1,
                    })
                    .into(),
                })
                .unwrap();
            let mut key = client::ReleaseSigner {
                cluster: [8; 32],
                id: if requester == Requester::InstanceSession {
                    7
                } else {
                    19
                },
                key: Ed25519KeyPair::from_seed_unchecked(&[3; 32])
                    .unwrap()
                    .into(),
            };
            assert!(client.release_request(pin.clone(), &key, [4; 32]).is_err());
            key.cluster = [9; 32];
            if requester == Requester::InstanceSession {
                key.id = 8;
                assert!(client.release_request(pin.clone(), &key, [4; 32]).is_err());
                key.id = 7;
            }
            let (first, _) = client.release_request(pin.clone(), &key, [4; 32]).unwrap();
            assert_eq!(first.context.observed_block, 5);
            assert!(client.head().now_or_never().is_none());
            let id = driver.outgoing.try_recv().unwrap().id;
            driver
                .receive(Frame {
                    id,
                    message: msg::Head::Result(CommittedHead { seq: Some(9) }).into(),
                })
                .unwrap();
            let (mut request, _) = client.release_request(pin.clone(), &key, [4; 32]).unwrap();
            assert_ne!(first.recipient, request.recipient);
            assert_eq!(request.context.observed_block, 9);
            assert_eq!(request.context.reference, pin);
            assert_eq!(request.context.requester, requester);
            assert_eq!(request.context.requester_id, key.id);
            let public = UnparsedPublicKey::new(&ED25519, key.key.public_key());
            let signature = request.signature;
            public.verify(&request.digest(), &signature).unwrap();
            request.recipient = first.recipient;
            assert!(public.verify(&request.digest(), &signature).is_err());
            assert!(driver.outgoing.try_recv().is_err());
        }
    }
}

#[test]
fn reverse_query_interleaves_with_client_operations_and_streams() {
    let (client, mut driver) = Client::connect();
    let mut upload = client.upload_asset(3).unwrap();
    let id = driver.outgoing.try_recv().unwrap().id;
    assert_eq!(id, ExchangeId(1));
    let mut head = std::pin::pin!(client.head());
    assert!(head.as_mut().now_or_never().is_none());
    let second = driver.outgoing.try_recv().unwrap().id;
    let request = Frame {
        id: ExchangeId(2),
        message: msg::ClusterPrepareOutput::Request(DeploymentVersion {
            deployment_id: 1,
            version: 2,
        })
        .into(),
    };
    let reverse = driver.receive(request).unwrap().unwrap();
    client
        .respond(reverse.id, msg::ClusterPrepareOutput::Chunk(vec![42]))
        .unwrap();
    assert_eq!(driver.outgoing.try_recv().unwrap().id, reverse.id);
    driver
        .receive(Frame {
            id: second,
            message: msg::Head::Result(CommittedHead { seq: Some(5) }).into(),
        })
        .unwrap();
    assert_eq!(block_on(head).unwrap().seq, Some(5));
    assert_eq!(
        upload.send(msg::UploadAsset::Begin(3)),
        Err(Error::Protocol(protocol::Error::UnexpectedMessage))
    );
    driver
        .receive(Frame {
            id,
            message: msg::UploadAsset::Ready(TransferTicket {
                token: "test".into(),
                size_bytes: 3,
            })
            .into(),
        })
        .unwrap();
    assert!(matches!(
        block_on(upload.next()),
        Ok(msg::UploadAsset::Ready(_))
    ));
    client
        .respond(reverse.id, msg::ClusterPrepareOutput::Finished(Empty {}))
        .unwrap();
    assert_eq!(
        client.respond(reverse.id, msg::ClusterPrepareOutput::Finished(Empty {})),
        Err(Error::Ended)
    );
    driver
        .receive(Frame {
            id,
            message: msg::UploadAsset::Stored(StoredContent {
                content_id: 3,
                expires_at: 100,
                sha256: [1; 32],
                size_bytes: 3,
            })
            .into(),
        })
        .unwrap();
    assert!(matches!(
        block_on(upload.next()),
        Ok(msg::UploadAsset::Stored(_))
    ));
    assert_eq!(block_on(upload.next()), Err(Error::Ended));
}

#[test]
fn disconnect_does_not_retry_a_write_or_keep_old_calls_live() {
    let (client, mut driver) = Client::connect();
    let mut write = std::pin::pin!(client.reset_nix_store("repo".into()));
    assert!(write.as_mut().now_or_never().is_none());
    assert!(matches!(
        driver.outgoing.try_recv().unwrap().message,
        Message::ResetNixStore(_)
    ));
    drop(driver);
    assert_eq!(block_on(write), Err(Error::Disconnected));
    assert_eq!(block_on(client.head()), Err(Error::Disconnected));
    let (_new, mut driver) = Client::connect();
    assert!(driver.outgoing.try_recv().is_err());
}

#[test]
fn wrong_reply_terminates_the_connection() {
    let (client, mut driver) = Client::connect();
    let mut pending = std::pin::pin!(client.head());
    assert!(pending.as_mut().now_or_never().is_none());
    let id = driver.outgoing.try_recv().unwrap().id;
    let result = driver.receive(Frame {
        id,
        message: msg::Logout::LoggedOut(Empty {}).into(),
    });
    assert_eq!(
        result,
        Err(Error::Protocol(protocol::Error::UnexpectedMessage))
    );
    assert_eq!(block_on(pending), Err(Error::Disconnected));
}

#[test]
fn dropping_while_opening_stops_the_subscription_after_the_head() {
    let (client, mut driver) = Client::connect();
    drop(client.subscribe(Follow { series: None }).unwrap());
    let id = driver.outgoing.try_recv().unwrap().id;
    assert!(driver.outgoing.try_recv().is_err());
    driver
        .receive(Frame {
            id,
            message: msg::Subscribe::Subscribed(CommittedHead { seq: None }).into(),
        })
        .unwrap();
    let stop = driver.outgoing.try_recv().unwrap();
    assert_eq!(stop.id, id);
    assert!(matches!(
        stop.message,
        Message::Subscribe(msg::Subscribe::Stop(_))
    ));
    driver
        .receive(Frame {
            id,
            message: msg::Subscribe::Committed(1).into(),
        })
        .unwrap();
    driver
        .receive(Frame {
            id,
            message: msg::Subscribe::Stopped(Empty {}).into(),
        })
        .unwrap();
    assert!(driver.outgoing.try_recv().is_err());
}

#[test]
fn admission_keeps_dropped_exchanges_until_the_server_finishes() {
    let (client, mut driver) = Client::connect();
    for n in 0..client::MAX_EXCHANGES {
        drop(client.upload_asset(n as u64).unwrap());
        driver.outgoing.try_recv().unwrap();
    }
    assert_eq!(block_on(client.head()), Err(Error::Busy));
    assert!(driver.outgoing.try_recv().is_err());
    driver
        .receive(Frame {
            id: ExchangeId(1),
            message: msg::UploadAsset::Refused(Failure {
                reason: Reason::Denied,
                detail: String::new(),
            })
            .into(),
        })
        .unwrap();
    let mut head = std::pin::pin!(client.head());
    assert!(head.as_mut().now_or_never().is_none());
    let id = driver.outgoing.try_recv().unwrap().id;
    assert_eq!(id, ExchangeId(129));
    driver
        .receive(Frame {
            id,
            message: msg::Head::Result(CommittedHead { seq: Some(9) }).into(),
        })
        .unwrap();
    assert_eq!(block_on(head).unwrap().seq, Some(9));
}

#[test]
fn slow_subscription_reports_a_gap_and_stops_without_breaking_other_calls() {
    let (client, mut driver) = Client::connect();
    let mut stream = client.subscribe(Follow { series: None }).unwrap();
    let id = driver.outgoing.try_recv().unwrap().id;
    driver
        .receive(Frame {
            id,
            message: msg::Subscribe::Subscribed(CommittedHead { seq: None }).into(),
        })
        .unwrap();
    block_on(stream.next()).unwrap();
    for seq in 1..=client::MAX_BUFFERED_MESSAGES as u64 + 2 {
        driver
            .receive(Frame {
                id,
                message: msg::Subscribe::Committed(seq).into(),
            })
            .unwrap();
    }
    // Racing a manual stop with the automatic one must still let us drain.
    assert_eq!(
        stream.send(msg::Subscribe::Stop(Empty {})),
        Err(Error::Ended)
    );
    let stop = driver.outgoing.try_recv().unwrap();
    assert_eq!(stop.id, id);
    assert!(matches!(
        stop.message,
        Message::Subscribe(msg::Subscribe::Stop(_))
    ));
    assert!(driver.outgoing.try_recv().is_err());
    driver
        .receive(Frame {
            id,
            message: msg::Subscribe::Stopped(Empty {}).into(),
        })
        .unwrap();
    for seq in 1..=client::MAX_BUFFERED_MESSAGES as u64 {
        assert_eq!(
            block_on(stream.next()).unwrap(),
            msg::Subscribe::Committed(seq)
        );
    }
    assert_eq!(block_on(stream.next()), Err(Error::Lagged));
    assert_eq!(block_on(stream.next()), Err(Error::Ended));
    assert!(client.subscribe_state().is_ok());
}

#[test]
fn session_size_limit_changes_only_after_successful_authentication() {
    use protocol::framing::{GUEST_LIMIT, SESSION_LIMIT};
    let (client, mut driver) = Client::connect();
    let large = || Credential {
        secret: vec![1; GUEST_LIMIT],
    };
    assert!(matches!(
        block_on(client.resume_session(large())),
        Err(Error::MessageTooLarge {
            limit: GUEST_LIMIT,
            ..
        })
    ));
    assert!(driver.outgoing.try_recv().is_err());
    // Abandon the waiter. The session change still applies to this tunnel.
    assert!(
        client
            .resume_session(Credential { secret: vec![7] })
            .now_or_never()
            .is_none()
    );
    let id = driver.outgoing.try_recv().unwrap().id;
    assert_eq!(id, ExchangeId(1));
    driver
        .receive(Frame {
            id,
            message: msg::ResumeSession::Authenticated(SessionInfo {
                cluster: [0; 32],
                write_trust: datamodel::control::WriteTrust::TrustedLeader,
                observed_block: 1,
                kind: SessionKind::User,
                session_id: 1,
                expires_at: 100,
                principal_id: 1,
            })
            .into(),
        })
        .unwrap();
    let key = client::ReleaseSigner {
        cluster: [0; 32],
        id: 42,
        key: ring::signature::Ed25519KeyPair::from_seed_unchecked(&[3; 32])
            .unwrap()
            .into(),
    };
    let (release, _) = client
        .release_request(
            datamodel::entities::core::SecretRef {
                secret_id: 3,
                version: datamodel::entities::core::PositiveU32(1),
            },
            &key,
            [4; 32],
        )
        .unwrap();
    assert_eq!(release.context.requester, Requester::UserSigningKey);
    assert_eq!(release.context.requester_id, key.id);
    assert_ne!(release.signature, [0; 64]);
    assert!(client.resume_session(large()).now_or_never().is_none());
    let id = driver.outgoing.try_recv().unwrap().id;
    driver
        .receive(Frame {
            id,
            message: msg::ResumeSession::Refused(Failure {
                reason: Reason::Denied,
                detail: String::new(),
            })
            .into(),
        })
        .unwrap();
    assert!(matches!(
        block_on(client.resume_session(Credential {
            secret: vec![1; SESSION_LIMIT]
        })),
        Err(Error::MessageTooLarge {
            limit: SESSION_LIMIT,
            ..
        })
    ));
    assert!(client.logout().now_or_never().is_none());
    let id = driver.outgoing.try_recv().unwrap().id;
    driver
        .receive(Frame {
            id,
            message: msg::Logout::LoggedOut(Empty {}).into(),
        })
        .unwrap();
    assert!(matches!(
        block_on(client.resume_session(large())),
        Err(Error::MessageTooLarge {
            limit: GUEST_LIMIT,
            ..
        })
    ));
}

#[test]
fn overview_keeps_live_samples_when_another_target_is_refused() {
    let (client, mut driver) = Client::connect();
    let targets = [4, 7].map(|id| WorkloadFilter {
        deployment_id: Some(id),
        node_id: None,
        component: None,
        version: None,
        instance_id: None,
        run: None,
    });
    let mut query = std::pin::pin!(client.overview_metrics(targets.to_vec()));
    assert!(query.as_mut().now_or_never().is_none());
    let [first, second] = targets.map(|scope| {
        let frame = driver.outgoing.try_recv().unwrap();
        let Message::Metrics(msg::Metrics::Request(request)) = frame.message else {
            panic!()
        };
        assert_eq!(request.scope, MetricsQueryScope::WorkloadFilter(scope));
        frame.id
    });
    driver
        .receive(Frame {
            id: second,
            message: msg::Metrics::Refused(Failure {
                reason: Reason::Denied,
                detail: "private".into(),
            })
            .into(),
        })
        .unwrap();
    let live = Sample {
        time: 15,
        ..Default::default()
    };
    driver
        .receive(Frame {
            id: first,
            message: msg::Metrics::Result(MetricResults {
                data: MetricResultsData::Latest(MetricResultsLatest {
                    samples: vec![
                        live.clone(),
                        Sample {
                            terminal: true,
                            ..Default::default()
                        },
                    ],
                    volumes: vec![],
                }),
                warnings: vec![],
            })
            .into(),
        })
        .unwrap();
    let reply = block_on(query).unwrap();
    assert_eq!(reply.warnings, ["private"]);
    let MetricResultsData::Latest(rows) = reply.data else {
        panic!()
    };
    assert_eq!(rows.samples, [live]);
}
