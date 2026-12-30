#![cfg(all(feature = "http2", not(target_arch = "wasm32")))]

use bytes::Bytes;
use client::{
    ExchangeId, Frame, Message, cluster::ReverseRequest, http2, msg, payload, protocol::framing,
};
use datamodel::{
    entities::core::{AssetRef, PositiveU32},
    wire::{ProjectionEntry, ProjectionFrame, ProjectionNode, ProjectionNodeKind, ProjectionPath},
};
use h2::{RecvStream, SendStream};
use hyper::{Method, Response};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpListener, time::timeout};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        ClientConfig, RootCertStore, ServerConfig, crypto::ring, pki_types::PrivatePkcs8KeyDer,
        server::WebPkiClientVerifier,
    },
};

fn identities_with_pin(mismatch: bool) -> (Arc<ClientConfig>, TlsAcceptor, [u8; 32]) {
    let identity = |name: &str| {
        let signing_key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        let cert = rcgen::CertificateParams::new(vec![name.to_owned()])
            .unwrap()
            .self_signed(&signing_key)
            .unwrap();
        rcgen::CertifiedKey { cert, signing_key }
    };
    let primary = identity("member.example");
    let member = identity("worker");
    use rcgen::PublicKeyData;
    let mut pin: [u8; 32] = ::ring::digest::digest(
        &::ring::digest::SHA256,
        &primary.signing_key.subject_public_key_info(),
    )
    .as_ref()
    .try_into()
    .unwrap();
    if mismatch {
        pin[0] ^= 1;
    }
    let client = http2::participant_identity(
        vec![[0; 32], pin],
        member.cert.pem().as_bytes(),
        member.signing_key.serialize_pem().as_bytes(),
    )
    .unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(member.cert.der().clone()).unwrap();
    #[expect(deprecated, reason = "ring is the provider this workspace links")]
    let provider = Arc::new(ring::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(roots.into(), provider.clone())
        .build()
        .unwrap();
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![primary.cert.der().clone()],
            PrivatePkcs8KeyDer::from(primary.signing_key.serialize_der()).into(),
        )
        .unwrap();
    config.alpn_protocols = vec![b"h2".to_vec()];
    (client, TlsAcceptor::from(Arc::new(config)), pin)
}

struct Tunnel {
    input: RecvStream,
    output: SendStream<Bytes>,
    decoder: framing::StreamDecoder,
}

impl Tunnel {
    async fn accept(listener: TcpListener, tls: TlsAcceptor, path: &str) -> Self {
        Self::accept_named(listener, tls, path, "primary").await
    }

    /// The server name carries the cluster. The certificate names the primary.
    async fn accept_named(listener: TcpListener, tls: TlsAcceptor, path: &str, name: &str) -> Self {
        let (socket, _) = listener.accept().await.unwrap();
        let stream = tls.accept(socket).await.unwrap();
        assert_eq!(stream.get_ref().1.server_name(), Some(name));
        assert_eq!(stream.get_ref().1.alpn_protocol(), Some(&b"h2"[..]));
        let mut h2 = h2::server::handshake(stream).await.unwrap();
        let (request, mut reply) = h2.accept().await.unwrap().unwrap();
        assert_eq!(request.method(), Method::POST);
        assert_eq!(request.uri().path(), path);
        let output = reply.send_response(Response::new(()), false).unwrap();
        tokio::spawn(async move {
            while let Some(Ok((req, mut reply))) = h2.accept().await {
                assert_eq!(req.method(), Method::GET);
                assert_eq!(req.uri().path(), "/transfer");
                assert_eq!(req.headers()["authorization"], "Bearer test-ticket");
                let mut body = reply.send_response(Response::new(()), false).unwrap();
                body.send_data(Bytes::from_static(b"asset"), true).unwrap();
            }
        });
        Self {
            input: request.into_body(),
            output,
            decoder: framing::StreamDecoder::default(),
        }
    }

    async fn read(&mut self) -> Frame {
        loop {
            if let Some(body) = self.decoder.next(framing::SESSION_LIMIT).unwrap() {
                return Frame::decode(&body).unwrap();
            }
            let bytes = self.input.data().await.unwrap().unwrap();
            self.input
                .flow_control()
                .release_capacity(bytes.len())
                .unwrap();
            self.decoder.push(&bytes);
        }
    }

    fn send(&mut self, frames: &[(ExchangeId, Message)]) {
        let mut wire = Vec::new();
        for (id, message) in frames {
            let bytes = Frame {
                id: *id,
                message: message.clone(),
            }
            .encode();
            wire.extend_from_slice(&framing::prefix(&bytes).unwrap());
            wire.extend_from_slice(&bytes);
        }
        // Split within the first count. The remaining messages share a DATA frame.
        let mut bytes = Bytes::from(wire);
        self.output.send_data(bytes.split_to(2), false).unwrap();
        self.output.send_data(bytes, false).unwrap();
    }
}

fn projection(snapshot: bool, seq: u64) -> ProjectionFrame {
    ProjectionFrame {
        control: None,
        block_seq: seq,
        snapshot,
        entries: vec![ProjectionEntry {
            path: ProjectionPath { elements: vec![1] },
            removed: !snapshot,
            node: snapshot.then(|| ProjectionNode {
                key: 1,
                kind: ProjectionNodeKind::Branch,
                leaf: vec![],
                children: vec![ProjectionNode {
                    key: 2,
                    kind: ProjectionNodeKind::Leaf,
                    leaf: vec![],
                    children: vec![],
                }],
            }),
        }],
    }
}

#[tokio::test]
async fn member_follows_answers_and_downloads_on_one_connection() {
    let (tls, acceptor, pin) = identities_with_pin(false);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let primary = async {
        let mut peer = Tunnel::accept(listener, acceptor, "/tunnel").await;
        let follow = peer.read().await;
        assert!(matches!(
            follow.message,
            Message::ClusterSubscribe(msg::ClusterSubscribe::Hello(_))
        ));
        let query = payload::DeploymentVersion {
            deployment_id: 6,
            version: 4,
        };
        peer.send(&[
            (
                follow.id,
                msg::ClusterSubscribe::Welcome(payload::SubscriptionOpening {
                    mode: payload::SubscriptionMode::Projection,
                    head: 7,
                    api: datamodel::wire::ApiEndpoint {
                        scheme: String::new(),
                        host: String::new(),
                        port: 0,
                        ca_pem: String::new(),
                    },
                    opening: datamodel::wire::WriteStreamOpening {
                        status_watermarks: vec![],
                        node_status_version: 0,
                    },
                })
                .into(),
            ),
            (
                follow.id,
                msg::ClusterSubscribe::Snapshot(projection(true, 7)).into(),
            ),
            (
                ExchangeId(2),
                msg::ClusterPrepareOutput::Request(query).into(),
            ),
            (
                follow.id,
                msg::ClusterSubscribe::Update(projection(false, 8)).into(),
            ),
        ]);
        let response = peer.read().await;
        assert_eq!(response.id, ExchangeId(2));
        assert!(matches!(
            response.message,
            Message::ClusterPrepareOutput(msg::ClusterPrepareOutput::Finished(_))
        ));
        let status = peer.read().await;
        assert!(
            matches!(status.message, Message::NetworkStatus(msg::NetworkStatus::Request(p)) if p.applied_seq == 8)
        );
        peer.send(&[(
            status.id,
            msg::NetworkStatus::Result(payload::Empty {}).into(),
        )]);
        for size_bytes in [5, 6] {
            let asset = peer.read().await;
            assert!(
                matches!(asset.message, Message::Asset(msg::Asset::Request(pin)) if pin.asset_id == 3)
            );
            peer.send(&[
                (
                    asset.id,
                    msg::Asset::Ready(payload::TransferTicket {
                        token: "test-ticket".into(),
                        size_bytes,
                    })
                    .into(),
                ),
                (asset.id, msg::Asset::Finished(payload::Empty {}).into()),
            ]);
        }
        peer.input.data().await;
    };
    let worker = async {
        let (member, pump) = http2::connect(address, "primary", tls, |request| {
            let ReverseRequest::PrepareOutput(version, reply) = request else {
                panic!()
            };
            assert_eq!(version.deployment_id, 6);
            reply
                .send(msg::ClusterPrepareOutput::Finished(payload::Empty {}))
                .unwrap();
        })
        .await
        .unwrap();
        assert_eq!(member.peer, pin);
        let task = tokio::spawn(pump);
        let mut live = member
            .client
            .subscribe(payload::SubscriptionRequest {
                delegated: false,
                software_version: "test".into(),
                core_through: None,
                full_through: None,
                entities: false,
                checkpoint: None,
            })
            .unwrap();
        assert!(
            matches!(live.next().await.unwrap(),msg::ClusterSubscribe::Welcome(w) if w.mode==payload::SubscriptionMode::Projection && w.head == 7)
        );
        let mut view = client::cluster::NodeProjection::default();
        let msg::ClusterSubscribe::Snapshot(frame) = live.next().await.unwrap() else {
            panic!()
        };
        view.apply(frame, true).unwrap();
        assert_eq!(view.leaves[&vec![1, 2]], Vec::<u8>::new());
        let msg::ClusterSubscribe::Update(update) = live.next().await.unwrap() else {
            panic!()
        };
        view.apply(update, false).unwrap();
        assert_eq!(view.block_seq, 8);
        assert!(view.leaves.is_empty());
        member
            .client
            .network_status(payload::NetworkProgress {
                persisted_seq: 8,
                applied_seq: 8,
                reconciliation_error: false,
            })
            .await
            .unwrap();
        let pin = AssetRef {
            asset_id: 3,
            version: PositiveU32(1),
        };
        let mut data = vec![];
        member.download(pin.clone(), &mut data).await.unwrap();
        assert_eq!(data, b"asset");
        let error = member.download(pin, &mut Vec::new()).await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
        drop(live);
        member.client.close();
        task.await.unwrap().unwrap();
    };
    timeout(
        Duration::from_secs(5),
        futures_util::future::join(primary, worker),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_valid_certificate_with_an_unexpected_spki_is_refused() {
    let (tls, acceptor, _) = identities_with_pin(true);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let primary = async {
        let (socket, _) = listener.accept().await.unwrap();
        assert!(acceptor.accept(socket).await.is_err());
    };
    let dial = http2::connect(address, "primary", tls, |_| panic!());
    let (_, result) = futures_util::future::join(primary, dial).await;
    assert_eq!(
        result.err().unwrap().kind(),
        std::io::ErrorKind::InvalidData
    );
}
