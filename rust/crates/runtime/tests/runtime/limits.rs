use super::edge_tests::{recv, reply, send};
use super::*;
use client::{msg, payload as p};
use runtime::{
    Listener, Peer, Queued,
    limits::{Limits, Rate},
    wire::{Command, Connection},
};
use std::{
    net::IpAddr,
    sync::{Condvar, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

#[derive(Default)]
struct Gate {
    // Closed, and whether a signer waits at it.
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl Gate {
    fn set(&self, closed: bool) {
        self.state.lock().unwrap().0 = closed;
        self.changed.notify_all();
    }

    fn pass(&self) {
        let mut state = self.state.lock().unwrap();
        while state.0 {
            state.1 = true;
            self.changed.notify_all();
            state = self.changed.wait(state).unwrap();
        }
        state.1 = false;
    }

    fn reached(&self) {
        let state = self.state.lock().unwrap();
        drop(self.changed.wait_while(state, |s| !s.1).unwrap());
    }
}

/// Holds every commit of tenant A while its gate is closed.
struct Gated {
    inner: TestHost,
    gate: Arc<Gate>,
}

impl Host for Gated {
    fn authenticate(
        &self,
        tenant: TenantId,
        engine: &Engine,
        now: i64,
        credential: &[u8],
    ) -> Result<Caller> {
        self.inner.authenticate(tenant, engine, now, credential)
    }
    fn sign(&self, tenant: TenantId, proposal: &Proposal) -> io::Result<NonEmptyBytes> {
        if tenant == *A {
            self.gate.pass();
        }
        self.inner.sign(tenant, proposal)
    }
    fn verify(&self, tenant: &TenantId, block: &datamodel::block::Block) -> Result<()> {
        self.inner.verify(tenant, block)
    }
    fn now(&self) -> i64 {
        self.inner.now()
    }
}

fn resume(tenant: TenantId, account: u8) -> msg::ResumeSession {
    msg::ResumeSession::Request(p::Credential {
        secret: vec![tag(&tenant), account],
    })
}

fn head() -> msg::Head {
    msg::Head::Request(p::Empty {})
}

async fn sign_in(c: &mut Connection, id: u64, tenant: TenantId, account: u8) {
    send(c, id, resume(tenant, account)).await;
    assert!(matches!(recv(c).await, Command::SetLimit(_)));
    assert!(matches!(
        reply(c, id).await,
        protocol::Message::ResumeSession(msg::ResumeSession::Authenticated(_))
    ));
}

// The application thread returns the place of a closed tunnel.
async fn connect_after_a_close(g: &runtime::wire::Gateway, source: Option<IpAddr>) -> Connection {
    timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(connection) = g.connect_from(*A, Peer::Client, source).await {
                return connection;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap()
}

async fn refused(g: &runtime::wire::Gateway, source: Option<IpAddr>) -> bool {
    g.connect_from(*A, Peer::Client, source).await.is_err()
}

fn busy(message: protocol::Message) -> bool {
    use protocol::Message as M;
    let failure = match message {
        M::Head(msg::Head::Refused(f))
        | M::ResumeSession(msg::ResumeSession::Refused(f))
        | M::AuthMethods(msg::AuthMethods::Refused(f))
        | M::RequestAgentSession(msg::RequestAgentSession::Refused(f))
        | M::RestoreCustody(msg::RestoreCustody::Refused(f)) => f,
        _ => return false,
    };
    failure.reason == p::Reason::Busy
}

#[test]
fn a_stalled_tenant_queues_a_bounded_amount_and_returns_all_of_it() -> Result<()> {
    let (_dir, log, mut configs, worker) = tenants("limits-queue", &[*A, *B])?;
    let other = configs.split_off(1);
    let gate = Arc::new(Gate::default());
    let limits = Limits {
        queue_bytes: 6000,
        queue_bytes_per_tenant: [2000, 3000, 1000],
        queue_charge: 1000,
        ..Default::default()
    };
    let services = runtime::Services {
        limits,
        ..Default::default()
    };
    let hosts = gate.clone();
    let mut rt = Runtime::start_with_services(
        log,
        2.try_into().unwrap(),
        vec![configs, other],
        8.try_into().unwrap(),
        Arc::new(services),
        move || Gated {
            inner: TestHost::default(),
            gate: hosts.clone(),
        },
    )?;
    let g = rt.gateway();
    let follow = || msg::Subscribe::Request(p::Follow { series: None });
    let methods = || msg::AuthMethods::Request(p::Empty {});
    let io = io_runtime();
    let mut user = io.block_on(async {
        let mut user = g.connect(*A, Peer::Client).await.unwrap();
        sign_in(&mut user, 1, *A, 1).await;
        send(&user, 3, follow()).await;
        assert!(matches!(
            reply(&mut user, 3).await,
            protocol::Message::Subscribe(msg::Subscribe::Subscribed(_))
        ));
        user
    });
    assert_eq!(g.queued().bytes, 0);

    let app = rt.application(0);
    let writer = app.connect(*A)?;
    app_request(app, writer, 1, app_resume_session(*A, 1))?;
    gate.set(true);
    app.open(writer, ExchangeId(3), Exchange::Write(create_space("web")))?;
    gate.reached();

    io.block_on(async {
        // The session pool takes three openings. The fourth is refused at once.
        for id in [5, 7, 9, 11] {
            send(&user, id, head()).await;
        }
        assert!(busy(reply(&mut user, 11).await));
        // A stop is no opening and takes no room.
        send(&user, 3, msg::Subscribe::Stop(p::Empty {})).await;

        // Guests have a pool of their own, and a reconnect does not empty it.
        let mut guest = g.connect(*A, Peer::Client).await.unwrap();
        for id in [1, 3, 5] {
            send(&guest, id, methods()).await;
        }
        assert!(busy(reply(&mut guest, 5).await));
        drop(guest);
        let mut again = g.connect(*A, Peer::Client).await.unwrap();
        send(&again, 1, methods()).await;
        assert!(busy(reply(&mut again, 1).await));
        assert_eq!(
            g.queued(),
            Queued {
                bytes: 5000,
                peak_bytes: 5000,
                refused: 3
            }
        );

        // Another tenant has its own pools and its own engine.
        let mut other = g.connect(*B, Peer::Client).await.unwrap();
        sign_in(&mut other, 1, *B, 1).await;
        send(&other, 3, head()).await;
        assert!(matches!(
            reply(&mut other, 3).await,
            protocol::Message::Head(msg::Head::Result(_))
        ));

        gate.set(false);
        let (mut heads, mut stopped) = (0, false);
        while heads < 3 || !stopped {
            let Command::Send(body) = recv(&mut user).await else {
                panic!()
            };
            match client::Frame::decode(&body).unwrap().message {
                protocol::Message::Head(msg::Head::Result(_)) => heads += 1,
                protocol::Message::Subscribe(msg::Subscribe::Stopped(_)) => stopped = true,
                protocol::Message::Subscribe(msg::Subscribe::Committed(_)) => {}
                _ => panic!("unexpected message"),
            }
        }
        // The engine also takes what the closed tunnel left behind.
        timeout(Duration::from_secs(5), async {
            while g.queued().bytes != 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        send(&again, 3, methods()).await;
        assert!(matches!(
            reply(&mut again, 3).await,
            protocol::Message::AuthMethods(msg::AuthMethods::Result(_))
        ));
    });
    assert!(matches!(
        typed_reply(
            &mut VecDeque::from([next_output(rt.application(0))]),
            writer,
            ExchangeId(3)
        )?,
        Reply::Written { .. }
    ));
    assert!(g.queued().peak_bytes <= limits.queue_bytes);
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn request_rates_credential_attempts_and_tunnel_counts_refuse_with_busy() -> Result<()> {
    let none = |burst| Rate {
        burst,
        per_second: 0.0,
    };
    let limits = Limits {
        guest_tunnels_per_tenant: 1,
        credential_attempts_per_address: none(1.0),
        requests_per_principal: none(3.0),
        ..Default::default()
    };
    let services = runtime::Services {
        limits,
        ..Default::default()
    };
    let (_dir, rt, worker) = single("limits-rates", services)?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        // Signing in spends from the tunnel, later requests from the user.
        let mut alice = g.connect(*A, Peer::Client).await.unwrap();
        sign_in(&mut alice, 1, *A, 1).await;
        for id in [3, 5, 7] {
            send(&alice, id, head()).await;
            assert!(matches!(
                reply(&mut alice, id).await,
                protocol::Message::Head(msg::Head::Result(_))
            ));
        }
        send(&alice, 9, head()).await;
        assert!(busy(reply(&mut alice, 9).await));
        let mut second = g.connect(*A, Peer::Client).await.unwrap();
        sign_in(&mut second, 1, *A, 1).await;
        send(&second, 3, head()).await;
        assert!(busy(reply(&mut second, 3).await));
        let mut bob = g.connect(*A, Peer::Client).await.unwrap();
        sign_in(&mut bob, 1, *A, 2).await;
        send(&bob, 3, head()).await;
        assert!(matches!(
            reply(&mut bob, 3).await,
            protocol::Message::Head(msg::Head::Result(_))
        ));

        // One address block shares its credential attempts.
        let source = |last| Some(IpAddr::from([203, 0, 113, last]));
        let agent = || {
            msg::RequestAgentSession::Request(p::AgentAccessRequest {
                intent: p::AgentAccessIntent {
                    invite: 1,
                    key_id: 1,
                    signing_key: [7; 32],
                    author_time: 0,
                    nonce: [1; 8],
                },
                signature: [0; 64],
            })
        };
        let mut guest = g.connect_from(*A, Peer::Client, source(5)).await.unwrap();
        send(&guest, 1, agent()).await;
        assert!(!busy(reply(&mut guest, 1).await));
        send(&guest, 3, agent()).await;
        assert!(busy(reply(&mut guest, 3).await));
        assert!(g.connect(*A, Peer::Client).await.is_err());
        drop(guest);
        let mut near = connect_after_a_close(&g, source(77)).await;
        send(&near, 1, agent()).await;
        assert!(busy(reply(&mut near, 1).await));
        let restore = p::CustodyRestoreRequest {
            control_head: [0; 32],
            principal_id: 1,
            transfers: vec![],
            nonce: [0; 32],
            signer_id: 1,
            signature: [0; 64],
        };
        send(&near, 3, msg::RestoreCustody::Request(restore)).await;
        assert!(busy(reply(&mut near, 3).await));
        send(&near, 5, msg::AuthMethods::Request(p::Empty {})).await;
        assert!(!busy(reply(&mut near, 5).await));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_sign_in_moves_a_tunnel_from_the_guests_to_the_sessions_and_a_logout_back() -> Result<()> {
    let limits = Limits {
        tunnels_per_tenant: 1,
        guest_tunnels_per_tenant: 2,
        guest_tunnels_per_address: 1,
        ..Default::default()
    };
    let services = runtime::Services {
        limits,
        ..Default::default()
    };
    let (_dir, rt, worker) = single("limits-tunnels", services)?;
    let g = rt.gateway();
    io_runtime().block_on(async {
        let source = |third| Some(IpAddr::from([203, 0, third, 5]));
        let mut first = g.connect_from(*A, Peer::Client, source(1)).await.unwrap();
        assert!(refused(&g, source(1)).await);
        let mut second = g.connect_from(*A, Peer::Client, source(2)).await.unwrap();

        // The guests are full. One of them still signs in, which leaves
        // its place and the place of its address block to another guest.
        assert!(refused(&g, None).await);
        sign_in(&mut first, 1, *A, 1).await;
        let third = g.connect_from(*A, Peer::Client, source(1)).await.unwrap();
        assert!(refused(&g, None).await);

        // The sessions are full. The sign-in is refused, nothing is bound
        // and the tunnel stays a guest.
        send(&second, 1, resume(*A, 2)).await;
        assert!(busy(reply(&mut second, 1).await));
        send(&second, 3, head()).await;
        assert!(matches!(
            reply(&mut second, 3).await,
            protocol::Message::Head(msg::Head::Refused(_))
        ));
        assert!(refused(&g, None).await);

        // A logout makes a guest again and frees the place of the session.
        send(&first, 3, msg::Logout::Request(p::Empty {})).await;
        assert!(matches!(recv(&mut first).await, Command::SetLimit(_)));
        reply(&mut first, 3).await;
        sign_in(&mut second, 5, *A, 2).await;
        send(&first, 5, resume(*A, 1)).await;
        assert!(busy(reply(&mut first, 5).await));
        assert!(refused(&g, source(2)).await);
        drop(first);
        drop(connect_after_a_close(&g, source(2)).await);
        drop(third);
        connect_after_a_close(&g, source(1)).await;
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_silent_guest_is_closed_and_a_session_is_not() -> Result<()> {
    let (_dir, log, configs, worker) = tenants("limits-idle", &[*A])?;
    let gate = Arc::new(Gate::default());
    let limits = Limits {
        guest_idle: Duration::from_millis(500),
        guest_exchange: Duration::from_millis(1500),
        ..Default::default()
    };
    let services = runtime::Services {
        limits,
        ..Default::default()
    };
    let hosts = gate.clone();
    let mut rt = Runtime::start_with_services(
        log,
        1.try_into().unwrap(),
        vec![configs],
        8.try_into().unwrap(),
        Arc::new(services),
        move || Gated {
            inner: TestHost::default(),
            gate: hosts.clone(),
        },
    )?;
    let g = rt.gateway();
    let methods = || msg::AuthMethods::Request(p::Empty {});
    let io = io_runtime();
    let mut user = io.block_on(async {
        let connected = Instant::now();
        let mut silent = g.connect(*A, Peer::Client).await.unwrap();
        let mut active = g.connect(*A, Peer::Client).await.unwrap();
        let mut user = g.connect(*A, Peer::Client).await.unwrap();
        sign_in(&mut user, 1, *A, 1).await;

        // A message restarts the deadline of a guest. A reply does not.
        tokio::time::sleep(limits.guest_idle / 2).await;
        let sent = Instant::now();
        send(&active, 1, methods()).await;
        assert!(matches!(
            reply(&mut active, 1).await,
            protocol::Message::AuthMethods(msg::AuthMethods::Result(_))
        ));
        assert!(matches!(recv(&mut silent).await, Command::Close));
        assert!(connected.elapsed() >= limits.guest_idle);
        assert!(matches!(recv(&mut active).await, Command::Close));
        assert!(sent.elapsed() >= limits.guest_idle);
        user
    });

    // A guest with an open exchange has the longer deadline.
    let app = rt.application(0);
    let writer = app.connect(*A)?;
    app_request(app, writer, 1, app_resume_session(*A, 1))?;
    gate.set(true);
    app.open(writer, ExchangeId(3), Exchange::Write(create_space("web")))?;
    gate.reached();
    io.block_on(async {
        let mut waiting = g.connect(*A, Peer::Client).await.unwrap();
        let sent = Instant::now();
        send(&waiting, 1, methods()).await;
        assert!(matches!(recv(&mut waiting).await, Command::Close));
        assert!(sent.elapsed() >= limits.guest_exchange);
        gate.set(false);

        // The session was silent for longer than either deadline.
        send(&user, 3, head()).await;
        assert!(matches!(
            reply(&mut user, 3).await,
            protocol::Message::Head(msg::Head::Result(_))
        ));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_listener_refuses_a_socket_over_the_count_of_its_address() -> Result<()> {
    let limits = Limits {
        connections_per_address: 1,
        ..Default::default()
    };
    let services = runtime::Services {
        limits,
        ..Default::default()
    };
    let (dir, rt, worker) = single("limits-sockets", services)?;
    let site = Arc::new(edge::web::Site {
        public_origin: None,
        web: Some(dir.0.clone()),
        releases: None,
        published: "",
    });
    let gateway = rt.gateway();
    io_runtime().block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(edge::web::serve(listener, None, gateway.clone(), *A, site));
        let health = b"GET /health HTTP/1.1\r\nhost: localhost\r\n\r\n";
        let mut first = TcpStream::connect(address).await.unwrap();
        first.write_all(health).await.unwrap();
        let mut answer = [0; 12];
        first.read_exact(&mut answer).await.unwrap();
        assert_eq!(&answer, b"HTTP/1.1 200");
        let mut second = TcpStream::connect(address).await.unwrap();
        let _ = second.write_all(health).await;
        assert!(matches!(second.read(&mut answer).await, Ok(0) | Err(_)));
        // The member listener counts the same address block.
        assert!(gateway.accept(Listener::Member, address.ip()).is_none());
        drop(first);
        timeout(Duration::from_secs(5), async {
            loop {
                let mut next = TcpStream::connect(address).await.unwrap();
                let _ = next.write_all(health).await;
                if next.read_exact(&mut answer).await.is_ok() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        server.abort();
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn a_link_registration_out_of_form_is_refused_and_the_tenant_keeps_serving() -> Result<()> {
    let (_dir, rt, worker) = single("limits-link-form", Default::default())?;
    let g = rt.gateway();
    let registration = || p::ProposedWrite {
        signing_context_hint: None,
        header: p::ProposalHeader {
            author_kind: AuthorKind::User,
            author: 9,
            session: None,
            author_time: 1,
            operation_id: ops::REGISTER_LINK_KEY,
            nonce: [1; 8],
        },
        mutations: vec![],
        signature: None,
    };
    io_runtime().block_on(async {
        let mut user = g.connect(*A, Peer::Client).await.unwrap();
        sign_in(&mut user, 1, *A, 1).await;
        let mut guest = g.connect(*A, Peer::Client).await.unwrap();
        send(
            &guest,
            1,
            msg::CheckSignedLink::Request(p::SignedLinkCheck {
                operation_id: ops::ENROLLMENT_REQUEST,
                key_id: 1,
                proof: [1; 64],
            }),
        )
        .await;
        assert!(matches!(
            reply(&mut guest, 1).await,
            protocol::Message::CheckSignedLink(msg::CheckSignedLink::Refused(_))
        ));
        send(&guest, 3, msg::RegisterLinkKey::Request(registration())).await;
        assert!(matches!(
            reply(&mut guest, 3).await,
            protocol::Message::RegisterLinkKey(msg::RegisterLinkKey::Refused(_))
        ));
        send(&user, 5, msg::RegisterLinkKey::Request(registration())).await;
        assert!(matches!(
            reply(&mut user, 5).await,
            protocol::Message::RegisterLinkKey(msg::RegisterLinkKey::Refused(_))
        ));
        send(&user, 3, head()).await;
        assert!(matches!(
            reply(&mut user, 3).await,
            protocol::Message::Head(msg::Head::Result(_))
        ));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}
