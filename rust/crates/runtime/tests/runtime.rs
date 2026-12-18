use blocklog::{Log, TenantId};
use datamodel::{
    block::{AuthorKind, EventHeader, EventHeaderSession},
    entities::{core::*, reported::*},
};
use engine::{Caller, Committer, Engine, Error, Mutation, Operation, Proposal, Result, submission};
use matstate::PageSize;
use runtime::{
    ConnectionId, Continuation, Credential, EngineRuntime, Exchange, ExchangeId, Host, Identity,
    Incoming, Input, Message, Output, Primary, Query, Reply, Request, RequestId, Runtime,
    TenantConfig,
};
use std::{
    collections::VecDeque,
    fs, io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const A: TenantId = [1; 32];
const B: TenantId = [2; 32];
const ALICE: ConnectionId = ConnectionId {
    application: 1,
    id: 1,
};
const BOB: ConnectionId = ConnectionId {
    application: 2,
    ..ALICE
};

#[derive(Default)]
struct TestHost {
    fail_sign: bool,
    time: Arc<AtomicI64>,
    tick: i64,
    vault: runtime::vault::Vault,
    managed: Arc<std::sync::atomic::AtomicBool>,
    cluster: Option<Arc<edge::cluster::Directory>>,
    cluster_loaded: std::sync::atomic::AtomicBool,
    listeners: Option<edge::listeners::Watch>,
    settings: Option<SystemConfig>,
    bootstrap_custody: bool,
    recovery: Arc<std::sync::OnceLock<RootKey>>,
    seed: Option<fn(&mut Engine) -> Result<()>>,
    authority: Arc<std::sync::OnceLock<runtime::pki::Authority>>,
}

const SESSION: Identity = Identity {
    principal_id: 9,
    caller: Caller::UserSession(88),
    expires_at: 100,
};

fn reply(outputs: &mut VecDeque<Output>, connection: ConnectionId, id: u64) -> Result<Reply> {
    typed_reply(outputs, connection, RequestId(id))
}

fn typed_reply<I: Eq + std::fmt::Debug>(
    outputs: &mut VecDeque<Output<I>>,
    connection: ConnectionId,
    id: I,
) -> Result<Reply> {
    let output = outputs.pop_front().unwrap();
    let Output::Send {
        connection: to,
        message: Message::Reply {
            id: received,
            result,
        },
    } = output
    else {
        panic!("expected reply, got {output:?}");
    };
    assert_eq!((to, received), (connection, id));
    result
}

impl Host for TestHost {
    fn authenticate(
        &self,
        tenant: TenantId,
        engine: &Engine,
        _: i64,
        credential: &[u8],
    ) -> Result<Caller> {
        match credential {
            [t, 1] if *t == tenant[0] => Ok(SESSION.caller),
            [t, 2] if *t == tenant[0] => Ok(Caller::UserSession(89)),
            _ => runtime::authenticate(engine, credential),
        }
    }

    fn sign(&self, tenant: TenantId, _: &Proposal) -> io::Result<NonEmptyBytes> {
        if self.fail_sign {
            return Err(io::Error::other("key unavailable"));
        }
        Ok(NonEmptyBytes(tenant.to_vec()))
    }

    fn verify(&self, tenant: &TenantId, block: &datamodel::block::Block) -> Result<()> {
        assert_eq!(block.seal.signature, tenant.to_vec());
        Ok(())
    }
    fn vault(&self, _: TenantId) -> Option<&runtime::vault::Vault> {
        Some(&self.vault)
    }
    fn now(&self) -> i64 {
        self.time.fetch_add(self.tick, Ordering::Relaxed)
    }
    fn managed(&self, _: TenantId) -> bool {
        self.managed.load(Ordering::Relaxed)
    }
    fn published(
        &self,
        tenant: TenantId,
        engine: &Engine,
        changes: &runtime::EntityChanges,
    ) -> Result<()> {
        if tenant != A {
            return Ok(());
        }
        if let Some(directory) = &self.cluster {
            // A host loads the directory before it starts the runtime.
            let loaded = self.cluster_loaded.swap(true, Ordering::Relaxed);
            directory.refresh(tenant, engine, loaded.then_some(changes), self)?;
        }
        if let Some(watch) = &self.listeners {
            watch.published(engine, changes)?;
        }
        Ok(())
    }
}

struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn alice_session() -> UserSession {
    UserSession::from(LogicalUserSession {
        user_key_id: None,
        id: 88,
        user_id: 9,
        session_id: NonEmptyString("alice".into()),
        token_hash: Some(NonEmptyBytes(vec![7])),
        requesting_address: "local".into(),
        user_agent: "test".into(),
        expires_at: 100,
        revoked_at: None,
    })
}

fn access_rules(with_nodes: bool) -> Vec<AuthzRule> {
    use AuthzRuleKind as K;
    let mut kinds = vec![
        K::AuthzSpaceRule(AuthzSpaceRule {
            permissions: vec![AuthzSpacePermission::Manage],
        }),
        K::AuthzDeploymentRule(AuthzDeploymentRule {
            permissions: {
                use AuthzDeploymentPermission::*;
                if with_nodes {
                    vec![View, ViewLogs, Write, Delete, UseHostNetwork]
                } else {
                    vec![View, Write]
                }
            },
            scope: AuthzDeploymentRuleScope::AuthzAllSpaces(AuthzAllSpaces {}),
        }),
        K::AuthzAssetRule(AuthzAssetRule {
            permissions: {
                use AuthzAssetPermission::*;
                vec![View, Write, Delete]
            },
            spaces: AuthzAssetRuleSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
        }),
        K::AuthzSecretRule(AuthzSecretRule {
            permissions: {
                use AuthzSecretPermission::*;
                vec![View, Reveal, Write, Delete]
            },
            spaces: AuthzSecretRuleSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
        }),
        K::AuthzAccessRule(AuthzAccessRule {
            permissions: vec![AuthzAccessPermission::View, AuthzAccessPermission::Write],
        }),
        K::AuthzClusterRule(AuthzClusterRule {
            permissions: vec![
                AuthzClusterPermission::View,
                AuthzClusterPermission::Configure,
            ],
        }),
        K::AuthzNodeAccessPolicyRule(AuthzNodeAccessPolicyRule {
            permissions: {
                use AuthzNodeAccessPolicyPermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzSpaceDomainPolicyRule(AuthzSpaceDomainPolicyRule {
            permissions: {
                use AuthzSpaceDomainPolicyPermission::*;
                vec![View, Manage]
            },
        }),
        K::AuthzUserRule(AuthzUserRule {
            permissions: vec![AuthzUserPermission::View],
        }),
    ];
    if with_nodes {
        kinds.extend([
            K::AuthzNodeRule(AuthzNodeRule {
                permissions: {
                    use AuthzNodePermission::*;
                    vec![View, ViewLogs, Enrol, Update, Evict, Upgrade]
                },
            }),
            K::AuthzServiceAccountRule(AuthzServiceAccountRule {
                permissions: {
                    use AuthzServiceAccountPermission::*;
                    vec![View, Manage, RunAs]
                },
                service_accounts: AuthzServiceAccountRuleServiceAccounts::AuthzAllServiceAccounts(
                    AuthzAllServiceAccounts {},
                ),
            }),
            K::AuthzPlainValueRule(AuthzPlainValueRule {
                permissions: {
                    use AuthzPlainValuePermission::*;
                    vec![View, Write, Delete]
                },
                spaces: AuthzPlainValueRuleSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
            }),
        ]);
    }
    kinds
        .into_iter()
        .map(|kind| AuthzRule {
            effect: AuthzRuleEffect::AuthzAllow(AuthzAllow {
                delegation_allowed: false,
            }),
            kind,
        })
        .collect()
}

fn initial_access() -> Vec<engine::Entity> {
    let user = User::from(LogicalUser {
        id: 9,
        name: Some(NonEmptyString("alice".into())),
        email: None,
        web_authn_id: vec![9; 16],
        password_hash: None,
        status: UserStatus::Active,
        invite: None,
    });
    let session = alice_session();
    let grant = AuthzGrant {
        id: 1,
        name: None,
        disabled: false,
        builtin: AuthzGrantBuiltin::None,
        users: AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: vec![9] }),
        grant: AuthzGrantGrant::AuthzRules(AuthzRules {
            rules: access_rules(false),
        }),
    };
    let [template, _] = engine::builtin::templates();
    let bob = User::from(LogicalUser {
        id: 10,
        name: Some(NonEmptyString("bob".into())),
        web_authn_id: vec![10],
        ..LogicalUser::try_from(user.clone()).unwrap()
    });
    let second = UserSession::from(LogicalUserSession {
        user_key_id: None,
        id: 89,
        user_id: 10,
        expires_at: 200,
        session_id: NonEmptyString("bob".into()),
        token_hash: Some(NonEmptyBytes(vec![8])),
        ..LogicalUserSession::try_from(session.clone()).unwrap()
    });
    vec![
        user.into(),
        bob.into(),
        session.into(),
        second.into(),
        template.into(),
        grant.into(),
    ]
}

fn tenants(
    name: &str,
    ids: &[TenantId],
) -> Result<(
    Directory,
    blocklog::Appender,
    Vec<TenantConfig>,
    thread::JoinHandle<()>,
)> {
    let dir =
        Directory(std::env::temp_dir().join(format!("runtime-{}-{name}", std::process::id())));
    fs::create_dir(&dir.0)?;
    let (log, worker) = Log::open(&dir.0, 1 << 20)?.start(1 << 16)?;
    let host = TestHost::default();
    let mut genesis = Committer::new(log.clone());
    let page = PageSize::new(16384).unwrap();
    for &tenant in ids {
        let path = dir.0.join(format!("{}.mat", tenant[0]));
        genesis.attach(tenant, Engine::create(&path, page)?, |_, _| unreachable!())?;
        genesis.run(
            tenant,
            |engine| {
                engine.start_primary(1, 1, 0)?;
                engine.bootstrap_access(0, initial_access())
            },
            |p| host.sign(tenant, p),
        )?;
        genesis.wait()?.unwrap();
        genesis.detach(&tenant).close()?;
    }
    drop(genesis);
    let mut configs = Vec::new();
    for &id in ids {
        configs.push(TenantConfig {
            id,
            engine: Engine::open(dir.0.join(format!("{}.mat", id[0])), page)?,
            primary: Primary { node: 1, epoch: 1 },
        });
    }
    Ok((dir, log, configs, worker))
}

fn setup(
    name: &str,
    batch: usize,
) -> Result<(Directory, EngineRuntime, TestHost, thread::JoinHandle<()>)> {
    let (dir, log, configs, worker) = tenants(name, &[A, B])?;
    let host = TestHost::default();
    let mut rt = EngineRuntime::new(log, batch.try_into().unwrap());
    for tenant in configs {
        rt.attach(tenant, 0, &host)?;
    }
    Ok((dir, rt, host, worker))
}

fn close(rt: EngineRuntime, now: i64, host: &TestHost) -> Result<VecDeque<Output>> {
    host.time.store(now, Ordering::Relaxed);
    rt.drain(host)
}

fn register(rt: &mut EngineRuntime, connection: ConnectionId, tenant: TenantId) {
    rt.receive(Input {
        charge: None,
        tenant,
        connection,
        message: Incoming::Register,
    });
}

fn request(tenant: TenantId, connection: ConnectionId, id: u64, request: Request) -> Input {
    Input {
        charge: None,
        tenant,
        connection,
        message: Incoming::Request {
            id: RequestId(id),
            request,
        },
    }
}

fn disconnect(tenant: TenantId, connection: ConnectionId) -> Input {
    Input {
        charge: None,
        tenant,
        connection,
        message: Incoming::Disconnect,
    }
}

fn resume_session(tenant: TenantId, account: u8) -> Request {
    Request::ResumeSession(Credential(vec![tenant[0], account]))
}

fn connect(
    rt: &mut EngineRuntime,
    host: &TestHost,
    connection: ConnectionId,
    tenant: TenantId,
) -> Result<()> {
    register(rt, connection, tenant);
    rt.receive(request(tenant, connection, 0, resume_session(tenant, 1)));
    assert!(rt.run_ready(0, host)?);
    assert!(matches!(
        reply(&mut rt.outbox, connection, 0)?,
        Reply::Authenticated(SESSION)
    ));
    Ok(())
}

fn protected(
    app: &runtime::Application,
    c: ConnectionId,
    key: &str,
    value: &[u8],
) -> Result<Exchange> {
    let Reply::CustodialKey(public) = app_request(app, c, 81, Exchange::CustodialKey(1))? else {
        panic!()
    };
    let secret = Secret::from(LogicalSecret {
        id: 0,
        key: FileName(key.into()),
        space_id: Some(SpaceNumber(1)),
        directory_id: None,
        sealed: None,
        value: None,
    });
    let op = Operation {
        header: user_header(submission::SECRET_VALUE),
        signature: None,
        changes: vec![Mutation::Create(secret.into())],
    };
    let parts = custody::encrypt(public, op.custody_origin().unwrap(), value).unwrap();
    Ok(Exchange::Protected(op, Box::new(parts)))
}
fn reveal(app: &runtime::Application, c: ConnectionId, r: SecretRef) -> Result<Vec<u8>> {
    let Reply::PreparedRelease(ctx) = app_request(app, c, 82, Exchange::PrepareReveal(r))? else {
        panic!()
    };
    let recipient = custody::Recipient::new().unwrap();
    let Reply::Secret(result) = app_request(
        app,
        c,
        83,
        Exchange::RevealSecret(Box::new(recipient.request(ctx.clone()))),
    )?
    else {
        panic!()
    };
    let datamodel::protocols::ReleasedValueContent::CustodialRelease(v) = result.content else {
        panic!()
    };
    Ok(recipient.decrypt(ctx, *v).unwrap())
}

fn user_header(operation_id: u32) -> EventHeader {
    EventHeader {
        author_kind: AuthorKind::User,
        author: 9,
        session: Some(EventHeaderSession::UserSessionId(88)),
        author_time: 1,
        operation_id,
    }
}

fn create(name: &str) -> Request {
    Request::Write(create_space(name))
}

fn create_space(name: &str) -> Operation {
    Operation {
        header: user_header(submission::ENTITY_WRITES),
        changes: vec![Mutation::Create(
            Space {
                id: SpaceNumber(0),
                name: Label(name.into()),
            }
            .into(),
        )],
        signature: None,
    }
}

fn accept(rt: &mut EngineRuntime, now: i64) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !rt.try_accept(now, &TestHost::default())? {
        assert!(Instant::now() < deadline, "no log completion");
        thread::park_timeout(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn resume_session_binds_only_a_verified_identity_and_gates_following_requests() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("resume_session", 4)?;
    assert_eq!(resume_session(A, 1).operation_id(), 0x0001_0002);
    register(&mut rt, ALICE, A);
    for (id, req) in [
        (1, Request::Query(Query::Head)),
        (2, resume_session(B, 1)),
        (3, Request::Subscribe { series: None }),
        (4, create("denied")),
    ] {
        rt.receive(request(A, ALICE, id, req));
    }
    rt.run_ready(1, &host)?;
    rt.run_ready(1, &host)?;
    for id in 1..=4 {
        assert!(matches!(
            reply(&mut rt.outbox, ALICE, id),
            Err(Error::Denied)
        ));
    }
    rt.receive(request(A, ALICE, 5, resume_session(A, 1)));
    rt.receive(request(A, ALICE, 6, Request::Query(Query::Head)));
    rt.receive(request(A, ALICE, 7, resume_session(A, 2)));
    rt.receive(request(A, ALICE, 8, create("web")));
    rt.run_ready(2, &host)?;
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 5)?,
        Reply::Authenticated(SESSION)
    ));
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 6)?,
        Reply::Head(Some(1))
    ));
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 7),
        Err(Error::Denied)
    ));
    let mut remaining = close(rt, 3, &host)?;
    worker.join().unwrap();
    assert!(matches!(
        reply(&mut remaining, ALICE, 8)?,
        Reply::Written { seq: 2, .. }
    ));
    assert!(remaining.is_empty());
    Ok(())
}

#[test]
fn logout_clears_the_subscription_and_allows_a_new_identity() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("logout", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    rt.receive(request(A, ALICE, 1, Request::Subscribe { series: None }));
    rt.receive(request(A, ALICE, 2, Request::Logout));
    rt.receive(request(A, ALICE, 3, Request::Query(Query::Head)));
    rt.receive(request(A, ALICE, 4, resume_session(A, 2)));
    rt.run_ready(1, &host)?;
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 1)?,
        Reply::Subscribed(Some(1))
    ));
    assert!(matches!(
        rt.outbox.pop_front(),
        Some(Output::Send {
            connection: ALICE,
            message: Message::End { id: RequestId(1) },
        })
    ));
    assert!(matches!(reply(&mut rt.outbox, ALICE, 2)?, Reply::LoggedOut));
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 3),
        Err(Error::Denied)
    ));
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 4)?,
        Reply::Authenticated(Identity {
            caller: Caller::UserSession(89),
            principal_id: 10,
            ..
        })
    ));
    assert_eq!(rt.next_wakeup(), Some(200));
    rt.receive(request(A, ALICE, 5, create("wrong-user")));
    rt.run_ready(2, &host)?;
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 5),
        Err(Error::Denied)
    ));
    register(&mut rt, BOB, A);
    rt.receive(request(A, BOB, 1, resume_session(A, 1)));
    rt.receive(request(A, BOB, 2, create("web")));
    let mut remaining = close(rt, 3, &host)?;
    worker.join().unwrap();
    assert!(matches!(
        reply(&mut remaining, BOB, 1)?,
        Reply::Authenticated(SESSION)
    ));
    assert!(matches!(
        reply(&mut remaining, BOB, 2)?,
        Reply::Written { seq: 2, .. }
    ));
    assert!(remaining.is_empty());
    Ok(())
}

#[test]
fn one_publication_pass_releases_all_waiting_tenants_before_their_next_turn() -> Result<()> {
    let (_dir, log, configs, worker) = tenants("publish-batch", &[A, B])?;
    let host = TestHost::default();
    let mut rt = EngineRuntime::new(log.clone(), 1.try_into().unwrap());
    for config in configs {
        rt.attach(config, 0, &host)?;
    }
    connect(&mut rt, &host, ALICE, A)?;
    connect(&mut rt, &host, BOB, B)?;
    for (tenant, connection) in [(A, ALICE), (B, BOB)] {
        rt.receive(request(tenant, connection, 1, create("web")));
        rt.receive(request(tenant, connection, 2, Request::Query(Query::Head)));
        assert!(rt.run_ready(1, &host)?);
    }
    assert!(!rt.run_ready(1, &host)?);

    // A record larger than the group budget gets its own sync. Once it
    // completes the appender has sent both earlier notices, in any grouping.
    let mut marker = blocklog::Notices::default();
    log.submit(
        blocklog::Record::encode([3; 32], 1, 0, |b| b.resize(1 << 17, 0))?,
        &marker,
    )?;
    marker.recv();
    drop(log);

    assert!(rt.try_accept(2, &host)?);
    assert!(!rt.try_accept(2, &host)?);
    for c in [ALICE, BOB] {
        assert!(matches!(
            reply(&mut rt.outbox, c, 1)?,
            Reply::Written { seq: 2, .. }
        ));
    }
    for c in [ALICE, BOB] {
        assert!(rt.run_ready(2, &host)?);
        assert!(matches!(reply(&mut rt.outbox, c, 2)?, Reply::Head(Some(2))));
    }
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn one_block_holds_success_and_refusal_while_another_tenant_runs() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("batch", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    connect(&mut rt, &host, BOB, B)?;
    rt.receive(request(A, ALICE, 1, Request::Subscribe { series: None }));
    rt.receive(request(A, ALICE, 2, create("web")));
    rt.receive(request(A, ALICE, 3, create("web")));
    rt.receive(request(A, ALICE, 4, create("api")));
    rt.run_ready(1, &host)?;
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 1)?,
        Reply::Subscribed(Some(1))
    ));
    rt.run_ready(2, &host)?;
    rt.receive(request(A, ALICE, 5, Request::Query(Query::Head)));
    rt.receive(request(B, BOB, 2, Request::Query(Query::Head)));
    assert!(rt.run_ready(3, &host)?);
    assert!(!rt.run_ready(3, &host)?);
    assert!(matches!(
        reply(&mut rt.outbox, BOB, 2)?,
        Reply::Head(Some(1))
    ));
    assert!(rt.outbox.is_empty());
    accept(&mut rt, 4)?;
    assert!(rt.run_ready(4, &host)?);
    assert!(
        matches!(reply(&mut rt.outbox, ALICE,2)?,Reply::Written {seq:2, mutations,..} if mutations[0].entity_id == 1)
    );
    assert!(reply(&mut rt.outbox, ALICE, 3).is_err());
    assert!(
        matches!(reply(&mut rt.outbox, ALICE,4)?,Reply::Written {seq:2, mutations,..} if mutations[0].entity_id == 2)
    );
    assert!(matches!(
        rt.outbox.pop_front(),
        Some(Output::Send {
            connection: ALICE,
            message: Message::Committed {
                id: RequestId(1),
                seq: 2
            }
        })
    ));
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 5)?,
        Reply::Head(Some(2))
    ));
    close(rt, 5, &host)?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn disconnect_preserves_both_submitted_and_queued_writes() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("disconnect", 1)?;
    connect(&mut rt, &host, ALICE, A)?;
    rt.receive(request(A, ALICE, 1, Request::Subscribe { series: None }));
    rt.run_ready(1, &host)?;
    rt.outbox.clear();
    rt.receive(request(A, ALICE, 2, create("web")));
    rt.receive(request(A, ALICE, 3, create("queued")));
    rt.run_ready(2, &host)?;
    rt.receive(disconnect(A, ALICE));
    let next = ConnectionId { id: 2, ..ALICE };
    register(&mut rt, next, A);
    rt.receive(request(A, next, 1, Request::Query(Query::Head)));
    rt.receive(request(A, next, 2, resume_session(A, 1)));
    rt.receive(request(A, next, 3, Request::Query(Query::Head)));
    let mut remaining = close(rt, 3, &host)?;
    worker.join().unwrap();
    remaining.retain(|o| matches!(o,Output::Send{connection,..} if *connection==next));
    assert!(matches!(reply(&mut remaining, next, 1), Err(Error::Denied)));
    assert!(matches!(
        reply(&mut remaining, next, 2)?,
        Reply::Authenticated(SESSION)
    ));
    assert!(matches!(
        reply(&mut remaining, next, 3)?,
        Reply::Head(Some(3))
    ));
    assert!(remaining.is_empty());
    Ok(())
}

#[test]
fn expiry_while_committing_closes_only_the_expired_connection() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("expiry", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    register(&mut rt, BOB, A);
    rt.receive(request(A, BOB, 1, resume_session(A, 2)));
    rt.receive(request(A, ALICE, 1, Request::Subscribe { series: None }));
    rt.receive(request(A, BOB, 2, Request::Subscribe { series: None }));
    rt.receive(request(A, ALICE, 2, create("web")));
    rt.run_ready(1, &host)?;
    rt.outbox.clear();
    rt.run_ready(2, &host)?;
    assert_eq!(rt.next_wakeup(), Some(100));
    assert!(!rt.run_ready(99, &host)?);
    assert!(rt.run_ready(100, &host)?);
    assert_eq!(rt.next_wakeup(), Some(200));
    accept(&mut rt, 101)?;
    assert!(matches!(
        rt.outbox.pop_front(),
        Some(Output::Close { connection: ALICE })
    ));
    assert!(matches!(
        rt.outbox.pop_front(),
        Some(Output::Send {
            connection: BOB,
            message: Message::Committed {
                id: RequestId(2),
                seq: 2
            }
        })
    ));
    rt.receive(disconnect(A, BOB));
    assert_eq!(rt.next_wakeup(), None);
    assert!(rt.outbox.is_empty());
    close(rt, 102, &host)?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn completion_checks_expiry_even_when_the_timer_has_not_run() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("expiry-at-accept", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    rt.receive(request(A, ALICE, 1, create("web")));
    rt.run_ready(99, &host)?;
    accept(&mut rt, 100)?;
    assert!(matches!(
        rt.outbox.pop_front(),
        Some(Output::Close { connection: ALICE })
    ));
    let next = ConnectionId { id: 2, ..ALICE };
    register(&mut rt, next, B);
    rt.receive(request(B, next, 2, resume_session(B, 1)));
    rt.run_ready(100, &host)?;
    assert!(matches!(reply(&mut rt.outbox, next, 2), Err(Error::Denied)));
    assert!(rt.outbox.is_empty());
    close(rt, 101, &host)?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn pending_requests_run_round_robin() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("fair", 2)?;
    connect(&mut rt, &host, ALICE, A)?;
    connect(&mut rt, &host, BOB, B)?;
    for i in 1..=4 {
        rt.receive(request(A, ALICE, i, Request::Query(Query::Head)));
    }
    rt.receive(request(B, BOB, 1, Request::Query(Query::Head)));
    rt.run_ready(1, &host)?;
    assert_eq!(rt.outbox.len(), 2);
    rt.run_ready(1, &host)?;
    assert!(matches!(
        rt.outbox.back(),
        Some(Output::Send {
            connection: BOB,
            ..
        })
    ));
    let remaining = close(rt, 2, &host)?;
    worker.join().unwrap();
    assert_eq!(remaining.len(), 5);
    Ok(())
}

#[test]
fn unsubscribe_precedes_the_next_write() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("unsubscribe", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    connect(&mut rt, &host, BOB, A)?;
    rt.receive(request(A, BOB, 2, Request::Subscribe { series: None }));
    rt.receive(request(A, ALICE, 1, create("web")));
    rt.receive(request(
        A,
        BOB,
        3,
        Request::Unsubscribe {
            subscription: RequestId(2),
        },
    ));
    rt.receive(request(A, ALICE, 2, create("api")));
    let mut remaining = close(rt, 2, &host)?;
    worker.join().unwrap();
    assert!(matches!(
        reply(&mut remaining, BOB, 2)?,
        Reply::Subscribed(Some(1))
    ));
    assert!(matches!(
        reply(&mut remaining, ALICE, 1)?,
        Reply::Written { seq: 2, .. }
    ));
    assert!(matches!(
        remaining.pop_front(),
        Some(Output::Send {
            connection: BOB,
            message: Message::Committed {
                id: RequestId(2),
                seq: 2
            }
        })
    ));
    assert!(matches!(
        remaining.pop_front(),
        Some(Output::Send {
            connection: BOB,
            message: Message::End { id: RequestId(2) },
        })
    ));
    assert!(matches!(
        reply(&mut remaining, BOB, 3)?,
        Reply::Unsubscribed
    ));
    assert!(matches!(
        reply(&mut remaining, ALICE, 2)?,
        Reply::Written { seq: 3, .. }
    ));
    assert!(remaining.is_empty());
    Ok(())
}

#[test]
fn failed_signing_releases_no_success_or_event() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("failure", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    rt.receive(request(A, ALICE, 1, Request::Subscribe { series: None }));
    rt.run_ready(1, &host)?;
    rt.outbox.clear();
    let host = TestHost {
        fail_sign: true,
        ..TestHost::default()
    };
    rt.receive(request(A, ALICE, 2, create("web")));
    assert!(matches!(rt.run_ready(2, &host), Err(Error::Log(_))));
    assert!(rt.outbox.is_empty());
    drop(rt);
    worker.join().unwrap();
    Ok(())
}

#[test]
#[ignore = "allocates a million logical connections"]
fn million_connections() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("million", 4)?;
    let connection = |n: u32| ConnectionId {
        application: (n % 16) as usize,
        id: u64::from(n / 16),
    };
    for n in 0..1_000_000 {
        register(&mut rt, connection(n), A);
    }
    assert!(!rt.run_ready(1, &host)?);
    let last = connection(999_999);
    rt.receive(request(A, last, 6, resume_session(A, 1)));
    rt.receive(request(A, last, 7, Request::Query(Query::Head)));
    rt.run_ready(2, &host)?;
    assert!(matches!(
        reply(&mut rt.outbox, last, 6)?,
        Reply::Authenticated(SESSION)
    ));
    assert!(matches!(
        reply(&mut rt.outbox, last, 7)?,
        Reply::Head(Some(1))
    ));
    for n in 0..1_000_000 {
        rt.receive(disconnect(A, connection(n)));
    }
    close(rt, 3, &host)?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn resumed_session_cannot_write_as_another_session() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("write-session", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    let Request::Write(mut op) = create("web") else {
        unreachable!()
    };
    op.header.session = Some(EventHeaderSession::UserSessionId(89));
    rt.receive(request(A, ALICE, 1, Request::Write(op)));
    rt.receive(request(A, ALICE, 2, Request::Query(Query::Head)));
    let mut remaining = close(rt, 1, &host)?;
    worker.join().unwrap();
    assert!(matches!(
        reply(&mut remaining, ALICE, 1),
        Err(Error::Denied)
    ));
    assert!(matches!(
        reply(&mut remaining, ALICE, 2)?,
        Reply::Head(Some(1))
    ));
    Ok(())
}

#[test]
fn pending_resume_session_debug_output_hides_the_credential() {
    let input = request(
        A,
        ALICE,
        1,
        Request::ResumeSession(Credential(vec![85, 99, 117])),
    );
    assert!(!format!("{input:?}").contains("85, 99, 117"));
}

#[test]
fn revoking_a_bound_session_stops_writes_and_notifications() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("revoke", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    rt.receive(request(A, ALICE, 1, Request::Subscribe { series: None }));
    rt.run_ready(1, &host)?;
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 1)?,
        Reply::Subscribed(Some(1))
    ));

    rt.receive(request(A, ALICE, 5, Request::SubscribeState));
    rt.run_ready(1, &host)?;
    assert!(matches!(
        rt.outbox.pop_front(),
        Some(Output::Send {
            connection: ALICE,
            message: Message::Sidecars {
                id: RequestId(5),
                ..
            }
        })
    ));
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 5)?,
        Reply::Following(_)
    ));

    let mut session = alice_session();
    session.redacted.token_hash = None;
    session.unredacted.revoked_at = Some(2);
    let revoke = Operation {
        header: user_header(submission::VIEWED_UPDATES),
        changes: vec![Mutation::Update {
            entity: session.into(),
            version: 2,
        }],
        signature: None,
    };
    rt.receive(request(A, ALICE, 2, Request::Write(revoke)));
    rt.receive(request(A, ALICE, 3, create("late")));
    rt.run_ready(2, &host)?;
    assert!(rt.outbox.is_empty());
    accept(&mut rt, 3)?;
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 2)?,
        Reply::Written {
            seq: 2,
            frame: None,
            ..
        }
    ));
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 3),
        Err(Error::Denied)
    ));
    assert!(matches!(
        rt.outbox.pop_front(),
        Some(Output::Close { connection: ALICE })
    ));
    assert!(rt.outbox.is_empty());
    let next = ConnectionId { id: 2, ..ALICE };
    register(&mut rt, next, A);
    rt.receive(request(A, next, 4, resume_session(A, 1)));
    rt.run_ready(4, &host)?;
    assert!(matches!(reply(&mut rt.outbox, next, 4), Err(Error::Denied)));
    close(rt, 4, &host)?;
    worker.join().unwrap();
    Ok(())
}

fn next_output(app: &runtime::Application) -> Output<ExchangeId> {
    app.outputs.recv_timeout(Duration::from_secs(5)).unwrap()
}

fn app_resume_session(tenant: TenantId, account: u8) -> Exchange {
    Exchange::ResumeSession(Credential(vec![tenant[0], account]))
}

fn app_request(
    app: &runtime::Application,
    connection: ConnectionId,
    exchange: u64,
    request: Exchange,
) -> Result<Reply> {
    let id = ExchangeId(exchange);
    app.open(connection, id, request)?;
    typed_reply(&mut VecDeque::from([next_output(app)]), connection, id)
}

#[test]
fn four_applications_share_two_engine_threads_and_one_appender() -> Result<()> {
    let ids = (1..=10).map(|n| [n; 32]).collect::<Vec<_>>();
    let (_dir, log, mut configs, worker) = tenants("threads", &ids)?;
    let other = configs.split_off(5);
    let mut runtime = Runtime::start(
        log,
        4.try_into().unwrap(),
        vec![configs, other],
        4.try_into().unwrap(),
        TestHost::default,
    )?;
    assert_eq!(
        runtime.application(0).connect([0; 32]).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    let mut connections = Vec::new();
    for (i, &tenant) in ids.iter().enumerate() {
        let app = runtime.application(i % 4);
        let connection = app.connect(tenant)?;
        assert!(matches!(
            app_request(app, connection, 1, app_resume_session(tenant, 1))?,
            Reply::Authenticated(SESSION)
        ));
        connections.push(connection);
    }
    let app = runtime.application(1);
    let watcher = app.connect(A)?;
    app_request(app, watcher, 1, app_resume_session(A, 1))?;
    assert!(matches!(
        app_request(
            app,
            watcher,
            41,
            Exchange::Subscribe {
                series: Some(engine::series::SPACE)
            }
        )?,
        Reply::Subscribed(Some(1))
    ));
    let app = runtime.application(2);
    let other = app.connect(A)?;
    app_request(app, other, 1, app_resume_session(A, 1))?;
    app_request(
        app,
        other,
        41,
        Exchange::Subscribe {
            series: Some(engine::series::USER),
        },
    )?;

    for &connection in &connections {
        runtime.application(connection.application).open(
            connection,
            ExchangeId(17),
            Exchange::Write(create_space("web")),
        )?;
    }
    let mut seen = std::collections::HashSet::new();
    for i in 0..4 {
        let app = runtime.application(i);
        for _ in 0..connections.iter().filter(|c| c.application == i).count() + usize::from(i == 1)
        {
            match next_output(app) {
                Output::Send {
                    connection,
                    message:
                        Message::Reply {
                            id: ExchangeId(17),
                            result: Ok(Reply::Written { seq: 2, .. }),
                        },
                } => {
                    assert!(seen.insert(connection));
                }
                Output::Send {
                    connection,
                    message:
                        Message::Committed {
                            id: ExchangeId(41),
                            seq: 2,
                        },
                } => assert_eq!(connection, watcher),
                unexpected => panic!("unexpected output {unexpected:?}"),
            }
        }
    }
    assert_eq!(seen.len(), connections.len());
    let app = runtime.application(2);
    assert!(matches!(
        app_request(app, other, 43, Exchange::Head)?,
        Reply::Head(Some(2))
    ));
    app.disconnect(other)?;
    runtime.application(1).disconnect(watcher)?;
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn shutdown_syncs_the_submitted_block_and_skips_the_queue() -> Result<()> {
    let (dir, mut rt, host, worker) = setup("shutdown", 1)?;
    connect(&mut rt, &host, ALICE, A)?;
    let mut submitted = create_space("first");
    submitted.changes.extend(create_space("second").changes);
    rt.receive(request(A, ALICE, 1, Request::Write(submitted)));
    rt.receive(request(A, ALICE, 2, create("queued")));
    rt.run_ready(2, &host)?;
    rt.shutdown()?;
    worker.join().unwrap();
    let engine = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    assert_eq!(engine.head().unwrap().block_seq.0, 2);
    assert!(engine.latest::<Space>(1)?.is_some());
    assert!(engine.latest::<Space>(2)?.is_some());
    assert!(engine.latest::<Space>(3)?.is_none());
    Ok(())
}

#[test]
fn internal_query_does_not_submit_a_block_or_bypass_session_permissions() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("internal", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    let query = Request::Query(Query::GithubCheckTokenUsage);
    assert_eq!(query.operation_id(), 0x0004_0001);
    assert_eq!(create("web").operation_id(), submission::ENTITY_WRITES);
    rt.receive(request(A, ALICE, 1, query));
    rt.receive(request(A, ALICE, 2, Request::Query(Query::Head)));
    rt.run_ready(1, &host)?;
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 1),
        Err(Error::Denied)
    ));
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 2)?,
        Reply::Head(Some(1))
    ));
    assert!(close(rt, 2, &host)?.is_empty());
    worker.join().unwrap();
    Ok(())
}

#[test]
fn an_idle_engine_wakes_for_expiry_and_routes_a_close() -> Result<()> {
    let (_dir, log, configs, worker) = tenants("timer", &[A])?;
    let time = Arc::new(AtomicI64::new(1));
    let mut runtime = Runtime::start(
        log,
        1.try_into().unwrap(),
        vec![configs],
        4.try_into().unwrap(),
        || TestHost {
            time: time.clone(),
            ..TestHost::default()
        },
    )?;
    let app = runtime.application(0);
    let connection = app.connect(A)?;
    assert!(matches!(
        app_request(app, connection, 1, app_resume_session(A, 1))?,
        Reply::Authenticated(SESSION)
    ));
    time.store(100, Ordering::Relaxed);
    assert!(matches!(next_output(app), Output::Close { connection: id } if id == connection));
    app.disconnect(connection)?;
    let next = app.connect(A)?;
    assert_ne!(next, connection);
    assert!(matches!(
        app_request(app, next, 1, app_resume_session(A, 2))?,
        Reply::Authenticated(_)
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn deterministic_drain_rechecks_expiry_after_waiting_for_a_commit() -> Result<()> {
    let (_dir, mut rt, mut host, worker) = setup("expiry-at-shutdown", 4)?;
    connect(&mut rt, &host, ALICE, A)?;
    rt.receive(request(A, ALICE, 1, create("web")));
    rt.run_ready(98, &host)?;
    // Idle at 99, then the session reaches expiry during the wait for sync.
    host.tick = 1;
    let mut remaining = close(rt, 99, &host)?;
    worker.join().unwrap();
    assert!(matches!(
        remaining.pop_front(),
        Some(Output::Close { connection: ALICE })
    ));
    assert!(remaining.is_empty());
    Ok(())
}

#[test]
fn engine_routes_independent_registrations_on_the_same_connection() -> Result<()> {
    let (_dir, mut rt, host, worker) = setup("registrations", 8)?;
    connect(&mut rt, &host, ALICE, A)?;
    let spaces = Some(engine::series::SPACE);
    for (id, series) in [(1, None), (2, spaces), (3, spaces)] {
        rt.receive(request(A, ALICE, id, Request::Subscribe { series }));
    }
    rt.receive(request(A, ALICE, 4, create("first")));
    rt.receive(request(
        A,
        ALICE,
        5,
        Request::Unsubscribe {
            subscription: RequestId(2),
        },
    ));
    rt.receive(request(A, ALICE, 6, create("second")));
    rt.receive(request(A, ALICE, 7, Request::Logout));
    let mut out = close(rt, 1, &host)?;
    worker.join().unwrap();
    for id in 1..=3 {
        assert!(matches!(
            reply(&mut out, ALICE, id)?,
            Reply::Subscribed(Some(1))
        ));
    }
    for (write, seq, expected) in [(4, 2, vec![1, 2, 3]), (6, 3, vec![1, 3])] {
        assert!(
            matches!(reply(&mut out, ALICE, write)?, Reply::Written { seq: written, .. } if written == seq)
        );
        let mut received = Vec::new();
        while let Some(Output::Send {
            connection: ALICE,
            message: Message::Committed { id, seq: committed },
        }) = out.front()
        {
            assert_eq!(*committed, seq);
            received.push(id.0);
            out.pop_front();
        }
        received.sort_unstable();
        assert_eq!(received, expected);
        if write == 4 {
            assert!(matches!(
                out.pop_front(),
                Some(Output::Send {
                    connection: ALICE,
                    message: Message::End { id: RequestId(2) }
                })
            ));
            assert!(matches!(reply(&mut out, ALICE, 5)?, Reply::Unsubscribed));
        }
    }
    for expected in [1, 3] {
        assert!(matches!(out.pop_front(), Some(Output::Send {
            connection: ALICE, message: Message::End { id: RequestId(id) }
        }) if id == expected));
    }
    assert!(matches!(reply(&mut out, ALICE, 7)?, Reply::LoggedOut));
    assert!(out.is_empty());
    Ok(())
}

#[test]
fn application_refuses_replacement_and_routes_stream_until_explicit_stop() -> Result<()> {
    let (_dir, log, configs, worker) = tenants("exchanges", &[A])?;
    let mut runtime = Runtime::start(
        log,
        1.try_into().unwrap(),
        vec![configs],
        4.try_into().unwrap(),
        TestHost::default,
    )?;
    let app = runtime.application(0);
    let connection = app.connect(A)?;
    app_request(app, connection, 3, app_resume_session(A, 1))?;
    let subscribe = || Exchange::Subscribe { series: None };
    assert!(matches!(
        app_request(app, connection, 41, subscribe())?,
        Reply::Subscribed(Some(1))
    ));
    assert!(matches!(
        app_request(
            app,
            connection,
            43,
            Exchange::Subscribe {
                series: Some(engine::series::USER)
            }
        ),
        Err(Error::Request("subscription already open"))
    ));
    app_request(app, connection, 45, Exchange::Write(create_space("kept")))?;
    assert!(matches!(next_output(app), Output::Send {
        connection: to, message: Message::Committed { id: ExchangeId(41), seq: 2 },
    } if to == connection));

    app.send(connection, ExchangeId(41), Continuation::Stop)?;
    assert!(matches!(next_output(app), Output::Send {
        connection: to, message: Message::End { id: ExchangeId(41) }
    } if to == connection));
    // The private stop acknowledgement must not reach the client.
    assert!(matches!(
        app_request(app, connection, 41, subscribe())?,
        Reply::Subscribed(Some(2))
    ));
    // Logout can race the client stop. The stream still ends exactly once.
    app.open(connection, ExchangeId(47), Exchange::Logout)?;
    app.send(connection, ExchangeId(41), Continuation::Stop)?;
    assert!(matches!(next_output(app), Output::Send {
        connection: to, message: Message::End { id: ExchangeId(41) }
    } if to == connection));
    assert!(matches!(next_output(app), Output::Send {
        connection: to, message: Message::Reply { id: ExchangeId(47), result: Ok(Reply::LoggedOut) }
    } if to == connection));
    app_request(app, connection, 3, app_resume_session(A, 1))?;
    app_request(app, connection, 49, subscribe())?;
    // Two live invocations cannot share the same routing key.
    app.open(connection, ExchangeId(49), Exchange::Head)?;
    assert!(matches!(next_output(app), Output::Close { connection: to } if to == connection));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn repository_validation_is_authorized_and_shared_across_application_threads() -> Result<()> {
    use runtime::{Services, git};
    let (_dir, log, configs, worker) = tenants("repositories", &[A])?;
    let catalog = Arc::new(git::PublicCatalog::default());
    let mut runtime = Runtime::start_with_services(
        log,
        2.try_into().unwrap(),
        vec![configs],
        4.try_into().unwrap(),
        Arc::new(Services {
            git: catalog.clone(),
            ..Default::default()
        }),
        TestHost::default,
    )?;
    let url = "https://github.com/team/example";
    let check = || {
        Exchange::ValidateRepository(git::Check {
            url: url.into(),
            list_branches: true,
            list_commits: true,
            flake_path: Some("project/flake.nix".into()),
            ..Default::default()
        })
    };
    let app = runtime.application(0);
    let conn = app.connect(A)?;
    assert!(matches!(
        app_request(app, conn, 1, check()),
        Err(Error::Denied)
    ));
    app_request(app, conn, 2, app_resume_session(A, 1))?;
    // Deployment creation needs a live space. Refusal releases the exchange ID.
    assert!(matches!(
        app_request(app, conn, 1, check()),
        Err(Error::Denied)
    ));
    app_request(app, conn, 3, Exchange::Write(create_space("apps")))?;
    let Reply::Repository(missing) = app_request(app, conn, 1, check())? else {
        panic!("expected source findings")
    };
    assert!(!missing.checks[0].ok);

    catalog.publish(
        url.into(),
        git::Snapshot {
            default_branch: "main".into(),
            branches: [(
                "main".into(),
                vec![git::Commit {
                    version: git::Version {
                        id: "a".repeat(40),
                        label: "release".into(),
                        author: "team".into(),
                        time: 10,
                    },
                    flakes: vec!["project/flake.nix".into()],
                }],
            )]
            .into(),
        },
    );
    let other = runtime.application(1);
    let second = other.connect(A)?;
    app_request(other, second, 2, app_resume_session(A, 1))?;
    for (index, tunnel) in [(0, conn), (1, second)] {
        let app = runtime.application(index);
        let Reply::Repository(found) = app_request(app, tunnel, 1, check())? else {
            panic!("expected source findings")
        };
        assert!(found.checks.iter().all(|f| f.ok));
        assert_eq!(found.branches.unwrap(), ["main"]);
        assert_eq!(found.versions.unwrap()[0].label, "release");
        assert!(matches!(
            app_request(app, tunnel, 4, Exchange::Head)?,
            Reply::Head(Some(2))
        ));
    }
    let app = runtime.application(1);
    let denied = app.connect(A)?;
    app_request(app, denied, 2, app_resume_session(A, 2))?;
    assert!(matches!(
        app_request(app, denied, 1, check()),
        Err(Error::Denied)
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

fn single(
    name: &str,
    services: runtime::Services,
) -> Result<(Directory, Runtime, thread::JoinHandle<()>)> {
    let (dir, log, configs, worker) = tenants(name, &[A])?;
    let runtime = Runtime::start_with_services(
        log,
        1.try_into().unwrap(),
        vec![configs],
        8.try_into().unwrap(),
        Arc::new(services),
        || {
            let host = TestHost::default();
            host.vault.unlock(
                runtime::vault::Master::generate(
                    PositiveU32(1),
                    datamodel::entities::core::CustodySuite::Tdh2a,
                )
                .unwrap(),
            );
            host
        },
    )?;
    Ok((dir, runtime, worker))
}

#[test]
fn stalled_discovery_does_not_block_the_inbox_or_shutdown() -> Result<()> {
    use std::sync::{Mutex, mpsc};
    #[derive(Debug)]
    struct Stalled {
        entered: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }
    impl runtime::git::Provider for Stalled {
        fn snapshot(&self, url: &str, _: Option<&[u8]>) -> Option<Arc<runtime::git::Snapshot>> {
            if url.ends_with("/slow") {
                self.entered.send(()).unwrap();
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }
            None
        }
    }
    let (entered, started) = mpsc::channel();
    let (unblock, release) = mpsc::channel();
    let services = runtime::Services {
        git: Arc::new(Stalled {
            entered,
            release: Mutex::new(release),
        }),
        ..Default::default()
    };
    let (_dir, mut runtime, worker) = single("stall", services)?;
    let app = runtime.application(0);
    let c = app.connect(A)?;
    app_request(app, c, 1, app_resume_session(A, 1))?;
    app_request(app, c, 2, Exchange::Write(create_space("apps")))?;
    app_request(app, c, 3, Exchange::Subscribe { series: None })?;
    let lookup = |repo: &str| {
        Exchange::ValidateRepository(runtime::git::Check {
            url: format!("https://github.com/a/{repo}"),
            ..Default::default()
        })
    };
    app.open(c, ExchangeId(4), lookup("slow"))?;
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(
        app_request(app, c, 5, lookup("fast"))?,
        Reply::Repository(_)
    ));
    assert!(matches!(
        app_request(app, c, 6, Exchange::Write(create_space("other")))?,
        Reply::Written { seq: 3, .. }
    ));
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Committed {
                id: ExchangeId(3),
                seq: 3
            },
            ..
        }
    ));
    // Neither joining the application nor joining the log needs a worker result.
    runtime.shutdown()?;
    worker.join().unwrap();
    unblock.send(()).unwrap();
    Ok(())
}

#[test]
fn password_login_publishes_before_binding_and_revocation_survives_restart() -> Result<()> {
    let (dir, mut runtime, worker) = single("password", Default::default())?;
    let app = runtime.application(0);
    let c = app.connect(A)?;
    let password = || Credential(b"fixture password".to_vec());
    let login = |password| Exchange::PasswordLogin {
        username: "alice".into(),
        password,
    };
    assert!(matches!(
        app_request(app, c, 1, Exchange::AuthMethods)?,
        Reply::Methods {
            passkey_required: false,
            passkey_enabled: false,
            ..
        }
    ));
    app_request(app, c, 2, app_resume_session(A, 1))?;
    app_request(
        app,
        c,
        3,
        Exchange::ChangePassword {
            current: None,
            next: password(),
        },
    )?;
    assert!(matches!(
        app_request(
            app,
            c,
            4,
            Exchange::ChangePassword {
                current: None,
                next: password()
            }
        ),
        Err(Error::Denied)
    ));
    app_request(app, c, 5, Exchange::Logout)?;
    assert!(matches!(
        app_request(app, c, 6, login(Credential(b"wrong".to_vec()))),
        Err(Error::Denied)
    ));
    assert!(matches!(
        app_request(app, c, 7, Exchange::Head),
        Err(Error::Denied)
    ));
    let Reply::SignedIn {
        identity,
        credential,
    } = app_request(app, c, 6, login(password()))?
    else {
        panic!()
    };
    assert_eq!(identity.principal_id, 9);
    let Caller::UserSession(id) = identity.caller else {
        panic!()
    };
    assert!(matches!(
        app_request(app, c, 7, Exchange::Head)?,
        Reply::Head(Some(3))
    ));
    app_request(app, c, 8, Exchange::RenameAccount("new-name".into()))?;
    let Reply::Account(info) = app_request(app, c, 9, Exchange::Account)? else {
        panic!()
    };
    assert!(info.has_password);
    assert_eq!(info.name.as_deref(), Some("new-name"));
    app_request(app, c, 10, Exchange::Logout)?;
    let copy = Credential(credential.0.clone());
    assert!(
        matches!(app_request(app,c,11,Exchange::ResumeSession(copy))?,Reply::Authenticated(i) if i==identity)
    );
    app_request(app, c, 12, Exchange::RevokeSession(id))?;
    assert!(matches!(next_output(app),Output::Close{connection} if connection==c));
    runtime.shutdown()?;
    worker.join().unwrap();
    let engine = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    assert_eq!(
        engine
            .latest::<UserSession>(id)?
            .unwrap()
            .value
            .unwrap()
            .redacted
            .token_hash
            .unwrap()
            .0,
        credential.digest()
    );
    assert!(matches!(
        engine.session_identity(identity.caller, 1),
        Err(Error::Denied)
    ));
    Ok(())
}

#[test]
fn assets_and_secrets_use_pinned_authorized_versions() -> Result<()> {
    let (_dir, mut runtime, worker) = enrollment_tests::with_custody("blobs")?;
    let gateway = runtime.gateway();
    let app = runtime.application(0);
    let c = app.connect(A)?;
    app_request(app, c, 1, app_resume_session(A, 1))?;
    app_request(app, c, 2, Exchange::Write(create_space("apps")))?;
    let asset = AssetRef {
        asset_id: 1,
        version: PositiveU32(1),
    };
    upload_bytes(
        &gateway,
        app_request(app, c, 3, Exchange::UploadAsset(9))?,
        b"some data",
    )?;
    let Reply::Stored(stored) =
        typed_reply(&mut VecDeque::from([next_output(app)]), c, ExchangeId(3))?
    else {
        panic!()
    };
    let mut op = create_space("unused");
    op.changes = vec![Mutation::Create(
        Asset::from(LogicalAsset {
            id: 0,
            key: FileName("logo".into()),
            directory_id: None,
            space_id: SpaceNumber(1),
            content_id: stored.content_id,
        })
        .into(),
    )];
    let Reply::Written {
        frame: Some(frame), ..
    } = app_request(app, c, 4, Exchange::Write(op))?
    else {
        panic!()
    };
    let changes = &frame.core.as_ref().unwrap().changes;
    assert!(changes.iter().any(|change|matches!(
        change.leaf.as_ref().map(|leaf|&leaf.value),
        Some(datamodel::wire::CoreStateLeafValue::AssetViewWrapper(v)) if v.value.asset.unredacted.content_id==stored.content_id && v.value.sha256==stored.sha256 && v.value.size_bytes==9
    )));
    assert!(
        download_bytes(
            &gateway,
            app_request(app, c, 5, Exchange::DownloadAsset(asset.clone()))?
        )? == b"some data"
    );
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Reply {
                id: ExchangeId(5),
                result: Ok(Reply::Done)
            },
            ..
        }
    ));
    let Reply::Written {
        frame: Some(frame), ..
    } = app_request(
        app,
        c,
        6,
        protected(app, c, "password", b"secret-test-value")?,
    )?
    else {
        panic!()
    };
    assert!(frame.core.as_ref().unwrap().changes.iter().any(|c|matches!(
        &c.leaf.as_ref().unwrap().value,
        datamodel::wire::CoreStateLeafValue::SecretWrapper(v) if v.value.redacted.sealed.is_none() && v.value.redacted.value.is_none()
    )));
    let r = SecretRef {
        secret_id: 7,
        version: PositiveU32(1),
    };
    assert_eq!(reveal(app, c, r.clone())?, b"secret-test-value");
    assert!(matches!(
        app_request(
            app,
            c,
            8,
            Exchange::CheckCertificate {
                secret: r.clone(),
                hostname: "example.org".into()
            }
        ),
        Err(Error::Unavailable)
    ));
    app_request(app, c, 9, Exchange::Logout)?;
    app_request(app, c, 10, app_resume_session(A, 2))?;
    assert!(matches!(
        app_request(app, c, 11, Exchange::PrepareReveal(r)),
        Err(Error::Denied)
    ));
    assert!(matches!(
        app_request(app, c, 12, Exchange::DownloadAsset(asset)),
        Err(Error::Denied)
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn challenges_belong_to_one_exchange_and_login_occupies_its_slot() -> Result<()> {
    use runtime::{Services, passkey::*};
    let mut services = Services::default();
    let url = Url::parse("https://cluster.example.org").unwrap();
    services.passkeys.insert(
        A,
        Arc::new(
            WebauthnBuilder::new("cluster.example.org", &url)
                .unwrap()
                .build()
                .unwrap(),
        ),
    );
    let (_dir, mut runtime, worker) = single("challenges", services)?;
    let app = runtime.application(0);
    let c = app.connect(A)?;
    let Reply::LoginChallenge(first) = app_request(app, c, 1, Exchange::PasskeyLogin)? else {
        panic!()
    };
    assert!(matches!(
        app_request(app, c, 2, app_resume_session(A, 1)),
        Err(Error::Request("login already in progress"))
    ));
    let wrong_step = serde_json::from_value(serde_json::json!({
        "id":"AQ","rawId":"AQ","type":"public-key",
        "response":{"attestationObject":"AQ","clientDataJSON":"AQ"}
    }))
    .unwrap();
    app.send(
        c,
        ExchangeId(1),
        Continuation::Registration(Box::new(wrong_step)),
    )?;
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Reply {
                id: ExchangeId(1),
                result: Err(Error::Request(_))
            },
            ..
        }
    ));
    let Reply::LoginChallenge(second) = app_request(app, c, 1, Exchange::PasskeyLogin)? else {
        panic!()
    };
    assert_ne!(first.public_key.challenge, second.public_key.challenge);
    app.disconnect(c)?;
    let c = app.connect(A)?;
    app_request(app, c, 1, app_resume_session(A, 1))?;
    let Reply::RegistrationChallenge(options) = app_request(app, c, 2, Exchange::PasskeyRegister)?
    else {
        panic!()
    };
    assert_eq!(options.public_key.user.id.as_slice(), &[9; 16]);
    assert!(
        options
            .public_key
            .authenticator_selection
            .unwrap()
            .require_resident_key
    );
    app.open(c, ExchangeId(3), Exchange::Logout)?;
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Reply {
                id: ExchangeId(2),
                result: Err(Error::Denied)
            },
            ..
        }
    ));
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::Reply {
                id: ExchangeId(3),
                result: Ok(Reply::LoggedOut)
            },
            ..
        }
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn invite_and_recovery_are_single_use_and_do_not_sign_in_the_recipient() -> Result<()> {
    use runtime::access::{Invitation, NewCredentials};
    let (_dir, mut runtime, worker) = single("links", Default::default())?;
    let app = runtime.application(0);
    let admin = app.connect(A)?;
    let peer = app.connect(A)?;
    let bob = app.connect(A)?;
    app_request(app, admin, 1, app_resume_session(A, 1))?;
    app_request(app, bob, 1, app_resume_session(A, 2))?;
    let invite = || {
        Exchange::CreateInvite(Invitation {
            label: Some(Label("dev".into())),
            max_uses: 1,
            expires_in_days: None,
            grants: vec![],
        })
    };
    assert!(matches!(
        app_request(app, bob, 2, invite()),
        Err(Error::Denied)
    ));
    let Reply::CreatedLink { token, .. } = app_request(app, admin, 2, invite())? else {
        panic!()
    };
    let credentials = || NewCredentials {
        password: Some(Credential(b"new password".to_vec())),
        register_passkey: false,
    };
    let accept = || Exchange::AcceptInvite {
        link: Credential(token.0.clone()),
        name: "new".into(),
        credentials: credentials(),
    };
    assert!(matches!(
        app_request(app, peer, 1, accept())?,
        Reply::PendingApproval(_)
    ));
    assert!(matches!(
        app_request(app, peer, 1, accept()),
        Err(Error::Denied)
    ));
    assert!(matches!(
        app_request(app, peer, 1, Exchange::Head),
        Err(Error::Denied)
    ));
    let Reply::CreatedLink { token, .. } =
        app_request(app, admin, 2, Exchange::CreateRecovery(10))?
    else {
        panic!()
    };
    assert!(
        matches!(app_request(app,peer,2,Exchange::LinkInfo(Credential(token.0.clone())))?,Reply::LinkInfo(Some(name)) if name=="bob")
    );
    assert!(matches!(
        app_request(
            app,
            peer,
            2,
            Exchange::RedeemRecovery {
                link: token,
                credentials: credentials()
            }
        )?,
        Reply::PendingApproval(10)
    ));
    assert!(matches!(next_output(app),Output::Close{connection} if connection==bob));
    assert!(matches!(
        app_request(app, peer, 2, app_resume_session(A, 2)),
        Err(Error::Denied)
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn agent_delegation_can_resume_and_self_revoke() -> Result<()> {
    let (_dir, mut runtime, worker) = single("agent", Default::default())?;
    let app = runtime.application(0);
    let human = app.connect(A)?;
    let agent = app.connect(A)?;
    app_request(app, human, 1, app_resume_session(A, 1))?;
    let Reply::Agent(token) = app_request(app, human, 2, Exchange::CreateAgentSession)? else {
        panic!()
    };
    assert!(
        matches!(app_request(app,agent,1,Exchange::ResumeSession(token.credential))?,Reply::Authenticated(identity) if identity.caller==Caller::AgentSession(token.session_id))
    );
    assert!(matches!(
        app_request(app, agent, 2, Exchange::CreateAgentSession),
        Err(Error::Denied)
    ));
    for (connection, shown) in [(human, true), (agent, false)] {
        let Reply::State(snapshot) = app_request(app, connection, 4, Exchange::StateSnapshot)?
        else {
            panic!()
        };
        let changes = &snapshot
            .block
            .as_ref()
            .unwrap()
            .core
            .as_ref()
            .unwrap()
            .changes;
        assert_eq!(changes.iter().any(|c| c.path.first() == Some(&4)), shown);
    }
    app_request(
        app,
        agent,
        3,
        Exchange::RevokeAgentSession(token.session_id),
    )?;
    assert!(matches!(next_output(app),Output::Close{connection} if connection==agent));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn register_sign_in_and_reject_a_replayed_passkey_assertion() -> Result<()> {
    use base64ct::{Base64UrlUnpadded as B64, Encoding};
    use openssl::{
        bn::BigNumContext,
        ec::{EcGroup, EcKey, PointConversionForm},
        hash::MessageDigest,
        nid::Nid,
        pkey::PKey,
        sha::sha256,
        sign::Signer,
    };
    use runtime::{Services, passkey::*};
    use serde_json::json;
    const HOST: &str = "cluster.example.org";
    const ORIGIN: &str = "https://cluster.example.org";
    let mut services = Services::default();
    services.passkeys.insert(
        A,
        Arc::new(
            WebauthnBuilder::new(HOST, &Url::parse(ORIGIN).unwrap())
                .unwrap()
                .build()
                .unwrap(),
        ),
    );
    let (_dir, mut runtime, worker) = single("webauthn", services)?;
    let app = runtime.application(0);
    let c = app.connect(A)?;
    app_request(app, c, 1, app_resume_session(A, 1))?;
    let Reply::RegistrationChallenge(options) = app_request(app, c, 2, Exchange::PasskeyRegister)?
    else {
        panic!()
    };
    let client_data = |kind: &str, challenge: &[u8]| {
        json!({"type":kind,"challenge":B64::encode_string(challenge),"origin":ORIGIN,"crossOrigin":false}).to_string()
    };
    let register = client_data("webauthn.create", &options.public_key.challenge);
    let id = [17; 32];
    let raw = B64::encode_string(&id);
    // Local test authenticator with a fresh ES256 key and "none" attestation.
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    let key = EcKey::generate(&group).unwrap();
    let point = key
        .public_key()
        .to_bytes(
            &group,
            PointConversionForm::UNCOMPRESSED,
            &mut BigNumContext::new().unwrap(),
        )
        .unwrap();
    let mut auth = sha256(HOST.as_bytes()).to_vec();
    auth.extend([0x45, 0, 0, 0, 0]);
    auth.extend([0; 16]);
    auth.extend([0, 32]);
    auth.extend(id);
    // CBOR COSE EC2 key with the two uncompressed coordinates.
    auth.extend([0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32]);
    auth.extend(&point[1..33]);
    auth.extend([0x22, 0x58, 32]);
    auth.extend(&point[33..]);
    let mut attestation = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58".to_vec();
    attestation.push(auth.len().try_into().unwrap());
    attestation.extend(auth);
    let proof=serde_json::from_value(json!({"id":raw,"rawId":raw,"type":"public-key","response":{"attestationObject":B64::encode_string(&attestation),"clientDataJSON":B64::encode_string(register.as_bytes())}})).unwrap();
    app.send(
        c,
        ExchangeId(2),
        Continuation::Registration(Box::new(proof)),
    )?;
    let Reply::Account(account) =
        typed_reply(&mut VecDeque::from([next_output(app)]), c, ExchangeId(2))?
    else {
        panic!()
    };
    assert_eq!(account.passkeys[0].id, id);
    app_request(app, c, 3, Exchange::Logout)?;
    let Reply::LoginChallenge(options) = app_request(app, c, 4, Exchange::PasskeyLogin)? else {
        panic!()
    };
    let login = client_data("webauthn.get", &options.public_key.challenge);
    let mut auth = sha256(HOST.as_bytes()).to_vec();
    auth.extend([5, 0, 0, 0, 1]);
    let key = PKey::from_ec_key(key).unwrap();
    let mut signer = Signer::new(MessageDigest::sha256(), &key).unwrap();
    signer.update(&auth).unwrap();
    signer.update(&sha256(login.as_bytes())).unwrap();
    let signature = signer.sign_to_vec().unwrap();
    let assertion = || {
        Continuation::Assertion(Box::new(serde_json::from_value(json!({"id":raw,"rawId":raw,"type":"public-key","response":{"authenticatorData":B64::encode_string(&auth),"signature":B64::encode_string(&signature),"userHandle":B64::encode_string(&[9;16]),"clientDataJSON":B64::encode_string(login.as_bytes())}})).unwrap()))
    };
    app.send(c, ExchangeId(4), assertion())?;
    assert!(
        matches!(typed_reply(&mut VecDeque::from([next_output(app)]),c,ExchangeId(4))?,Reply::SignedIn{identity,..} if identity.principal_id==9)
    );
    assert!(matches!(
        app_request(app, c, 5, Exchange::DeletePasskey(id.to_vec())),
        Err(Error::Denied)
    ));
    app_request(app, c, 6, Exchange::Logout)?;
    app_request(app, c, 4, Exchange::PasskeyLogin)?;
    app.send(c, ExchangeId(4), assertion())?;
    assert!(matches!(
        typed_reply(&mut VecDeque::from([next_output(app)]), c, ExchangeId(4)),
        Err(Error::Denied)
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn root_authority_is_rechecked_after_verification_and_rotation() -> Result<()> {
    let (_dir, mut runtime, worker) = single("root", Default::default())?;
    let app = runtime.application(0);
    let admin = app.connect(A)?;
    let peer = app.connect(A)?;
    app_request(app, admin, 1, app_resume_session(A, 1))?;
    let Reply::RootKey(code) = app_request(app, admin, 2, Exchange::RotateRootKey)? else {
        panic!()
    };
    let copy = || Credential(code.0.clone());
    assert!(
        matches!(app_request(app,peer,1,Exchange::RootAdmins(copy()))?,Reply::RootAdmins(rows) if rows.len()==1)
    );
    assert!(matches!(
        app_request(app, peer, 2, Exchange::UnlockSecrets(copy()))?,
        Reply::Unlocked {
            rotation_due: false
        }
    ));
    let Reply::SignedIn { identity, .. } = app_request(
        app,
        peer,
        3,
        Exchange::CreateRootAdmin {
            proof: copy(),
            name: "newadmin".into(),
            password: None,
        },
    )?
    else {
        panic!()
    };
    assert!(
        matches!(app_request(app,peer,4,Exchange::Account)?,Reply::Account(a) if a.cluster_admin)
    );
    app_request(app, peer, 5, Exchange::Logout)?;
    let Reply::SignedIn {
        identity: recovered,
        ..
    } = app_request(
        app,
        peer,
        3,
        Exchange::RecoverRootAdmin {
            proof: copy(),
            user: identity.principal_id,
            password: None,
        },
    )?
    else {
        panic!()
    };
    assert_ne!(identity.caller, recovered.caller);
    app_request(app, admin, 6, Exchange::RotateRootKey)?;
    assert!(matches!(
        app_request(app, peer, 7, Exchange::RootAdmins(code)),
        Err(Error::Denied)
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn durable_assets_are_scoped_and_verified_before_delivery() -> Result<()> {
    use runtime::assets::{self, Store};
    let dir =
        Directory(std::env::temp_dir().join(format!("runtime-{}-content", std::process::id())));
    io_runtime().block_on(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let storage = assets::Storage::new(
            Arc::new(assets::Directory(dir.0.clone())),
            1.try_into().unwrap(),
        )?;
        let mut file = assets::temporary_file().await?;
        file.write_all(&[10, 11]).await?;
        file.flush().await?;
        let stored = storage.store_file(A, file, [1; 32], None, true).await?;
        let reopened = Arc::new(assets::Directory(dir.0.clone()));
        let mut bytes = Vec::new();
        reopened
            .reader(A, &stored.storage_key)
            .await?
            .read_to_end(&mut bytes)
            .await?;
        assert_eq!(bytes, [10, 11]);
        assert!(reopened.reader(B, &stored.storage_key).await.is_err());
        assert!(reopened.reader(A, "../invalid").await.is_err());
        let content = AssetContent::from(LogicalAssetContent {
            id: 1,
            storage_key: NonEmptyString(stored.storage_key),
            sha256: [1; 32],
            size_bytes: stored.size_bytes,
            archive: None,
            state: AssetContentState::Attached(Attached {}),
        });
        let storage = assets::Storage::new(reopened, 1.try_into().unwrap())?;
        assert!(storage.verified_file(A, &content, None).await.is_err());
        Ok(())
    })
}

#[test]
fn pending_agent_approval_and_one_time_pickup() -> Result<()> {
    use base64ct::{Base64UrlUnpadded, Encoding};
    let (_dir, mut runtime, worker) = single("pickup", Default::default())?;
    let app = runtime.application(0);
    let human = app.connect(A)?;
    let peer = app.connect(A)?;
    app_request(app, human, 1, app_resume_session(A, 1))?;
    let key = "a".repeat(43);
    let invite = AgentSessionInvite::from(LogicalAgentSessionInvite {
        id: 0,
        label: Some(Label("ci".into())),
        max_uses: Some(PositiveU32(1)),
        uses: 0,
        expires_at: 50_000,
        revoked_at: None,
        user_id: 9,
        link_key: key.clone(),
    });
    app_request(
        app,
        human,
        2,
        Exchange::Write(Operation {
            header: user_header(submission::ENTITY_WRITES),
            changes: vec![Mutation::Create(invite.into())],
            signature: None,
        }),
    )?;
    let Reply::AgentRequest {
        pickup_secret,
        approval_code,
        ..
    } = app_request(
        app,
        peer,
        3,
        Exchange::RequestAgentSession(
            Credential(format!("ai_1.{key}").into_bytes()),
            Some([7; 32]),
        ),
    )?
    else {
        panic!()
    };
    let collect = || Exchange::CollectAgentSession(Credential(pickup_secret.0.clone()), None);
    assert!(matches!(
        app_request(app, peer, 4, collect())?,
        Reply::AgentPickup {
            status: AgentSessionStatus::Pending,
            issued: None,
            ..
        }
    ));
    let approval = AgentSession::from(LogicalAgentSession {
        requested_signing_key: None,
        id: 1,
        session_id: NonEmptyString(Base64UrlUnpadded::encode_string(&pickup_secret.digest())),
        user_id: 9,
        status: AgentSessionStatus::Approved,
        approved_at: Some(1),
        requesting_address: String::new(),
        approval_code: Some(NonEmptyString(approval_code)),
        token: None,
        invite: Some(1),
    });
    app_request(
        app,
        human,
        3,
        Exchange::Write(Operation {
            header: user_header(submission::VIEWED_UPDATES),
            changes: vec![Mutation::Update {
                entity: approval.into(),
                version: 2,
            }],
            signature: None,
        }),
    )?;
    let Reply::AgentPickup {
        issued: Some(token),
        ..
    } = app_request(app, peer, 4, collect())?
    else {
        panic!()
    };
    assert!(matches!(
        app_request(app, peer, 4, collect()),
        Err(Error::Denied)
    ));
    assert!(
        matches!(app_request(app,peer,5,Exchange::ResumeSession(token.credential))?,Reply::Authenticated(s) if s.principal_id==9)
    );
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn logout_discards_the_old_worker_result_even_after_exchange_id_reuse() -> Result<()> {
    use std::sync::{Mutex, mpsc};
    #[derive(Debug)]
    struct Gate {
        entered: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }
    impl runtime::git::Provider for Gate {
        fn snapshot(&self, url: &str, _: Option<&[u8]>) -> Option<Arc<runtime::git::Snapshot>> {
            if url.ends_with("old") {
                self.entered.send(()).unwrap();
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
                return Some(Arc::new(runtime::git::Snapshot {
                    default_branch: "old".into(),
                    branches: Default::default(),
                }));
            }
            None
        }
    }
    let (entered, started) = mpsc::channel();
    let (send, release) = mpsc::channel();
    let services = runtime::Services {
        git: Arc::new(Gate {
            entered,
            release: Mutex::new(release),
        }),
        ..Default::default()
    };
    let (_dir, mut runtime, worker) = single("logout-worker", services)?;
    let app = runtime.application(0);
    let c = app.connect(A)?;
    app_request(app, c, 1, app_resume_session(A, 1))?;
    app_request(app, c, 2, Exchange::Write(create_space("apps")))?;
    let lookup = |name: &str| {
        Exchange::ValidateRepository(runtime::git::Check {
            url: format!("https://github.com/org/{name}"),
            ..Default::default()
        })
    };
    app.open(c, ExchangeId(3), lookup("old"))?;
    started.recv_timeout(Duration::from_secs(3)).unwrap();
    app.open(c, ExchangeId(4), Exchange::Logout)?;
    let mut outputs = VecDeque::from([next_output(app), next_output(app)]);
    assert!(matches!(
        typed_reply(&mut outputs, c, ExchangeId(3)),
        Err(Error::Denied)
    ));
    assert!(matches!(
        typed_reply(&mut outputs, c, ExchangeId(4))?,
        Reply::LoggedOut
    ));
    app_request(app, c, 1, app_resume_session(A, 1))?;
    app.open(c, ExchangeId(3), lookup("new"))?;
    send.send(()).unwrap();
    // Regardless of completion order the reused ID belongs to the new request.
    let Reply::Repository(f) =
        typed_reply(&mut VecDeque::from([next_output(app)]), c, ExchangeId(3))?
    else {
        panic!()
    };
    assert!(!f.checks[0].ok);
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn asset_move_preserves_the_registered_content() -> Result<()> {
    let services = runtime::Services::default();
    let (_dir, mut runtime, worker) = single("move-asset", services)?;
    let gateway = runtime.gateway();
    let app = runtime.application(0);
    let c = app.connect(A)?;
    app_request(app, c, 1, app_resume_session(A, 1))?;
    app_request(app, c, 2, Exchange::Write(create_space("apps")))?;
    app_request(app, c, 3, Exchange::Write(create_space("shared")))?;
    upload_bytes(
        &gateway,
        app_request(app, c, 8, Exchange::UploadAsset(4))?,
        b"logo",
    )?;
    let Reply::Stored(stored) =
        typed_reply(&mut VecDeque::from([next_output(app)]), c, ExchangeId(8))?
    else {
        panic!()
    };
    let asset = |space| {
        Asset::from(LogicalAsset {
            id: 0,
            key: FileName("logo".into()),
            directory_id: None,
            space_id: SpaceNumber(space),
            content_id: stored.content_id,
        })
    };
    app_request(
        app,
        c,
        4,
        Exchange::Write(Operation {
            header: user_header(submission::ENTITY_WRITES),
            changes: vec![Mutation::Create(asset(1).into())],
            signature: None,
        }),
    )?;
    let proposal = || {
        Exchange::Write(Operation {
            header: user_header(submission::ASSET_MOVE),
            changes: vec![
                Mutation::Clone {
                    source_id: 1,
                    entity: asset(2).into(),
                },
                Mutation::Delete {
                    entity_type: engine::EntityType::Asset,
                    id: 1,
                    version: 2,
                },
            ],
            signature: None,
        })
    };
    let Reply::Written { mutations, .. } = app_request(app, c, 6, proposal())? else {
        panic!()
    };
    assert_eq!(mutations[0].entity_id, 2);
    let r = AssetRef {
        asset_id: 2,
        version: PositiveU32(1),
    };
    assert!(
        download_bytes(
            &gateway,
            app_request(app, c, 7, Exchange::DownloadAsset(r))?
        )? == b"logo"
    );
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn secret_move_reseals_the_existing_value_for_the_new_id() -> Result<()> {
    let (_dir, mut runtime, worker) = enrollment_tests::with_custody("move-secret")?;
    let app = runtime.application(0);
    let c = app.connect(A)?;
    app_request(app, c, 1, app_resume_session(A, 1))?;
    app_request(app, c, 2, Exchange::Write(create_space("apps")))?;
    app_request(app, c, 3, Exchange::Write(create_space("shared")))?;
    app_request(app, c, 4, protected(app, c, "password", b"moved value")?)?;
    let pin = |secret_id| SecretRef {
        secret_id,
        version: PositiveU32(1),
    };
    let original = reveal(app, c, pin(7))?;
    let Reply::CustodialKey(public) = app_request(app, c, 5, Exchange::CustodialKey(2))? else {
        panic!()
    };
    let proposal = |value| {
        let op = Operation {
            header: user_header(submission::SECRET_MOVE),
            changes: vec![
                Mutation::Clone {
                    source_id: 7,
                    entity: Secret::from(LogicalSecret {
                        id: 0,
                        space_id: Some(SpaceNumber(2)),
                        key: FileName("password".into()),
                        directory_id: None,
                        sealed: None,
                        value,
                    })
                    .into(),
                },
                Mutation::Delete {
                    entity_type: engine::EntityType::Secret,
                    id: 7,
                    version: 2,
                },
            ],
            signature: None,
        };
        let parts =
            custody::encrypt(public.clone(), op.custody_origin().unwrap(), &original).unwrap();
        Exchange::Protected(op, Box::new(parts))
    };
    assert!(matches!(
        app_request(app, c, 6, proposal(Some(NonEmptyBytes(vec![1])))),
        Err(Error::Rule(engine::Rule::MoveMutationsDiffer))
    ));
    let Reply::Written { mutations, .. } = app_request(app, c, 7, proposal(None))? else {
        panic!()
    };
    assert_eq!(mutations[0].entity_id, 8);
    assert_eq!(original, reveal(app, c, pin(8))?);
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn viewer_scope_gains_and_loses_unchanged_paths_at_commit() -> Result<()> {
    use datamodel::wire::CoreStateLeafValue as Leaf;
    let (_dir, mut runtime, worker) = single("viewer-scope", Default::default())?;
    let app = runtime.application(0);
    let alice = app.connect(A)?;
    let bob = app.connect(A)?;
    assert!(matches!(
        app_request(app, bob, 1, Exchange::StateSnapshot),
        Err(Error::Denied)
    ));
    app_request(app, alice, 2, app_resume_session(A, 1))?;
    app_request(app, bob, 2, app_resume_session(A, 2))?;
    let Reply::Written {
        frame: Some(frame), ..
    } = app_request(app, alice, 3, Exchange::Write(create_space("private")))?
    else {
        panic!()
    };
    assert_eq!(frame.core.as_ref().unwrap().changes[0].path, [2, 1, 1]);
    assert!(frame.reported.is_none());

    app.open(bob, ExchangeId(4), Exchange::SubscribeState)?;
    assert!(
        matches!(next_output(app),Output::Send{connection,message:Message::Sidecars{id:ExchangeId(4),state}} if connection==bob && state.block.is_none() && state.node_access.is_some())
    );
    let Reply::Following(initial) =
        typed_reply(&mut VecDeque::from([next_output(app)]), bob, ExchangeId(4))?
    else {
        panic!()
    };
    assert_eq!(initial.log_size_bytes, 0);
    assert!(initial.reported.as_ref().unwrap().changes.is_empty());
    let changes = &initial.core.as_ref().unwrap().changes;
    assert!(
        !changes
            .iter()
            .any(|c| matches!(c.path.as_slice(), [2, ..] | [6, ..] | [4, 9, ..]))
    );
    assert!(changes.iter().any(|c| matches!(&c.leaf.as_ref().unwrap().value,Leaf::UserSessionWrapper(s) if s.value.redacted.token_hash.is_none())));
    assert!(changes.iter().any(|c| matches!(&c.leaf.as_ref().unwrap().value,Leaf::UserWrapper(u) if u.value.redacted.web_authn_id.is_empty())));
    assert!(matches!(
        app_request(app, bob, 5, Exchange::Subscribe { series: None }),
        Err(Error::Request("subscription already open"))
    ));
    // An invisible write must produce no output on Bob's stream. A subsequent
    // request on the same inbox provides the ordering barrier.
    app_request(app, alice, 8, Exchange::Write(create_space("also-private")))?;
    let Reply::State(admin) = app_request(app, alice, 9, Exchange::StateSnapshot)? else {
        panic!()
    };
    assert!(admin.block.as_ref().unwrap().log_size_bytes > 0);
    let engine::Entity::AuthzGrant(mut grant) = initial_access().pop().unwrap() else {
        panic!()
    };
    grant.users = AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: vec![9, 10] });
    for (version, visible) in [(2, true), (3, false)] {
        if !visible {
            grant.users = AuthzGrantUsers::AuthzExactUsers(AuthzExactUsers { users: vec![9] });
        }
        let mut op = create_space("unused");
        op.changes = vec![Mutation::Update {
            entity: (*grant).clone().into(),
            version,
        }];
        app_request(app, alice, 6, Exchange::Write(op))?;
        let Output::Send {
            connection,
            message:
                Message::Update {
                    id: ExchangeId(4),
                    state,
                },
        } = next_output(app)
        else {
            panic!()
        };
        assert_eq!(connection, bob);
        let changes = &state.block.as_ref().unwrap().core.as_ref().unwrap().changes;
        let space = changes.iter().find(|c| c.path == [2, 1, 1]).unwrap();
        assert_eq!(space.removed, !visible);
        assert_eq!(space.leaf.is_some(), visible);
        let Reply::State(snapshot) = app_request(app, bob, 7, Exchange::StateSnapshot)? else {
            panic!()
        };
        assert_eq!(snapshot.block_seq, state.block_seq);
        assert_eq!(state.block.as_ref().unwrap().log_size_bytes > 0, visible);
        assert_eq!(
            snapshot
                .block
                .as_ref()
                .unwrap()
                .core
                .as_ref()
                .unwrap()
                .changes
                .iter()
                .any(|c| c.path == [2, 1, 1]),
            visible
        );
    }
    app.send(bob, ExchangeId(4), Continuation::Stop)?;
    assert!(matches!(
        next_output(app),
        Output::Send {
            message: Message::End { id: ExchangeId(4) },
            ..
        }
    ));
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn deployment_reads_and_reset_receipts_use_the_bound_tunnel() -> Result<()> {
    use datamodel::{operation_id::client, wire::CoreStateLeafValue};
    use runtime::DeletedFilter;
    let (_dir, mut runtime, worker) = single("deployment-queries", Default::default())?;
    let app = runtime.application(0);
    let c = app.connect(A)?;
    let deleted = || Exchange::RecentlyDeleted(DeletedFilter::default());
    let reset = || Exchange::ResetNixStore(" org/repo ".into());
    assert_eq!(
        Request::DeploymentHistory(2).operation_id(),
        client::DEPLOYMENT_HISTORY
    );
    assert_eq!(
        Request::RecentlyDeleted(DeletedFilter::default()).operation_id(),
        client::RECENTLY_DELETED
    );
    assert_eq!(
        Request::ResetNixStore("repo".into()).operation_id(),
        client::RESET_NIX_STORE
    );
    for request in [Exchange::DeploymentHistory(2), deleted(), reset()] {
        assert!(matches!(
            app_request(app, c, 1, request),
            Err(Error::Denied)
        ));
    }
    app_request(app, c, 2, app_resume_session(A, 1))?;
    assert!(
        matches!(app_request(app, c, 3, deleted())?, Reply::RecentlyDeleted(page) if page.total == 0)
    );
    assert!(matches!(
        app_request(app, c, 4, Exchange::DeploymentHistory(2)),
        Err(Error::Denied)
    ));
    assert!(matches!(
        app_request(app, c, 5, Exchange::Head)?,
        Reply::Head(Some(1))
    ));
    for version in 1..=2 {
        let Reply::Written {
            seq,
            frame: Some(frame),
            mutations,
        } = app_request(app, c, 6, reset())?
        else {
            panic!()
        };
        assert_eq!(seq, u64::from(version) + 1);
        assert_eq!(mutations[0].version, version);
        let change = &frame.core.as_ref().unwrap().changes[0];
        assert_eq!(change.path, [1, 8, 1]);
        assert!(
            matches!(&change.leaf.as_ref().unwrap().value, CoreStateLeafValue::NixStoreGenerationWrapper(w)
            if w.value.repo.0 == "org/repo" && w.metadata.authorship.version.0 == version)
        );
    }
    runtime.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[path = "runtime/enrollment.rs"]
mod enrollment_tests;

#[path = "runtime/client.rs"]
mod client_tests;

fn io_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}
fn upload_bytes(gateway: &runtime::wire::Gateway, reply: Reply, data: &[u8]) -> io::Result<()> {
    let Reply::Transfer(ticket) = reply else {
        panic!()
    };
    io_runtime().block_on(async {
        assert!(
            gateway
                .upload(A, &ticket.token, ticket.size_bytes + 1)
                .await
                .is_err()
        );
        assert!(gateway.download(A, &ticket.token).await.is_err());
        assert!(
            gateway
                .upload(B, &ticket.token, ticket.size_bytes)
                .await
                .is_err()
        );
        let mut upload = gateway.upload(A, &ticket.token, ticket.size_bytes).await?;
        assert!(
            gateway
                .upload(A, &ticket.token, ticket.size_bytes)
                .await
                .is_err()
        );
        for chunk in data.chunks(3) {
            upload.write(chunk).await?;
        }
        upload.finish().await
    })
}
fn download_bytes(gateway: &runtime::wire::Gateway, reply: Reply) -> io::Result<Vec<u8>> {
    let Reply::Transfer(ticket) = reply else {
        panic!()
    };
    io_runtime().block_on(async {
        let mut download = gateway.download(A, &ticket.token).await?;
        let mut data = Vec::new();
        while let Some(bytes) = download.next_chunk().await? {
            data.extend_from_slice(&bytes);
        }
        Ok(data)
    })
}

#[path = "runtime/edge.rs"]
mod edge_tests;

#[path = "runtime/limits.rs"]
mod limits_tests;

#[test]
fn physical_backup_restores_the_published_tenant() -> Result<()> {
    use runtime::backup::{Config, Directory as Destination, prefix};
    let bucket = tempfile::tempdir()?;
    let (dir, log, configs, worker) = tenants("backup-replay", &[A, B])?;
    let physical = log.reader.physical.clone();
    let services = runtime::Services {
        backup: Some(Config::Enabled(Arc::new(Destination(
            bucket.path().to_owned(),
        )))),
        ..Default::default()
    };
    let mut rt = Runtime::start_with_services(
        log,
        1.try_into().unwrap(),
        vec![configs],
        4.try_into().unwrap(),
        Arc::new(services),
        TestHost::default,
    )?;
    let app = rt.application(0);
    let c = app.connect(A)?;
    app_request(app, c, 1, app_resume_session(A, 1))?;
    let Reply::Written { seq, .. } =
        app_request(app, c, 3, Exchange::Write(create_space("backup")))?
    else {
        panic!()
    };
    let mut status = rt.backup.updates.clone();
    let end = physical.durable();
    rt.io_handle().block_on(async {
        tokio::time::timeout(
            Duration::from_secs(10),
            status.wait_for(|s| s.uploaded == end),
        )
        .await
        .unwrap()
        .unwrap();
    });
    rt.shutdown()?;
    worker.join().unwrap();
    let page = PageSize::new(16384).unwrap();
    let original = Engine::open(dir.0.join("1.mat"), page)?;
    let history = bucket.path().join(prefix(physical.id));
    for single in [false, true] {
        let output = dir.0.join(if single { "one" } else { "all" });
        let selection = if single {
            runtime::backup::Selection::Tenant(A)
        } else {
            runtime::backup::Selection::All
        };
        runtime::restore(&history, &output, selection)?;
        let recovered = Engine::open(output.join(format!("{}.mat", hex::encode(A))), page)?;
        assert_eq!(recovered.head(), original.head());
        assert_eq!(recovered.head().unwrap().block_seq.0, seq);
        assert_eq!(
            recovered.latest::<Space>(1)?.unwrap().value.unwrap().name.0,
            "backup"
        );
        recovered.close()?;
        let reader = Log::open(&output, 1 << 20)?.reader();
        assert_eq!(reader.head(&B), u64::from(!single));
        assert_ne!(reader.physical.id, physical.id);
    }
    original.close()?;
    Ok(())
}
