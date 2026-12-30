use super::*;
use client::{Client, Driver, Frame, msg, payload as p, viewer::Viewer};
use datamodel::{operations::EntityType, wire::CoreStateLeafValue};
use futures_executor::block_on;
use futures_util::FutureExt;
use runtime::tunnel::Tunnel;

struct Link<'a> {
    app: &'a runtime::Application,
    server: Tunnel,
    driver: Driver,
}
fn wire(frame: impl Into<protocol::Sent>) -> Frame {
    let frame = frame.into();
    let decoded = Frame::decode(&frame.encode()).unwrap();
    if let protocol::Sent::Frame(frame) = frame {
        assert_eq!(decoded, frame);
    }
    decoded
}
impl Link<'_> {
    fn send(&mut self) {
        let frame = self.driver.outgoing.try_recv().unwrap();
        if let Some(refusal) = self.server.receive(self.app, wire(frame)).unwrap() {
            self.driver.receive(wire(refusal)).unwrap();
        }
    }
    fn receive(&mut self) {
        let Output::Send {
            connection,
            message,
        } = next_output(self.app)
        else {
            panic!("unexpected close")
        };
        assert_eq!(connection, self.server.connection);
        let frame = self.server.output(message).unwrap();
        assert!(self.driver.receive(wire(frame)).unwrap().is_none());
    }
    fn call<F: Future>(&mut self, f: F, outputs: usize) -> F::Output {
        let mut f = std::pin::pin!(f);
        assert!(f.as_mut().now_or_never().is_none());
        self.send();
        for _ in 0..outputs {
            self.receive();
        }
        f.now_or_never().expect("reply completed the exchange")
    }
}

#[test]
fn client_login_publication_and_viewer_converge() -> Result<()> {
    let (_dir, mut rt, worker) = single("external-client", Default::default())?;
    let app = rt.application(0);
    let server = Tunnel::new(app.connect(*A)?);
    let (client, driver) = Client::connect();
    let mut link = Link {
        app,
        server,
        driver,
    };
    assert!(matches!(
        link.call(client.head(), 1),
        Err(client::Error::Refused(p::Failure {
            reason: p::Reason::Denied,
            ..
        }))
    ));
    let identity = link
        .call(
            client.resume_session(p::Credential {
                secret: vec![tag(&A), 1],
            }),
            1,
        )
        .unwrap();
    assert_eq!(identity.session_id, 88);
    let mut stream = client.subscribe_state().unwrap();
    link.send();
    link.receive();
    link.receive();
    let msg::SubscribeState::Sidecars(sidecars) = block_on(stream.next()).unwrap() else {
        panic!()
    };
    let msg::SubscribeState::Snapshot(snapshot) = block_on(stream.next()).unwrap() else {
        panic!()
    };
    let mut state = Viewer::default();
    state.apply(Arc::unwrap_or_clone(sidecars)).unwrap();
    state.apply_block(Arc::unwrap_or_clone(snapshot)).unwrap();
    let write = |name: &str| {
        identity.write(
            submission::ENTITY_WRITES,
            0,
            [Mutation::Create(
                Space {
                    id: SpaceNumber(0),
                    name: Label(name.into()),
                }
                .into(),
            )],
        )
    };
    let mut bad = write("bad");
    bad.mutations[0].header.entity_id = 42;
    assert!(matches!(
        link.call(client.entity_writes(bad), 0),
        Err(client::Error::Rejected(_))
    ));
    let receipt = link.call(client.entity_writes(write("garden")), 2).unwrap();
    let seq = receipt.block.block_seq.0;
    let (space, version) = receipt
        .core
        .as_ref()
        .unwrap()
        .changes
        .iter()
        .find_map(|c| {
            if let CoreStateLeafValue::SpaceWrapper(w) = &c.leaf.as_ref()?.value {
                Some((w.value.id.0, w.metadata.authorship.version.0))
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(version, 1);
    state.receipt(receipt.clone()).unwrap();
    assert!(state.latest(EntityType::Space, space).is_none());
    assert_eq!(state.edit_base(EntityType::Space, space).unwrap().0, 1);
    let msg::SubscribeState::Update(update) = block_on(stream.next()).unwrap() else {
        panic!()
    };
    state.apply(Arc::unwrap_or_clone(update)).unwrap();
    state.receipt(receipt).unwrap();
    assert_eq!(state.head.as_ref().unwrap().block_seq.0, seq);
    let fresh = Viewer::snapshot(link.call(client.state_snapshot(), 1).unwrap()).unwrap();
    assert_eq!(
        state.latest(EntityType::Space, space),
        fresh.latest(EntityType::Space, space)
    );
    assert!(
        matches!(state.latest(EntityType::Space,space),Some(CoreStateLeafValue::SpaceWrapper(w)) if w.value.name.0=="garden")
    );
    stream.send(msg::SubscribeState::Stop(p::Empty {})).unwrap();
    link.send();
    link.receive();
    assert!(matches!(
        block_on(stream.next()),
        Ok(msg::SubscribeState::Stopped(_))
    ));
    link.call(client.logout(), 1).unwrap();
    let mut login = client.key_login().unwrap();
    link.send();
    link.receive();
    let msg::KeyLogin::Challenge(challenge) = block_on(login.next()).unwrap() else {
        panic!()
    };
    assert_eq!(challenge.tenant, *A);
    login
        .send(msg::KeyLogin::Proof(p::KeyAssertion {
            username: "alice".into(),
            public_key: vec![0; 32],
            signature: vec![0; 64],
        }))
        .unwrap();
    link.send();
    link.receive();
    assert!(matches!(
        block_on(login.next()),
        Ok(msg::KeyLogin::Refused(_))
    ));
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn client_uploads_claims_and_reads_a_pinned_asset() -> Result<()> {
    let (_dir, mut rt, worker) = single("asset-client", Default::default())?;
    let gateway = rt.gateway();
    let app = rt.application(0);
    let (client, driver) = Client::connect();
    let server = Tunnel::new(app.connect(*A)?);
    let mut link = Link {
        app,
        server,
        driver,
    };
    let session = link
        .call(
            client.resume_session(p::Credential {
                secret: vec![tag(&A), 1],
            }),
            1,
        )
        .unwrap();
    let space = Space {
        id: SpaceNumber(0),
        name: Label("files".into()),
    };
    link.call(
        client.entity_writes(session.write(
            submission::ENTITY_WRITES,
            0,
            [Mutation::Create(space.into())],
        )),
        1,
    )
    .unwrap();

    link.call(
        client.entity_writes(session.write(submission::ENTITY_WRITES, 0, [recover_space(1)])),
        1,
    )
    .unwrap();
    let mut upload = || {
        let mut exchange = client.upload_asset(4).unwrap();
        link.send();
        link.receive();
        let msg::UploadAsset::Ready(ticket) = block_on(exchange.next()).unwrap() else {
            panic!()
        };
        upload_bytes(&gateway, Reply::Transfer(ticket), b"same").unwrap();
        link.receive();
        let msg::UploadAsset::Stored(stored) = block_on(exchange.next()).unwrap() else {
            panic!()
        };
        stored
    };
    let first = upload();
    let second = upload();
    assert_eq!(first.sha256, second.sha256);
    assert_ne!(first.content_id, second.content_id);
    let asset = files::create_asset(
        SpaceNumber(1),
        FileName("config".into()),
        None,
        first.content_id,
    );
    link.call(
        client.entity_writes(session.write(submission::ENTITY_WRITES, 0, asset)),
        1,
    )
    .unwrap();
    let mut state = Viewer::snapshot(link.call(client.state_snapshot(), 1).unwrap()).unwrap();
    let Some(CoreStateLeafValue::AssetViewWrapper(row)) = state.latest(EntityType::Asset, 1) else {
        panic!()
    };
    assert_eq!(row.value.asset.content_id, first.content_id);
    assert_eq!(row.value.sha256, first.sha256);
    assert_eq!(row.value.size_bytes, 4);
    assert!(
        state
            .latest(EntityType::AssetContent, first.content_id)
            .is_none()
    );
    let Some(CoreStateLeafValue::AssetPlacementWrapper(entry)) =
        state.latest(EntityType::AssetPlacement, 1)
    else {
        panic!("an asset has its own directory entry")
    };
    let mut placement = entry.value.clone();
    assert_eq!(placement.redacted.key.0, "config");
    placement.redacted.key = FileName("renamed".into());
    let receipt = link
        .call(
            client.entity_writes(session.write(
                submission::ENTITY_WRITES,
                0,
                [Mutation::Update {
                    entity: placement.into(),
                    version: 2,
                }],
            )),
            1,
        )
        .unwrap();
    state.receipt(receipt).unwrap();
    let Some((2, CoreStateLeafValue::AssetPlacementWrapper(entry))) =
        state.edit_base(EntityType::AssetPlacement, 1)
    else {
        panic!("only the placement advances on rename")
    };
    assert_eq!(entry.value.redacted.key.0, "renamed");
    assert!(matches!(
        state.edit_base(EntityType::Asset, 1),
        Some((1, _))
    ));
    let mut download = client
        .download_asset(AssetRef {
            asset_id: 1,
            version: PositiveU32(1),
        })
        .unwrap();
    link.send();
    link.receive();
    let msg::DownloadAsset::Ready(ticket) = block_on(download.next()).unwrap() else {
        panic!()
    };
    assert_eq!(download_bytes(&gateway, Reply::Transfer(ticket))?, b"same");
    link.receive();
    assert!(matches!(
        block_on(download.next()),
        Ok(msg::DownloadAsset::Finished(_))
    ));
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}
