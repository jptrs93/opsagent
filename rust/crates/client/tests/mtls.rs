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

fn identities() -> (Arc<ClientConfig>, TlsAcceptor) {
    identities_named("primary")
}

fn identities_named(primary: &str) -> (Arc<ClientConfig>, TlsAcceptor) {
    let primary = rcgen::generate_simple_self_signed(vec![primary.into()]).unwrap();
    let member = rcgen::generate_simple_self_signed(vec!["worker".into()]).unwrap();
    let client = http2::identity(
        primary.cert.pem().as_bytes(),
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
    (client, TlsAcceptor::from(Arc::new(config)))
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
                if req.uri().path() == "/renewal" {
                    assert_eq!(req.method(), Method::POST);
                    let output = reply.send_response(Response::new(()), false).unwrap();
                    tokio::spawn(answer_renewal(Tunnel {
                        input: req.into_body(),
                        output,
                        decoder: framing::StreamDecoder::default(),
                    }));
                    continue;
                }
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
    let (tls, acceptor) = identities();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let primary = async {
        let mut peer = Tunnel::accept(listener, acceptor, "/tunnel").await;
        let follow = peer.read().await;
        assert!(matches!(
            follow.message,
            Message::Connect(msg::Connect::Hello(_))
        ));
        let query = payload::DeploymentVersion {
            deployment_id: 6,
            version: 4,
        };
        peer.send(&[
            (
                follow.id,
                msg::Connect::Welcome(payload::NodeWelcome {
                    cluster_protocol_version: datamodel::CLUSTER_PROTOCOL_VERSION,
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
                msg::Connect::Snapshot(projection(true, 7)).into(),
            ),
            (
                ExchangeId(2),
                msg::ClusterPrepareOutput::Request(query).into(),
            ),
            (
                follow.id,
                msg::Connect::Update(Box::new(payload::NodeUpdate {
                    projection: projection(false, 8),
                    core: None,
                }))
                .into(),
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
        let task = tokio::spawn(pump);
        let mut live = member
            .client
            .connect(payload::NodeHello {
                software_version: "test".into(),
                cluster_protocol_version: datamodel::CLUSTER_PROTOCOL_VERSION,
                redacted_through: None,
                full_through: None,
                entities: false,
                checkpoint: None,
            })
            .unwrap();
        assert!(
            matches!(live.next().await.unwrap(),msg::Connect::Welcome(w) if w.mode==payload::SubscriptionMode::Projection && w.head == 7)
        );
        let mut view = client::cluster::NodeProjection::default();
        let msg::Connect::Snapshot(frame) = live.next().await.unwrap() else {
            panic!()
        };
        view.apply(frame, true).unwrap();
        assert_eq!(view.leaves[&vec![1, 2]], Vec::<u8>::new());
        let msg::Connect::Update(update) = live.next().await.unwrap() else {
            panic!()
        };
        view.apply(update.projection, false).unwrap();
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
        assert_eq!(member.renew_certificate().await.unwrap().not_after, 42);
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

async fn answer_renewal(mut peer: Tunnel) {
    let frame = peer.read().await;
    assert!(matches!(
        frame.message,
        Message::RenewCertificate(msg::RenewCertificate::Request(_))
    ));
    peer.send(&[(
        frame.id,
        msg::RenewCertificate::Result(payload::RenewedCertificate {
            ca_pem: vec![1],
            certificate_pem: vec![2],
            not_after: 42,
        })
        .into(),
    )]);
    peer.input.data().await;
}

#[tokio::test]
async fn renewal_uses_its_own_tunnel() {
    let (tls, acceptor) = identities();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let primary = async {
        let peer =
            Tunnel::accept_named(listener, acceptor, "/renewal", "acme.clusters.example").await;
        answer_renewal(peer).await;
    };
    let renew = http2::renew_certificate(address, "acme.clusters.example", tls);
    let (_, result) = timeout(
        Duration::from_secs(5),
        futures_util::future::join(primary, renew),
    )
    .await
    .unwrap();
    assert_eq!(result.unwrap().not_after, 42);
}

#[tokio::test]
async fn the_certificate_must_name_the_primary_even_with_a_trusted_ca() {
    let (tls, acceptor) = identities_named("worker");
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
