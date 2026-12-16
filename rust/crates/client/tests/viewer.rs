use client::{Client, Frame, msg::SubscribeState as State, payload::Empty, viewer::Viewer};
use datamodel::{
    block::{AuthorKind, BlockSeal, StreamHead},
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
        write_seq: 0,
        hash: [0; 32],
        state_root: [0; 32],
    };
    wire::BlockFrame {
        block: BlockMeta {
            block_seq: PositiveU64(seq),
            epoch: 1,
            time: 1,
            seal: BlockSeal {
                core: head.clone(),
                reported: head,
                signature: NonEmptyBytes(vec![1]),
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

fn value(id: u64, name: &str, ver: u32) -> wire::CoreStateChange {
    let leaf = C::PlainValueWrapper(wrapper(
        PlainValue::from(LogicalPlainValue {
            id,
            space_id: SpaceNumber(1),
            key: FileName(name.into()),
            directory_id: None,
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
    let mut viewer =
        Viewer::snapshot(message(frame(1, vec![value(1, "a", 1), value(2, "b", 1)]))).unwrap();
    let swap = frame(4, vec![value(1, "b", 2), value(2, "a", 2)]);
    viewer.receipt(swap.clone()).unwrap();
    assert_eq!(viewer.edit_base(T::PlainValue, 1).unwrap().0, 2);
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
    viewer.receipt(frame(4, vec![value(1, "b", 2)])).unwrap();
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
        State::Update(message(frame(5, vec![value(1, "a", 1)])).into()),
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
