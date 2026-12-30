use super::*;
use client::{Client, Frame, msg, payload as p};
use protocol::framing::{GUEST_LIMIT, SESSION_LIMIT};
use runtime::{
    Peer,
    wire::{Command, Connection},
};
use tokio::{
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::{
    TlsAcceptor, TlsConnector,
    rustls::{ClientConfig, RootCertStore, ServerConfig, pki_types::PrivatePkcs8KeyDer},
};

pub(super) async fn send(c: &Connection, id: u64, message: impl Into<protocol::Message>) {
    c.input
        .reserve()
        .await
        .submit(
            Frame {
                id: ExchangeId(id),
                message: message.into(),
            }
            .encode()
            .into(),
        )
        .unwrap()
}
pub(super) async fn hello(c: &mut Connection) -> protocol::Message {
    send(
        c,
        91,
        msg::Connect::Hello(p::MemberHello {
            cluster_protocol_version: datamodel::CLUSTER_PROTOCOL_VERSION,
            control: p::ControlQuery {
                after: None,
                checkpoint: None,
            },
        }),
    )
    .await;
    reply(c, 91).await
}
pub(super) async fn greet(c: &mut Connection) {
    assert!(
        matches!(hello(c).await,protocol::Message::Connect(msg::Connect::Welcome(page)) if !page.more)
    );
}
pub(super) async fn recv(c: &mut Connection) -> Command {
    timeout(Duration::from_secs(5), c.output.recv())
        .await
        .unwrap()
        .unwrap()
}
pub(super) async fn reply(c: &mut Connection, id: u64) -> protocol::Message {
    let Command::Send(body) = recv(c).await else {
        panic!()
    };
    let frame = Frame::decode(&body).unwrap();
    assert_eq!(frame.id, ExchangeId(id));
    frame.message
}
fn resume(secret: Vec<u8>) -> msg::ResumeSession {
    msg::ResumeSession::Request(p::Credential { secret })
}

#[test]
fn byte_owner_controls_limits_and_isolates_termination() -> Result<()> {
    let (_dir, rt, worker) = single("wire-login", Default::default())?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let mut c = g.connect(*A, Peer::Client).await.unwrap();
        send(&c, 1, resume(vec![0])).await;
        assert!(matches!(
            reply(&mut c, 1).await,
            protocol::Message::ResumeSession(msg::ResumeSession::Refused(_))
        ));
        send(&c, 3, resume(vec![tag(&A), 1])).await;
        assert!(matches!(
            recv(&mut c).await,
            Command::SetLimit(SESSION_LIMIT)
        ));
        assert!(matches!(
            reply(&mut c, 3).await,
            protocol::Message::ResumeSession(msg::ResumeSession::Authenticated(_))
        ));
        send(&c, 5, resume(vec![0; GUEST_LIMIT + 1])).await;
        assert!(matches!(
            reply(&mut c, 5).await,
            protocol::Message::ResumeSession(msg::ResumeSession::Refused(_))
        ));
        send(&c, 7, msg::Logout::Request(p::Empty {})).await;
        assert!(matches!(recv(&mut c).await, Command::SetLimit(GUEST_LIMIT)));
        reply(&mut c, 7).await;
        send(&c, 9, resume(vec![0; GUEST_LIMIT + 1])).await;
        assert!((&mut c.terminated).await.is_err());
        let mut bad = g.connect(*A, Peer::Client).await.unwrap();
        bad.input.reserve().await.submit(vec![0].into()).unwrap();
        assert!((&mut bad.terminated).await.is_err());
        let mut good = g.connect(*A, Peer::Client).await.unwrap();
        send(&good, 1, msg::Head::Request(p::Empty {})).await;
        reply(&mut good, 1).await;
        good.input.close().unwrap();
        assert!(matches!(recv(&mut good).await, Command::Close));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn revoking_the_bound_session_flushes_only_a_commit_receipt_before_close() -> Result<()> {
    use protocol::Message as M;
    let (_dir, rt, worker) = single("wire-sign-out", Default::default())?;
    let gateway = rt.gateway();
    io_runtime().block_on(async {
        let mut c = gateway.connect(*A, Peer::Client).await.unwrap();
        send(&c, 1, resume(vec![tag(&A), 1])).await;
        assert!(matches!(
            recv(&mut c).await,
            Command::SetLimit(SESSION_LIMIT)
        ));
        let M::ResumeSession(msg::ResumeSession::Authenticated(session)) = reply(&mut c, 1).await
        else {
            panic!()
        };
        send(&c, 3, msg::StateSnapshot::Request(p::Empty {})).await;
        let M::StateSnapshot(msg::StateSnapshot::Result(state)) = reply(&mut c, 3).await else {
            panic!()
        };
        let viewer = client::viewer::Viewer::snapshot(*state).unwrap();
        let proposal = viewer
            .session_revocation(&session, p::SessionKind::User, session.session_id, 0)
            .unwrap()
            .unwrap();
        send(&c, 5, msg::RevokeSession::Request(proposal)).await;
        let result = reply(&mut c, 5).await;
        let M::RevokeSession(msg::RevokeSession::Written(frame)) = result else {
            panic!("unexpected revocation response {result:?}")
        };
        assert_eq!(frame.block.block_seq.0, 2);
        assert!(frame.core.is_none() && frame.reported.is_none());
        assert!(matches!(recv(&mut c).await, Command::Close));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn round_robin_and_full_queue_do_not_block_other_tunnels() -> Result<()> {
    let (_dir, log, configs, worker) = tenants("wire-queue", &[*A])?;
    let rt = Runtime::start(
        log,
        2.try_into().unwrap(),
        vec![configs],
        8.try_into().unwrap(),
        TestHost::default,
    )?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let mut slow = g.connect(*A, Peer::Client).await.unwrap();
        let other = rt.gateway().connect(*A, Peer::Client).await.unwrap();
        let mut peer = g.connect(*A, Peer::Client).await.unwrap();
        assert_eq!(slow.id.application, peer.id.application);
        assert_ne!(slow.id.application, other.id.application);
        for i in 0..=runtime::wire::RETURN_CAPACITY {
            send(&slow, i as u64 * 2 + 1, msg::Head::Request(p::Empty {})).await;
        }
        assert!(
            timeout(Duration::from_secs(5), &mut slow.terminated)
                .await
                .unwrap()
                .is_err()
        );
        assert_eq!(slow.output.len(), runtime::wire::RETURN_CAPACITY);
        send(&peer, 1, msg::Head::Request(p::Empty {})).await;
        reply(&mut peer, 1).await;
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn tls_websocket_and_separate_http_asset_requests() -> Result<()> {
    let storage = tempfile::tempdir()?;
    let services = runtime::Services {
        assets: Arc::new(runtime::assets::Directory(storage.path().into())),
        ..Default::default()
    };
    let (_dir, rt, worker) = single("wire-http", services)?;
    let gateway = rt.gateway();
    rt.io_handle().block_on(async {
        let large = std::env::var_os("OPS_TEST_LARGE_TRANSFER").is_some();
        let deadline = Duration::from_secs(if large { 900 } else { 60 });
        timeout(deadline, async {
            let identity =
                rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
            let cert = identity.cert.der().clone();
            let key = PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
            // Use the same provider as the existing native test client.
            #[expect(
                deprecated,
                reason = "ring is the provider linked into this loopback test"
            )]
            let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
            let mut server = ServerConfig::builder_with_provider(provider.clone())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![cert.clone()], key.into())
                .unwrap();
            // The WebSocket client offers no protocol and speaks HTTP/1.1.
            // The transfers below take HTTP/2.
            server.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            let mut roots = RootCertStore::empty();
            roots.add(cert.clone()).unwrap();
            let cfg = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(edge::serve(
                listener,
                TlsAcceptor::from(Arc::new(server)),
                gateway,
                |_| Some(*A),
            ));
            let socket = TcpStream::connect(addr).await.unwrap();
            let stream = TlsConnector::from(Arc::new(cfg))
                .connect("localhost".try_into().unwrap(), socket)
                .await
                .unwrap();
            let (ws, _) = tokio_tungstenite::client_async(
                format!("wss://localhost:{}/tunnel", addr.port()),
                stream,
            )
            .await
            .unwrap();
            let (client, driver) = Client::connect();
            let pump = tokio::spawn(client::websocket::drive(driver, ws, |_| panic!()));
            let session = client
                .resume_session(p::Credential {
                    secret: vec![tag(&A), 1],
                })
                .await
                .unwrap();
            assert!(matches!(
                client
                    .resume_session(p::Credential {
                        secret: vec![0; GUEST_LIMIT + 1]
                    })
                    .await,
                Err(client::Error::Refused(_))
            ));
            let mut live = client.follow_state().await.unwrap();
            let space = Space {
                id: SpaceNumber(0),
                name: Label("files".into()),
            };
            client
                .entity_writes(session.write(
                    submission::ENTITY_WRITES,
                    0,
                    [Mutation::Create(space.into())],
                ))
                .await
                .unwrap();
            assert!(live.advance().await.unwrap());
            live.stop().await.unwrap();
            client
                .entity_writes(session.write(submission::ENTITY_WRITES, 0, [recover_space(1)]))
                .await
                .unwrap();
            let http = reqwest::Client::builder()
                .timeout(deadline)
                .no_proxy()
                .resolve("localhost", addr)
                .add_root_certificate(reqwest::Certificate::from_der(cert.as_ref()).unwrap())
                .build()
                .unwrap();
            let url = format!("https://localhost:{}/transfer", addr.port());
            let cross_origin = http
                .get(&url)
                .header("Origin", "https://elsewhere.invalid")
                .send()
                .await
                .unwrap();
            assert_eq!(cross_origin.status(), 403);
            assert_eq!(cross_origin.version(), reqwest::Version::HTTP_2);
            let size = if large { 3u64 << 30 } else { 17 << 20 } + 31;
            let mut upload = client.upload_asset(size).unwrap();
            let msg::UploadAsset::Ready(ticket) = upload.next().await.unwrap() else {
                panic!()
            };
            let put = || http.put(&url).bearer_auth(&ticket.token);
            assert_eq!(put().body("wrong size").send().await.unwrap().status(), 403);
            // Neither side needs to hold the whole file in memory.
            let chunk = bytes::Bytes::from(vec![17u8; 64 * 1024]);
            let chunks = (0..size).step_by(chunk.len()).map(move |offset| {
                let n = (size - offset).min(chunk.len() as u64);
                Ok::<_, io::Error>(http_body::Frame::data(chunk.slice(..n as usize)))
            });
            let body = http_body_util::StreamBody::new(futures_util::stream::iter(chunks));
            let result = put()
                .header("Content-Length", size)
                .body(reqwest::Body::wrap(body))
                .send()
                .await
                .unwrap();
            assert_eq!(result.status(), 204);
            let msg::UploadAsset::Stored(saved) = upload.next().await.unwrap() else {
                panic!()
            };
            assert_eq!(saved.size_bytes, size);
            let asset = files::create_asset(
                SpaceNumber(1),
                FileName("big".into()),
                None,
                saved.content_id,
            );
            client
                .entity_writes(session.write(submission::ENTITY_WRITES, 0, asset))
                .await
                .unwrap();
            let mut download = client
                .download_asset(AssetRef {
                    asset_id: 1,
                    version: PositiveU32(1),
                })
                .unwrap();
            let msg::DownloadAsset::Ready(ticket) = download.next().await.unwrap() else {
                panic!()
            };
            let mut response = http
                .get(&url)
                .bearer_auth(&ticket.token)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            let mut count = 0u64;
            let expected = vec![17; 64 * 1024];
            while let Some(chunk) = response.chunk().await.unwrap() {
                for slice in chunk.chunks(expected.len()) {
                    assert_eq!(slice, &expected[..slice.len()]);
                }
                count += chunk.len() as u64;
            }
            assert_eq!(count, size);
            let replay = http
                .get(&url)
                .bearer_auth(&ticket.token)
                .send()
                .await
                .unwrap();
            assert_eq!(replay.status(), 403);
            assert!(matches!(
                download.next().await,
                Ok(msg::DownloadAsset::Finished(_))
            ));
            client.logout().await.unwrap();
            client.close();
            pump.await.unwrap().unwrap();
            server.abort();
        })
        .await
        .unwrap();
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn the_site_answers_the_compressed_form_a_request_takes() -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let web = tempfile::tempdir()?;
    std::fs::create_dir(web.path().join("assets"))?;
    for (name, bytes) in [
        ("index.html", "page"),
        ("assets/a.js", "script"),
        ("assets/a.js.br", "brotli"),
        ("assets/a.js.gz", "gzip"),
    ] {
        std::fs::write(web.path().join(name), bytes)?;
    }
    let (_dir, rt, worker) = single("site-forms", Default::default())?;
    let site = Arc::new(edge::web::Site {
        public_origin: None,
        web: Some(web.path().into()),
        releases: None,
        published: "",
    });
    let gateway = rt.gateway();
    rt.io_handle().block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(edge::web::serve(listener, None, gateway, *A, site));
        let get = async |path: &str, accept: &str| {
            let mut socket = TcpStream::connect(address).await.unwrap();
            let request = format!(
                "GET {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\naccept-encoding: {accept}\r\n\r\n"
            );
            socket.write_all(request.as_bytes()).await.unwrap();
            let mut answer = String::new();
            socket.read_to_string(&mut answer).await.unwrap();
            answer
        };
        let forever = "cache-control: public, max-age=31536000, immutable\r\n";
        let answer = get("/assets/a.js", "gzip, deflate, br").await;
        assert!(answer.contains("content-encoding: br\r\n") && answer.ends_with("\r\nbrotli"));
        assert!(answer.contains("content-type: text/javascript; charset=utf-8\r\n"));
        assert!(answer.contains(forever) && answer.contains("vary: accept-encoding\r\n"));
        let answer = get("/assets/a.js", "br;q=0, gzip").await;
        assert!(answer.contains("content-encoding: gzip\r\n") && answer.ends_with("\r\ngzip"));
        let answer = get("/assets/a.js", "identity").await;
        assert!(!answer.contains("content-encoding") && answer.ends_with("\r\nscript"));
        assert!(answer.contains(forever));
        let answer = get("/", "br").await;
        assert!(!answer.contains("content-encoding") && answer.ends_with("\r\npage"));
        assert!(answer.contains("cache-control: no-cache\r\n"));
        server.abort();
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn the_public_listener_carries_the_site_and_the_tunnel_on_one_http2_connection() -> Result<()> {
    use http_body_util::{BodyExt, Empty};
    use hyper::{Method, Request, body::Bytes, ext::Protocol};
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::Role};
    let web = tempfile::tempdir()?;
    std::fs::create_dir(web.path().join("assets"))?;
    std::fs::write(web.path().join("index.html"), "page")?;
    std::fs::write(web.path().join("assets/a.js"), "script")?;
    std::fs::write(web.path().join("assets/a.js.br"), "brotli")?;
    let (_dir, rt, worker) = single("site-http2", Default::default())?;
    let site = Arc::new(edge::web::Site {
        public_origin: None,
        web: Some(web.path().into()),
        releases: None,
        published: "",
    });
    let gateway = rt.gateway();
    rt.io_handle().block_on(async {
        let identity = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let cert = identity.cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
        #[expect(
            deprecated,
            reason = "ring is the provider linked into this loopback test"
        )]
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let mut server = ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.clone()], key.into())
            .unwrap();
        server.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let mut roots = RootCertStore::empty();
        roots.add(cert).unwrap();
        let cfg = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let acceptor = Some(TlsAcceptor::from(Arc::new(server)));
        let server = tokio::spawn(edge::web::serve(listener, acceptor, gateway, *A, site));
        let connect = async |protocol: &[u8]| {
            let mut cfg = cfg.clone();
            cfg.alpn_protocols = vec![protocol.to_vec()];
            let socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let stream = TlsConnector::from(Arc::new(cfg))
                .connect("localhost".try_into().unwrap(), socket)
                .await
                .unwrap();
            assert_eq!(stream.get_ref().1.alpn_protocol(), Some(protocol));
            stream
        };
        let resumes = async |client: Client| {
            let credential = p::Credential {
                secret: vec![tag(&A), 1],
            };
            client.resume_session(credential).await.unwrap();
        };

        let stream = connect(b"h2").await;
        let (mut sender, connection) =
            hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
                .await
                .unwrap();
        let connection = tokio::spawn(connection);
        let origin = format!("https://localhost:{port}");
        let request = |method: Method, path: &str| {
            Request::builder()
                .method(method)
                .uri(format!("{origin}{path}"))
                .header("origin", &origin)
                .header("accept-encoding", "br")
        };
        let file = request(Method::GET, "/assets/a.js")
            .body(Empty::<Bytes>::new())
            .unwrap();
        let answer = sender.send_request(file).await.unwrap();
        assert_eq!(answer.status(), 200);
        assert_eq!(answer.headers()["content-encoding"], "br");
        let body = answer.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], b"brotli");

        let elsewhere = Request::builder()
            .method(Method::CONNECT)
            .uri(format!("{origin}/tunnel"))
            .header("origin", "https://elsewhere.invalid")
            .extension(Protocol::from_static("websocket"))
            .body(Empty::<Bytes>::new())
            .unwrap();
        assert_eq!(sender.send_request(elsewhere).await.unwrap().status(), 403);
        let tunnel = request(Method::CONNECT, "/tunnel")
            .extension(Protocol::from_static("websocket"))
            .body(Empty::<Bytes>::new())
            .unwrap();
        let mut answer = sender.send_request(tunnel).await.unwrap();
        assert_eq!(answer.status(), 200);
        let stream = TokioIo::new(hyper::upgrade::on(&mut answer).await.unwrap());
        let socket = WebSocketStream::from_raw_socket(stream, Role::Client, None).await;
        let (client, driver) = Client::connect();
        let pump = tokio::spawn(client::websocket::drive(driver, socket, |_| panic!()));
        resumes(client).await;
        let page = request(Method::GET, "/")
            .body(Empty::<Bytes>::new())
            .unwrap();
        assert_eq!(sender.send_request(page).await.unwrap().status(), 200);
        pump.abort();
        connection.abort();

        let stream = connect(b"http/1.1").await;
        let (socket, _) =
            tokio_tungstenite::client_async(format!("wss://localhost:{port}/tunnel"), stream)
                .await
                .unwrap();
        let (client, driver) = Client::connect();
        let pump = tokio::spawn(client::websocket::drive(driver, socket, |_| panic!()));
        resumes(client).await;
        pump.abort();
        server.abort();
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn stalled_socket_stops_on_shutdown_and_read_credit_is_per_tunnel() -> Result<()> {
    let (_dir, rt, worker) = single("wire-credit", Default::default())?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let stalled = g.connect(*A, Peer::Client).await.unwrap();
        let mut guards = Vec::new();
        for _ in 0..runtime::wire::READ_PERMITS {
            guards.push(stalled.input.reserve().await);
        }
        use futures_util::FutureExt;
        assert!(stalled.input.reserve().now_or_never().is_none());
        let mut good = g.connect(*A, Peer::Client).await.unwrap();
        send(&good, 1, msg::Head::Request(p::Empty {})).await;
        reply(&mut good, 1).await;
        let frame = Frame {
            id: ExchangeId(1),
            message: msg::Head::Request(p::Empty {}).into(),
        };
        guards.pop().unwrap().submit(frame.encode().into()).unwrap();
        drop(guards);
        let (server, mut client) = tokio::io::duplex(1);
        let task = tokio::spawn(edge::tunnel::drive(server, stalled));
        use tokio::io::AsyncReadExt;
        timeout(Duration::from_secs(5), client.read_u8())
            .await
            .unwrap()
            .unwrap();
        assert!(!task.is_finished());
        rt.shutdown().unwrap();
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    });
    worker.join().unwrap();
    Ok(())
}

#[test]
fn transfer_cancel_and_late_result_cannot_complete_reused_exchange() -> Result<()> {
    let (_dir, mut rt, worker) = single("wire-cancel", Default::default())?;
    let gateway = rt.gateway();
    let app = rt.application(0);
    let c = app.connect(*A)?;
    app_request(app, c, 1, app_resume_session(*A, 1))?;
    create_owned_space(app, c, 2, "x", 1)?;
    let offer = || {
        let Reply::Transfer(t) = app_request(app, c, 3, Exchange::UploadAsset(1)).unwrap() else {
            panic!()
        };
        t
    };
    assert!(matches!(
        app_request(app, c, 3, Exchange::UploadAsset((4u64 << 30) + 1)),
        Err(Error::Request("asset exceeds upload limit"))
    ));
    let ticket = offer();
    let io = io_runtime();
    assert!(io.block_on(gateway.download(*A, &ticket.token)).is_err());
    assert!(io.block_on(gateway.upload(*B, &ticket.token, 1)).is_err());
    let mut upload = io.block_on(gateway.upload(*A, &ticket.token, 1))?;
    assert!(io.block_on(upload.write(b"too long")).is_err());
    drop(upload);
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Reply {
                id: ExchangeId(3),
                result: Err(_)
            },
            ..
        }
    ));
    let second = offer();
    let mut stale = io.block_on(gateway.upload(*A, &second.token, 1))?;
    app.open(c, ExchangeId(5), Exchange::Logout)?;
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Reply {
                id: ExchangeId(3),
                result: Err(Error::Denied)
            },
            ..
        }
    ));
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Reply {
                id: ExchangeId(5),
                result: Ok(Reply::LoggedOut)
            },
            ..
        }
    ));
    app_request(app, c, 7, app_resume_session(*A, 1))?;
    let replacement = offer();
    assert!(io.block_on(stale.write(b"x")).is_err());
    drop(stale);
    upload_bytes(&gateway, Reply::Transfer(replacement), b"x")?;
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Reply {
                id: ExchangeId(3),
                result: Ok(Reply::Stored(_))
            },
            ..
        }
    ));
    let unused = offer();
    app.disconnect(c)?;
    assert!(io.block_on(gateway.upload(*A, &unused.token, 1)).is_err());
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn unclaimed_tickets_count_against_the_tunnel_exchange_limit() -> Result<()> {
    let (_dir, mut rt, worker) = single("wire-limit", Default::default())?;
    let g = rt.gateway();
    let app = rt.application(0);
    let admin = app.connect(*A)?;
    app_request(app, admin, 1, app_resume_session(*A, 1))?;
    create_owned_space(app, admin, 3, "files", 1)?;
    io_runtime().block_on(async {
        let mut c = g.connect(*A, Peer::Client).await.unwrap();
        send(&c, 1, resume(vec![tag(&A), 1])).await;
        assert!(matches!(
            recv(&mut c).await,
            Command::SetLimit(SESSION_LIMIT)
        ));
        reply(&mut c, 1).await;
        for i in 0..runtime::wire::MAX_EXCHANGES {
            let id = 3 + 2 * i as u64;
            send(&c, id, msg::UploadAsset::Begin(1)).await;
            assert!(matches!(
                reply(&mut c, id).await,
                protocol::Message::UploadAsset(msg::UploadAsset::Ready(_))
            ));
        }
        send(&c, 1, msg::Head::Request(p::Empty {})).await;
        assert!(
            timeout(Duration::from_secs(5), &mut c.terminated)
                .await
                .unwrap()
                .is_err()
        );
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn incomplete_message_times_out_even_when_the_socket_is_open() -> Result<()> {
    use futures_util::SinkExt;
    use protocol::framing::{CHUNK, chunks};
    use tokio_tungstenite::{
        WebSocketStream,
        tungstenite::{Message, protocol::Role},
    };
    let (_dir, rt, worker) = single("wire-deadline", Default::default())?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let c = g.connect(*A, Peer::Client).await.unwrap();
        tokio::time::pause();
        let (server, client) = tokio::io::duplex(CHUNK * 2);
        let mut ws = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
        let first = chunks(vec![1; CHUNK + 1].into()).unwrap().next().unwrap();
        ws.send(Message::Binary(first)).await.unwrap();
        let start = tokio::time::Instant::now();
        let error = edge::tunnel::drive(server, c).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(start.elapsed().as_secs(), 30);
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn host_runtime_survives_primary_shutdown_and_transfer_admission_is_bounded() -> Result<()> {
    let host = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let services = runtime::Services {
        transfer_limit: 1.try_into().unwrap(),
        ..Default::default()
    };
    let (_dir, mut rt, worker) = {
        let _guard = host.enter();
        single("wire-host-runtime", services)?
    };
    assert_eq!(rt.io_handle().id(), host.handle().id());
    let gateway = rt.gateway();
    let app = rt.application(0);
    let c = app.connect(*A)?;
    app_request(app, c, 1, app_resume_session(*A, 1))?;
    create_owned_space(app, c, 2, "files", 1)?;
    let offer = |id| {
        let Reply::Transfer(t) = app_request(app, c, id, Exchange::UploadAsset(1)).unwrap() else {
            panic!()
        };
        t
    };
    let first = host.block_on(gateway.upload(*A, &offer(3).token, 1))?;
    let busy = host
        .block_on(gateway.upload(*A, &offer(5).token, 1))
        .unwrap_err();
    assert_eq!(busy.kind(), io::ErrorKind::WouldBlock);
    let output = |id| typed_reply(&mut VecDeque::from([next_output(app)]), c, ExchangeId(id));
    assert!(matches!(output(5), Err(Error::Busy)));
    drop(first);
    assert!(matches!(output(3), Err(Error::Unavailable)));
    let mut last = host.block_on(gateway.upload(*A, &offer(7).token, 1))?;
    rt.shutdown()?;
    worker.join().unwrap();
    host.block_on(async {
        timeout(Duration::from_secs(2), last.cancelled())
            .await
            .unwrap();
        assert_eq!(tokio::spawn(async { 42 }).await.unwrap(), 42);
    });
    Ok(())
}
