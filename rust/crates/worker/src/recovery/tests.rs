use super::*;
use crate::tests::config;
use client::{Frame, Message, msg, protocol::framing, websocket::Packet};
use datamodel::{
    control::{SignatureRole, WriteTrust},
    protocols::ClusterBootstrap,
    wire::*,
};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;

async fn answer(listener: &TcpListener, pages: [ControlSequence; 2]) -> Result<()> {
    let (socket, _) = listener.accept().await?;
    let mut ws = tokio_tungstenite::accept_async(socket).await?;
    for (index, control) in pages.into_iter().enumerate() {
        let bytes = ws.next().await.unwrap()?.into_data();
        let body = framing::Decoder::default()
            .push(bytes, framing::SESSION_LIMIT)
            .unwrap()
            .unwrap();
        let frame = Frame::decode(&body).unwrap();
        assert!(matches!(
            frame.message,
            Message::ReadControl(msg::ReadControl::Request(q)) if q.after.as_ref().unwrap().control_seq.0+1 == control.first.0
        ));
        let reply = ClusterBootstrap {
            publication: None,
            more: index == 0,
            control,
            connectivity: Default::default(),
        };
        let answer = Frame {
            id: frame.id,
            message: msg::ReadControl::Result(Box::new(reply)).into(),
        }
        .encode();
        for packet in framing::chunks(answer.into()).unwrap() {
            ws.send(Packet::Binary(packet)).await?;
        }
    }
    ws.next().await;
    Ok(())
}

#[tokio::test]
async fn discovery_follows_signed_rotations_and_preserves_the_pin_across_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut cfg = config(&dir);
    enrollment::initialize_identity(&cfg.data)?;
    let root = crate::tests::root();
    let founding = crate::tests::founding(1, WriteTrust::VerifiedWrites, root.bundle());
    let (first, mut at) = crate::tests::founded(&founding);
    let signer = root.signer(&at.state).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    cfg.recovery_endpoint = Some(format!(
        "ws://localhost:{}/tunnel",
        listener.local_addr()?.port()
    ));
    enrollment::configure_trust(
        &cfg.data,
        None,
        Some(&hex::encode(at.cluster_id)),
        None,
        false,
    )?;
    let mut store = Store::open(&cfg, 2)?;
    let mut writes = vec![first];
    let initial = crate::tests::sequence(1, &writes);
    fs::write(cfg.data.join("member/node.id"), "2")?;
    store.save_control(Some(&initial), true)?;
    store.begin_connection(Some(control::leader(&at.state).keys.clone()));
    let mut forged = initial.clone();
    forged.writes[0].changes.mutations.pop();
    assert!(store.save_control(Some(&forged), true).is_err());
    for pin in [[6; 32], [7; 32], [9; 32]] {
        let owner = control::leader(&at.state);
        let mut keys = owner.keys.clone();
        keys.tls_key_fingerprint = Some(pin);
        let (write, next) = crate::tests::decided(&at, &[(&signer, SignatureRole::Root)], |d| {
            d.replace_keys(owner.id, keys)
        });
        writes.push(write);
        at = next;
    }
    let latest = [
        crate::tests::sequence(3, &writes[2..3]),
        crate::tests::sequence(4, &writes[3..]),
    ];
    // A live change is durable before it interrupts the old tunnel.
    assert!(
        store
            .save_control(Some(&crate::tests::sequence(1, &writes[..2])), true)
            .is_err()
    );
    assert_eq!(store.control()?.control_seq, 2);
    store.begin_connection(None);
    let routes = ClusterConnectivity {
        public: vec![],
        member: vec![MemberEndpoint {
            address: "10.0.0.2:9100".into(),
            principal_id: None,
        }],
    };
    store.remember_routes(&routes)?;
    tokio::try_join!(recover(&cfg, &mut store), answer(&listener, latest))?;
    assert_eq!(store.control()?, &at);
    drop(store);
    let mut store = Store::open(&cfg, 2)?;
    assert_eq!(store.routes()?, routes);
    assert!(store.save_control(Some(&initial), true).is_err());
    assert_eq!(store.control()?, &at);
    drop(store);
    assert!(crate::import_control(&cfg.data, initial).is_err());
    let owner = control::leader(&at.state);
    let mut keys = owner.keys.clone();
    keys.tls_key_fingerprint = Some([8; 32]);
    let (write, next) = crate::tests::decided(&at, &[(&signer, SignatureRole::Root)], |d| {
        d.replace_keys(owner.id, keys)
    });
    assert_eq!(
        crate::import_control(&cfg.data, crate::tests::sequence(5, &[write]))?,
        5
    );
    assert_eq!(Store::open(&cfg, 2)?.control()?, &next);
    Ok(())
}

#[test]
fn recovery_prefers_explicit_configuration_then_enrolment_then_the_release_origin() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut cfg = config(&tmp);
    assert!(endpoint(&cfg).is_err());
    cfg.releases = Some(installer::Source::Server {
        url: "https://releases.example/builds".into(),
        ca: None,
    });
    assert_eq!(endpoint(&cfg)?.as_str(), "wss://releases.example/tunnel");
    fs::create_dir(cfg.data.join("member"))?;
    fs::write(
        cfg.data.join("member/authority"),
        format!("{}\nhttps://legacy.example", hex::encode([7; 32])),
    )?;
    assert_eq!(endpoint(&cfg)?.as_str(), "wss://legacy.example/tunnel");
    fs::write(
        cfg.data.join("member/recovery-endpoint"),
        "wss://original.example/tunnel",
    )?;
    assert_eq!(endpoint(&cfg)?.as_str(), "wss://original.example/tunnel");
    cfg.recovery_endpoint = Some("wss://public.example/tunnel".into());
    assert_eq!(endpoint(&cfg)?.as_str(), "wss://public.example/tunnel");
    for invalid in [
        "ws://public.example/tunnel",
        "wss://user@public.example/tunnel",
        "wss://public.example/tunnel?x=1",
        "wss://public.example/tunnel#invite",
    ] {
        assert!(tunnel(invalid).is_err());
    }
    Ok(())
}
