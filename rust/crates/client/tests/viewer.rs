use client::{Client, Frame, msg::SubscribeState as State, payload::Empty, viewer::Viewer};
use datamodel::{
    block::{AuthorKind, BlockSeal, StreamHead},
    control::WriteTrust,
    entities::core::*,
    materialised::*,
    operations::EntityType as T,
    projections::Wrapper,
    wire::{self, CoreStateLeafValue as C},
};
use futures_executor::block_on;
use futures_util::FutureExt;

fn frame(seq: u64, changes: Vec<wire::CoreStateChange>) -> wire::BlockFrame {
    let head = StreamHead {
        hash: [0; 32],
        state_root: [0; 32],
    };
    wire::BlockFrame {
        block: BlockMeta {
            block_seq: PositiveU64(seq),
            epoch: 1,
            time: 1,
            seal: BlockSeal {
                write_seq: seq,
                core: head.clone(),
                reported: head,
                signature: vec![1],
            },
        },
        core: Some(wire::CoreFrame { changes }),
        reported: None,
        log_size_bytes: 100,
    }
}

fn message(block: wire::BlockFrame) -> wire::ViewerMessage {
    wire::ViewerMessage {
        block_seq: block.block.block_seq.0 as i64,
        block: Some(block),
        heartbeat: false,
        backup_status: None,
        ingress_diagnostics: None,
        secrets_status: None,
        node_access: None,
    }
}

fn wrapper<V>(value: V, ver: u32) -> Wrapper<V> {
    Wrapper {
        value,
        metadata: WriteMetadata {
            acceptance: Acceptance {
                block_seq: 1,
                time: 0,
                write_seq: 1,
            },
            authorship: Authorship {
                author: 9,
                version: PositiveU32(ver),
                time: 0,
                author_kind: AuthorKind::User,
                session: None,
            },
        },
    }
}

fn value(id: u64, ver: u32) -> wire::CoreStateChange {
    let leaf = C::PlainValueWrapper(wrapper(
        PlainValue::from(LogicalPlainValue {
            id,
            space_id: SpaceNumber(1),
            value: "test".into(),
        }),
        ver,
    ));
    wire::CoreStateChange {
        path: vec![2, 1, 4, id, 2, ver.into()],
        removed: false,
        leaf: Some(wire::CoreStateLeaf { value: leaf }),
    }
}
fn placement(id: u64, name: &str, ver: u32) -> wire::CoreStateChange {
    let leaf = C::PlainValuePlacementWrapper(wrapper(
        PlainValuePlacement::from(LogicalPlainValuePlacement {
            plain_value_id: id,
            space_id: SpaceNumber(1),
            key: FileName(name.into()),
            directory_id: None,
        }),
        ver,
    ));
    wire::CoreStateChange {
        path: vec![2, 1, 4, id, 3],
        removed: false,
        leaf: Some(wire::CoreStateLeaf { value: leaf }),
    }
}

fn gone(path: Vec<u64>) -> wire::CoreStateChange {
    wire::CoreStateChange {
        path,
        removed: true,
        leaf: None,
    }
}

#[test]
fn ingress_retarget_and_access_loss_replace_the_visible_index() {
    let path = vec![2, 1, 9, 7];
    let ingress = |deployment_id, version| {
        let value = Ingress {
            id: 7,
            hostname: Hostname("api.example".into()),
            listen: vec![],
            config: IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
                host_port: None,
                target: IngressTarget {
                    deployment_id,
                    container_port: Port(8443),
                },
            }),
        };
        wire::CoreStateChange {
            path: path.clone(),
            removed: false,
            leaf: Some(wire::CoreStateLeaf {
                value: C::IngressWrapper(wrapper(value, version)),
            }),
        }
    };
    let mut viewer = Viewer::snapshot(message(frame(1, vec![ingress(3, 1)]))).unwrap();
    assert_eq!(viewer.ingresses_for_deployment(3).next().unwrap().id, 7);
    let moved = frame(2, vec![ingress(5, 2)]);
    viewer.receipt(moved.clone()).unwrap();
    assert_eq!(viewer.edit_base(T::Ingress, 7).unwrap().0, 2);
    assert!(viewer.ingresses_for_deployment(5).next().is_none());
    viewer.apply_block(moved).unwrap();
    assert!(viewer.ingresses_for_deployment(3).next().is_none());
    assert!(viewer.version(T::Ingress, 7, 1).is_none());
    assert_eq!(viewer.ingresses_for_deployment(5).next().unwrap().id, 7);
    viewer.rebuild_indexes();
    assert_eq!(viewer.ingresses_for_deployment(5).next().unwrap().id, 7);
    viewer.apply_block(frame(3, vec![gone(path)])).unwrap();
    assert!(viewer.latest(T::Ingress, 7).is_none());
    assert!(viewer.ingresses_for_deployment(5).next().is_none());
}

#[test]
fn swaps_pins_receipts_and_access_loss() {
    let mut viewer = Viewer::snapshot(message(frame(
        1,
        vec![
            value(1, 1),
            placement(1, "a", 1),
            value(2, 1),
            placement(2, "b", 1),
        ],
    )))
    .unwrap();
    let swap = frame(4, vec![placement(1, "b", 2), placement(2, "a", 2)]);
    viewer.receipt(swap.clone()).unwrap();
    assert_eq!(viewer.edit_base(T::PlainValuePlacement, 1).unwrap().0, 2);
    assert_eq!(viewer.edit_base(T::PlainValue, 1).unwrap().0, 1);
    assert_eq!(
        viewer.vault_entry(Some(1), None, "a"),
        viewer.latest(T::PlainValue, 1)
    );
    viewer.apply_block(swap).unwrap();
    assert_eq!(
        viewer.vault_entry(Some(1), None, "a"),
        viewer.latest(T::PlainValue, 2)
    );
    assert_eq!(
        viewer.vault_entry(Some(1), None, "b"),
        viewer.latest(T::PlainValue, 1)
    );
    viewer.rebuild_indexes();
    assert_eq!(
        viewer.vault_entry(Some(1), None, "a"),
        viewer.latest(T::PlainValue, 2)
    );
    assert!(viewer.version(T::PlainValuePlacement, 1, 1).is_none());
    viewer.apply_block(frame(5, vec![value(1, 2)])).unwrap();
    assert_eq!(
        viewer.vault_entry(Some(1), None, "b"),
        viewer.version(T::PlainValue, 1, 2)
    );
    assert!(viewer.version(T::PlainValue, 1, 1).is_some());
    let mut invalid = gone(vec![2, 1]);
    invalid.removed = false;
    assert!(
        viewer
            .apply_block(frame(6, vec![gone(vec![2]), invalid]))
            .is_err()
    );
    assert!(viewer.vault_entry(Some(1), None, "a").is_some());
    let remove = frame(10, vec![gone(vec![2, 1])]);
    viewer.receipt(remove.clone()).unwrap();
    assert!(viewer.edit_base(T::PlainValue, 2).is_none());
    viewer.apply_block(remove).unwrap();
    viewer
        .receipt(frame(4, vec![placement(1, "b", 2)]))
        .unwrap();
    assert!(viewer.edit_base(T::PlainValue, 1).is_none());
    assert!(viewer.vault_entry(Some(1), None, "b").is_none());
    assert!(viewer.version(T::PlainValue, 1, 1).is_none());
}

#[test]
fn stop_drains_updates_in_flight() {
    let (client, mut transport) = Client::connect();
    let mut following = std::pin::pin!(client.follow_state());
    assert!(following.as_mut().now_or_never().is_none());
    let id = transport.outgoing.try_recv().unwrap().id;
    let send = |driver: &mut client::Driver, v: State| {
        let f = Frame {
            id,
            message: v.into(),
        };
        driver.receive(Frame::decode(&f.encode()).unwrap()).unwrap();
    };
    send(&mut transport, State::Snapshot(frame(1, vec![]).into()));
    let live = block_on(following).unwrap();
    let mut stop = std::pin::pin!(live.stop());
    assert!(stop.as_mut().now_or_never().is_none());
    assert_eq!(transport.outgoing.try_recv().unwrap().id, id);
    send(
        &mut transport,
        State::Update(message(frame(5, vec![value(1, 1), placement(1, "a", 1)])).into()),
    );
    send(&mut transport, State::Stopped(Empty {}));
    let viewer = block_on(stop).unwrap();
    assert!(viewer.vault_entry(Some(1), None, "a").is_some());
    assert_eq!(viewer.head.unwrap().block_seq.0, 5);
}

#[test]
fn dropped_state_opener_stops_after_sidecar_and_snapshot() {
    let (client, mut driver) = Client::connect();
    drop(client.subscribe_state().unwrap());
    let id = driver.outgoing.try_recv().unwrap().id;
    let mut sidecar = message(frame(1, vec![]));
    sidecar.block = None;
    driver
        .receive(Frame {
            id,
            message: State::Sidecars(sidecar.into()).into(),
        })
        .unwrap();
    assert!(driver.outgoing.try_recv().is_err());
    driver
        .receive(Frame {
            id,
            message: State::Snapshot(frame(1, vec![]).into()).into(),
        })
        .unwrap();
    assert!(matches!(
        driver.outgoing.try_recv().unwrap().message,
        client::Message::SubscribeState(State::Stop(_))
    ));
}

#[test]
fn key_revocation_receipt_needs_no_visible_leaves() {
    use client::{
        msg::RevokeAgentSigningKey,
        payload::{SessionInfo, SessionKind},
    };
    use datamodel::operation_id::client::REVOKE_AGENT_SIGNING_KEY;

    let (client, mut driver) = Client::connect();
    let session = SessionInfo {
        session_id: 4,
        principal_id: 1,
        observed_block: 6,
        write_trust: WriteTrust::VerifiedWrites,
        cluster: [4; 32],
        kind: SessionKind::Agent,
        expires_at: 5000,
    };
    let request = session.write(REVOKE_AGENT_SIGNING_KEY, 100, []);
    let mut written = std::pin::pin!(client.revoke_agent_signing_key(request));
    assert!(written.as_mut().now_or_never().is_none());
    let id = driver.outgoing.try_recv().unwrap().id;
    let mut receipt = frame(7, vec![]);
    receipt.core = None;
    let response = Frame {
        id,
        message: RevokeAgentSigningKey::Written(receipt).into(),
    };
    driver
        .receive(Frame::decode(&response.encode()).unwrap())
        .unwrap();
    let reply = block_on(written).unwrap();
    assert!(reply.core.is_none() && reply.reported.is_none());
    Viewer::default().receipt(reply).unwrap();
}

fn session_view(value: C, child: u64) -> (Viewer, client::payload::SessionInfo) {
    let change = wire::CoreStateChange {
        path: vec![4, 3, child, 4],
        removed: false,
        leaf: Some(wire::CoreStateLeaf { value }),
    };
    let viewer = Viewer::snapshot(message(frame(5, vec![change]))).unwrap();
    let caller = client::payload::SessionInfo {
        session_id: 4,
        principal_id: 3,
        observed_block: 5,
        write_trust: WriteTrust::VerifiedWrites,
        cluster: [1; 32],
        kind: client::payload::SessionKind::User,
        expires_at: 5000,
    };
    (viewer, caller)
}

#[test]
fn user_sign_out_proposes_only_the_status_change_and_handles_an_empty_receipt() {
    use client::{msg::RevokeSession, payload::SessionKind};
    use datamodel::{
        entities::reported::{LogicalUserSession, UserSession, UserSessionStatus},
        operation_id::client::REVOKE_SESSION,
        operations::Mutation,
    };
    let mut session = UserSession::from(LogicalUserSession {
        id: 4,
        session_id: NonEmptyString("session".into()),
        user_id: 3,
        lifetime: 5000,
        status: UserSessionStatus::Active,
        requesting_address: "10.1.2.3".into(),
        user_agent: "browser".into(),
        token_hash: Some(NonEmptyBytes(vec![8; 32])),
        user_key_id: Some(2),
    });
    let (mut view, caller) = session_view(C::UserSessionWrapper(wrapper(session.clone(), 1)), 3);
    let prepare = |v: &Viewer| v.session_revocation(&caller, SessionKind::User, 4, 100);
    assert!(prepare(&Viewer::default()).unwrap().is_none());
    let request = prepare(&view).unwrap().unwrap();
    assert_eq!(request.header.operation_id, REVOKE_SESSION);
    assert_eq!(request.header.author_kind, AuthorKind::User);
    assert_eq!(request.header.author_time, 100);
    assert!(request.header.session.is_none() && request.signature.is_none());
    session.unredacted.status = UserSessionStatus::Revoked;
    assert_eq!(
        request.mutations,
        [Mutation::Update {
            entity: session.into(),
            version: 2
        }
        .into()]
    );
    let (client, mut driver) = Client::connect();
    let mut written = std::pin::pin!(client.revoke_session(request));
    assert!(written.as_mut().now_or_never().is_none());
    let id = driver.outgoing.try_recv().unwrap().id;
    let mut receipt = frame(6, vec![]);
    receipt.core = None;
    let response = Frame {
        id,
        message: RevokeSession::Written(receipt).into(),
    };
    driver
        .receive(Frame::decode(&response.encode()).unwrap())
        .unwrap();
    view.receipt(block_on(written).unwrap()).unwrap();
}

#[test]
fn agent_session_updates_keep_the_full_credential_and_next_version() {
    use client::payload::SessionKind;
    use datamodel::{
        entities::reported::{
            AgentSession, AgentSessionStatus::*, AgentToken, LogicalAgentSession,
        },
        operation_id::client::REVOKE_AGENT_SESSION,
        operations::Mutation,
    };
    for (status, version, next) in [
        (Pending, 1, Rejected),
        (Approved, 2, Revoked),
        (Active, 3, Revoked),
    ] {
        let mut session = AgentSession::from(LogicalAgentSession {
            id: 4,
            session_id: NonEmptyString("agent".into()),
            user_id: 3,
            status,
            requesting_address: "10.1.2.3".into(),
            approval_code: Some(NonEmptyString("code".into())),
            token: Some(AgentToken {
                prefix: NonEmptyString("prefix".into()),
                lifetime: 5000,
                hash: Some(NonEmptyBytes(vec![5; 32])),
            }),
            invite: Some(8),
            requested_signing_key: Some([7; 32]),
            signing_key_id: (status != Pending).then_some(9),
        });
        let (view, mut caller) =
            session_view(C::AgentSessionWrapper(wrapper(session.clone(), version)), 2);
        session.unredacted.status = next;
        let expected = Mutation::Update {
            entity: session.into(),
            version: version + 1,
        };
        let prepare = |caller: &client::payload::SessionInfo| {
            view.session_revocation(caller, SessionKind::Agent, 4, 100)
        };
        for trust in [WriteTrust::VerifiedWrites, WriteTrust::TrustedLeader] {
            caller.write_trust = trust;
            let proposal = prepare(&caller).unwrap().unwrap();
            assert_eq!(proposal.header.operation_id, REVOKE_AGENT_SESSION);
            assert_eq!(proposal.header.author_kind, AuthorKind::User);
            assert!(proposal.header.session.is_none() && proposal.signature.is_none());
            assert_eq!(proposal.mutations, [expected.clone().into()]);
        }
        if status == Active {
            caller.kind = SessionKind::Agent;
            let proposal = prepare(&caller).unwrap().unwrap();
            assert_eq!(proposal.header.author_kind, AuthorKind::Agent);
            assert_eq!(proposal.mutations, [expected.into()]);
            caller.session_id += 1;
            assert!(prepare(&caller).is_err());
        }
        caller.kind = SessionKind::User;
        caller.principal_id += 1;
        assert!(prepare(&caller).is_err());
    }
}
