use super::*;
use crate::{now, tests::config};
use application::pki::{Authority, NodeKey};
use auth::node::Seed;
use client::{Frame, Message, msg, payload::NodeCertificate, protocol::framing, websocket::Packet};
use datamodel::{
    control::{SignatureRole, WriteTrust},
    entities::core::*,
};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;

fn member_key(cfg: &Config) -> Secondary {
    enrollment::tls_key(&application::local::seed(&cfg.data).unwrap())
}

/// Every answer of one test continues the same control history.
static ROOT: std::sync::LazyLock<auth::vault::RootKeys> =
    std::sync::LazyLock::new(crate::tests::root);

/// One decision for each issuer: the founding, then a change of the CA.
/// A change back to a retired CA ends the sequence with a refused decision.
fn response(key: &Secondary, issuers: &[&Authority]) -> EnrollmentAccepted {
    let keys = &*ROOT;
    let fingerprint = |ca: &Authority| application::pki::fingerprint(&ca.certificate).unwrap();
    let founding = control::Founding {
        cluster_ca_fingerprint: fingerprint(issuers[0]),
        ..crate::tests::founding(1, WriteTrust::VerifiedWrites, keys.bundle())
    };
    let (first, mut position) = crate::tests::founded(&founding);
    let root = keys.signer(&position.state).unwrap();
    let mut writes = vec![first];
    for ca in &issuers[1..] {
        let change = |d: &mut control::Decision<'_>| d.set_ca_fingerprint(fingerprint(ca));
        let retired = &position.history.retired_ca_fingerprints;
        if retired.contains(&fingerprint(ca)) {
            writes.push(crate::tests::refused(&position, &root, change));
            break;
        }
        let (write, next) =
            crate::tests::decided(&position, &[(&root, SignatureRole::Root)], change);
        writes.push(write);
        position = next;
    }
    let csr = NodeKey::from_request(&key.request).unwrap();
    let cert = issuers.last().unwrap().issue(&csr, now()).unwrap();
    EnrollmentAccepted {
        control: crate::tests::sequence(1, &writes),
        certificate: NodeCertificate {
            node_id: 2,
            node_name: "worker".into(),
            ca_certificate: cert.ca_pem,
            node_certificate: cert.certificate_pem,
        },
    }
}

fn position(reply: &EnrollmentAccepted) -> control::Verified {
    crate::store::verify(None, None, &reply.control, |_| ()).unwrap()
}

// This listener knows only the public status call. It never accepts an invitation.
async fn status(listener: &TcpListener, key: &Secondary, reply: EnrollmentAccepted) -> Result<()> {
    let (socket, _) = listener.accept().await?;
    let mut ws = tokio_tungstenite::accept_async(socket).await?;
    let bytes = ws.next().await.unwrap()?.into_data();
    let body = framing::Decoder::default()
        .push(bytes, framing::SESSION_LIMIT)
        .unwrap()
        .unwrap();
    let frame = Frame::decode(&body).unwrap();
    let Message::EnrollmentStatus(msg::EnrollmentStatus::Request(request)) = frame.message else {
        panic!("expected a certificate status request");
    };
    let csr = NodeKey::from_request(&request.certificate_request).unwrap();
    assert_eq!(csr.fingerprint(), &key.fingerprint);
    let answer = Frame {
        id: frame.id,
        message: msg::EnrollmentStatus::Accepted(Box::new(reply)).into(),
    }
    .encode();
    for packet in framing::chunks(answer.into()).unwrap() {
        ws.send(Packet::Binary(packet)).await?;
    }
    ws.next().await;
    Ok(())
}

#[tokio::test]
async fn a_disconnected_worker_recovers_after_two_rotations_and_repairs_partial_pem_updates()
-> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut cfg = config(&tmp);
    enrollment::initialize_identity(&cfg.data)?;
    let dir = cfg.data.join("member");
    let key = member_key(&cfg);
    let a = Authority::generate("first", now()).unwrap();
    let b = Authority::generate("second", now()).unwrap();
    let primary = application::pki::Material::generate(&[3; 32], now()).unwrap();
    let c = &primary.ca;
    let first = response(&key, &[&a]);
    let tenant = position(&first).cluster_id;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let public = format!("localhost:{}", listener.local_addr()?.port());
    let seed = Seed::from_file(&[3; 32]).unwrap();
    let issuer = seed.signer();
    let issuer_key = UserSigningKey {
        id: 1,
        user_key_id: 1,
        user_id: 1,
        status: UserSigningKeyStatus::Active,
        lifetime: 1000,
        public_key: seed.signing_key().public_key.0.try_into().unwrap(),
    };
    let copy = auth::authority::copy_node_link(&tenant, &issuer, &issuer_key, 1, 45)
        .unwrap()
        .fragment(99);
    cfg.invite = Some(format!(
        "http://{public}/node-invite/#{}",
        std::str::from_utf8(&copy.0)?
    ));
    enrollment::configure_trust(
        &cfg.data,
        cfg.invite.as_deref(),
        Some(&hex::encode(tenant)),
        None,
        false,
    )?;
    let (identity, _) = tokio::try_join!(
        enrollment::acquire(&cfg),
        status(&listener, &key, first.clone())
    )?;
    cfg.invite = None;
    assert_eq!(
        fs::read_to_string(dir.join("recovery-endpoint"))?,
        format!("ws://{public}/tunnel")
    );
    let mut store = Store::open(&cfg, identity.id)?;
    let mut recovery = super::Recovery::new(false);
    recovery
        .failed(&cfg, &mut store, &io::ErrorKind::ConnectionRefused.into())
        .await?;
    assert_eq!(recovery.delay, Duration::from_secs(5));
    let latest = response(&key, &[&a, &b, c]);
    let cluster = TcpListener::bind("127.0.0.1:0").await?;
    let server = async {
        let (socket, _) = cluster.accept().await.unwrap();
        assert!(
            enrollment::tests::acceptor(&primary)
                .accept(socket)
                .await
                .is_err()
        );
    };
    let tls = enrollment::tls(&cfg, &key, Some(&store.db))?;
    let (failed, _) = tokio::join!(
        client::http2::connect(cluster.local_addr()?, "primary", tls, |_| {}),
        server
    );
    let handshake = failed.err().expect("the client must reject the new CA");
    assert_eq!(handshake.kind(), io::ErrorKind::InvalidData);
    tokio::try_join!(
        recovery.failed(&cfg, &mut store, &handshake),
        status(&listener, &key, latest.clone())
    )?;
    assert_eq!(store.control()?, &position(&latest));
    assert_eq!(store.control()?.control_seq, 3);
    assert_eq!(fs::read(dir.join("ca.pem"))?, c.certificate);
    let server = async {
        let (socket, _) = cluster.accept().await.unwrap();
        enrollment::tests::acceptor(&primary)
            .accept(socket)
            .await
            .unwrap()
    };
    let tls = tokio_rustls::TlsConnector::from(enrollment::tls(&cfg, &key, Some(&store.db))?);
    let client = async {
        let socket = tokio::net::TcpStream::connect(cluster.local_addr()?).await?;
        tls.connect("primary".try_into().unwrap(), socket).await
    };
    tokio::join!(client, server).0?;
    assert!(
        store
            .install_certificate(&first.control, &first.certificate)
            .is_err()
    );
    assert!(store.save_control(Some(&first.control), true).is_err());
    assert_eq!(store.control()?.control_seq, 3);
    drop(store);

    fs::write(dir.join("ca.pem"), &a.certificate)?;
    fs::remove_file(dir.join("cert.pem"))?;
    let id = enrollment::acquire(&cfg).await?;
    assert_eq!(id.key.fingerprint, key.fingerprint);
    assert_eq!(fs::read(dir.join("ca.pem"))?, c.certificate);
    assert_eq!(
        fs::read(dir.join("cert.pem"))?,
        latest.certificate.node_certificate
    );
    Store::open(&cfg, id.id)?.check_active_ca()?;
    Ok(())
}

#[test]
fn recovery_is_bound_to_the_node_its_key_and_the_accepted_control_history() {
    let a = Authority::generate("first", now()).unwrap();
    let b = Authority::generate("second", now()).unwrap();
    let c = Authority::generate("third", now()).unwrap();
    let key = Secondary::generate().unwrap();
    let prior = position(&response(&key, &[&a, &b]));
    let known = Some(&prior);
    let tenant = prior.cluster_id;
    let mut next = response(&key, &[&a, &b, &c]);
    let check = |reply: &EnrollmentAccepted, key: &Secondary, node| {
        check_reply(reply, key, &tenant, None, node, known)
    };
    assert!(check(&next, &key, 2).is_ok());
    assert!(check(&next, &key, 3).is_err());
    assert!(check(&next, &Secondary::generate().unwrap(), 2).is_err());
    assert!(check_reply(&next, &key, &[9; 32], None, 2, known).is_err());
    assert!(check(&response(&key, &[&a, &c]), &key, 2).is_err());
    assert!(check(&response(&key, &[&a, &b, &a]), &key, 2).is_err());
    next.control.writes[2].signatures[0].signature[0] ^= 1;
    assert!(check(&next, &key, 2).is_err());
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

#[tokio::test]
async fn a_live_rotation_persists_the_new_head_before_the_old_connection_can_continue() -> Result<()>
{
    let tmp = tempfile::tempdir()?;
    let mut cfg = config(&tmp);
    enrollment::initialize_identity(&cfg.data)?;
    let key = member_key(&cfg);
    let a = Authority::generate("first", now()).unwrap();
    let b = Authority::generate("second", now()).unwrap();
    let first = response(&key, &[&a]);
    let next = response(&key, &[&a, &b]);
    enrollment::publish(&cfg, &first.certificate)?;
    let mut store = Store::open(&cfg, 2)?;
    store.save_control(Some(&first.control), true)?;
    let rotation = crate::tests::sequence(2, &next.control.writes[1..]);
    assert!(store.save_control(Some(&rotation), false).is_err());
    drop(store);

    // An older worker can have control history but no separate genesis file.
    let mut store = Store::open(&cfg, 2)?;
    assert!(store.ca_changed());
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    cfg.recovery_endpoint = Some(format!(
        "ws://localhost:{}/tunnel",
        listener.local_addr()?.port()
    ));
    let mut recovery = super::Recovery::new(false);
    tokio::try_join!(
        recovery.before_connect(&cfg, &mut store),
        status(&listener, &key, next)
    )?;
    store.check_active_ca()?;
    Ok(())
}

#[tokio::test]
async fn the_host_worker_reloads_local_certificates_before_reconnecting_and_after_restart()
-> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut cfg = config(&tmp);
    enrollment::initialize_identity(&cfg.data)?;
    let key = member_key(&cfg);
    let a = Authority::generate("first", now()).unwrap();
    let b = Authority::generate("second", now()).unwrap();
    let first = response(&key, &[&a]);
    let next = response(&key, &[&a, &b]);
    cfg.primary = Some(std::sync::Arc::new(auth::authority::NodeSigner::new(
        position(&first).cluster_id,
        &Seed::from_file(&[9; 32]).unwrap(),
    )));
    enrollment::publish(&cfg, &first.certificate)?;
    let mut store = Store::open(&cfg, 2)?;
    store.save_control(Some(&first.control), true)?;
    enrollment::publish(&cfg, &next.certificate)?;
    super::Recovery::new(false)
        .before_connect(&cfg, &mut store)
        .await?;
    assert!(store.ca_changed());
    drop(store);
    let mut store = Store::open(&cfg, 2)?;
    store.save_control(Some(&next.control), true)?;
    store.check_active_ca()?;
    Ok(())
}
