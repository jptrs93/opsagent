use super::*;
use ::client::{ClusterClient, http2, msg, payload as p};
use datamodel::entities::reported::NodeObservedStatus;
use futures_util::{FutureExt, StreamExt};
use runtime::hosting::Listeners;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::Notify,
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{
        ClientConfig, RootCertStore,
        pki_types::{CertificateDer, ServerName, pem::PemObject},
    },
};

const WAIT: Duration = Duration::from_secs(5);

const NAME: &str = "acme.clusters.example";

/// A client of the cluster authority that presents no certificate.
fn anonymous(certificate: &runtime::pki::Certificate) -> Arc<ClientConfig> {
    #[expect(deprecated, reason = "ring is the provider linked into this test")]
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(&certificate.ca_pem).unwrap())
        .unwrap();
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec()];
    Arc::new(config)
}

fn member(certificate: &runtime::pki::Certificate, key: &Credential) -> Arc<ClientConfig> {
    http2::identity(&certificate.ca_pem, &certificate.certificate_pem, &key.0).unwrap()
}

pub(super) async fn dial(
    addr: std::net::SocketAddr,
    name: &str,
    tls: Arc<ClientConfig>,
) -> io::Result<http2::Sender> {
    let socket = TcpStream::connect(addr).await?;
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let stream = TlsConnector::from(tls).connect(name, socket).await?;
    http2::handshake(stream).await.map_err(io::Error::other)
}

async fn refused(addr: std::net::SocketAddr, name: &str, tls: Arc<ClientConfig>) -> bool {
    // TLS 1.3 reports a refused client certificate on the first read.
    let open = async {
        let mut sender = dial(addr, name, tls).await?;
        let (_client, driver) = ClusterClient::pair();
        http2::tunnel(&mut sender, "/tunnel", driver, |_| {})
            .await
            .map(|_| ())
    };
    timeout(WAIT, open).await.unwrap().is_err()
}

#[test]
fn a_worker_reaches_the_primary_over_mutual_tls_and_http2() -> Result<()> {
    let dir = directory("cluster-h2")?;
    let members = Arc::new(edge::cluster::Directory::default());
    let mut host = host_with(
        Master::generate(
            PositiveU32(1),
            datamodel::entities::core::CustodySuite::Tdh2a,
        )
        .unwrap(),
    );
    // The TLS handshake checks certificates against the system clock.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    host.time.store(now, Ordering::Relaxed);
    host.settings = Some(settings(":9443", false, false));
    host.cluster = Some(members.clone());
    let (mut rt, worker) = start(&dir, host, true)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let machine = Secondary::generate().unwrap();
    let guest = app.connect(A)?;
    let mut node = enroll(app, guest, submit(&machine, 1))?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(1);
    node.unredacted.operator.name = Label("worker".into());
    update(app, alice, &node, 2)?;
    let Status::Accepted { certificate, .. } = poll(app, guest, &machine)? else {
        panic!()
    };
    let gateway = rt.gateway();
    let io = rt.io_handle().clone();
    io.block_on(async {
        // One listener serves several tenants by name. The other is that
        // of a self-hosted primary, which a worker may reach by address.
        let shared = Arc::new(edge::names::Names::default());
        shared.set(NAME, A);
        let own = Arc::new(edge::names::Names::default());
        own.set_default(Some(A));
        let mut servers = vec![];
        let mut addresses = vec![];
        for names in [shared, own] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            addresses.push(listener.local_addr().unwrap());
            servers.push(tokio::spawn(edge::cluster::serve(
                listener,
                names,
                members.clone(),
                gateway.clone(),
            )));
        }
        let (addr, direct) = (addresses[0], addresses[1]);

        // The same key under another authority, such as that of another tenant.
        let foreign = runtime::pki::Authority::generate("other", now)
            .unwrap()
            .issue(
                &runtime::pki::NodeKey::from_request(&machine.request).unwrap(),
                now,
            )
            .unwrap();
        let foreign = runtime::pki::Certificate {
            ca_pem: certificate.ca_pem.clone(),
            ..foreign
        };
        assert!(refused(direct, "primary", anonymous(&certificate)).await);
        assert!(refused(addr, NAME, member(&foreign, &machine.key)).await);
        let tls = member(&certificate, &machine.key);
        assert!(refused(addr, "other.clusters.example", tls.clone()).await);

        // The certificate names the primary, not the cluster.
        let mut sender = dial(addr, NAME, tls.clone()).await.unwrap();
        let (client, driver) = ClusterClient::pair();
        let tunnel = http2::tunnel(&mut sender, "/tunnel", driver, |_| {})
            .await
            .unwrap();
        let tunnel = tokio::spawn(tunnel);
        let mut control = client.connect(hello()).unwrap();
        assert!(matches!(
            timeout(WAIT, control.next()).await.unwrap().unwrap(),
            msg::Connect::Welcome(_)
        ));
        assert!(matches!(
            timeout(WAIT, control.next()).await.unwrap().unwrap(),
            msg::Connect::Resets(items) if items.is_empty()
        ));
        let mut through = 0;
        let snapshot = loop {
            match timeout(WAIT, control.next()).await.unwrap().unwrap() {
                msg::Connect::Replay(batch) => {
                    assert_eq!(batch.first, through + 1);
                    through = batch.through;
                }
                msg::Connect::Snapshot(frame) => break frame,
                _ => panic!("expected replay or snapshot"),
            }
        };
        assert_eq!(through, snapshot.block_seq);
        assert!(snapshot.snapshot && !snapshot.entries.is_empty());
        app_request(
            rt.application(0),
            alice,
            3,
            Exchange::Write(create_space("workloads")),
        )
        .unwrap();
        let msg::Connect::Update(next) = timeout(WAIT, control.next()).await.unwrap().unwrap()
        else {
            panic!()
        };
        let next = next.projection;
        assert_eq!(next.block_seq, snapshot.block_seq + 1);
        timeout(
            WAIT,
            client.network_status(p::NetworkProgress {
                applied_seq: next.block_seq,
                persisted_seq: next.block_seq,
                reconciliation_error: None,
            }),
        )
        .await
        .unwrap()
        .unwrap();

        // A count over the limit ends the tunnel before its body arrives.
        let count = (protocol::framing::GUEST_LIMIT as u32 + 1).to_be_bytes();
        let (_hold, rest) = futures_channel::mpsc::channel::<bytes::Bytes>(1);
        let body = futures_util::stream::once(async move { bytes::Bytes::copy_from_slice(&count) })
            .chain(rest)
            .map(|bytes| Ok::<_, io::Error>(hyper::body::Frame::data(bytes)));
        let mut by_address = dial(direct, "127.0.0.1", tls.clone()).await.unwrap();
        let request = hyper::Request::post("https://primary/renewal")
            .body(http_body_util::BodyExt::boxed_unsync(
                http_body_util::StreamBody::new(body),
            ))
            .unwrap();
        let response = by_address.send_request(request).await.unwrap();
        assert_eq!(response.status(), 200);
        let mut oversized = response.into_body();
        let ended = async {
            while let Some(Ok(_)) = http_body_util::BodyExt::frame(&mut oversized).await {}
        };
        timeout(WAIT, ended).await.unwrap();

        let (renewer, driver) = ClusterClient::pair();
        let renewal = http2::tunnel(&mut sender, "/renewal", driver, |_| {})
            .await
            .unwrap();
        let renewal = tokio::spawn(renewal);
        let renewed = timeout(WAIT, renewer.renew_certificate())
            .await
            .unwrap()
            .unwrap();
        assert_ne!(renewed.certificate_pem, certificate.certificate_pem);
        assert_eq!(renewed.ca_pem, certificate.ca_pem);
        assert!(matches!(
            timeout(WAIT, renewer.connect(hello()).unwrap().next())
                .await
                .unwrap(),
            Ok(msg::Connect::Refused(_))
        ));
        renewer.close();
        timeout(WAIT, renewal).await.unwrap().unwrap().unwrap();

        node.unredacted.status = NodeLifecycleStatus::MemberEvicted;
        update(rt.application(0), alice, &node, 3).unwrap();
        assert!(matches!(
            timeout(WAIT, control.next()).await.unwrap().unwrap(),
            msg::Connect::Evicted(_)
        ));
        timeout(WAIT, tunnel).await.unwrap().unwrap().unwrap();
        // A worker that was offline while it was evicted opens a fresh TLS
        // connection. It must still distinguish eviction from access denial.
        let denied = http2::connect(direct, "primary", tls, |_| {})
            .await
            .err()
            .unwrap();
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
        assert!(http2::is_evicted(&denied));
        for server in servers {
            server.abort();
        }
    });
    // Drain the second application inbox and the tenant queue before shutdown.
    admin(rt.application(1), A)?;
    rt.shutdown()?;
    worker.join().unwrap();
    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    // The eviction wrote the last observation. The connection wrote an earlier one.
    let last = e.latest::<NodeObservedStatus>(node.unredacted.id)?.unwrap();
    let mut addresses = vec![];
    for version in 1..=last.metadata.authorship.version.0 {
        let observed = e
            .version::<NodeObservedStatus>(node.unredacted.id, version)?
            .unwrap();
        addresses.push(observed.value.unwrap().redacted.remote_address);
    }
    assert!(addresses.iter().any(|a| a == "127.0.0.1"), "{addresses:?}");
    e.close()?;
    Ok(())
}

#[test]
fn a_certificate_of_a_go_cluster_opens_the_renewal_until_it_is_exchanged() -> Result<()> {
    let dir = directory("cluster-go-certificate")?;
    let members = Arc::new(edge::cluster::Directory::default());
    let mut host = host_with(Master::generate(PositiveU32(1), CustodySuite::Tdh2a).unwrap());
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    host.time.store(now, Ordering::Relaxed);
    host.settings = Some(settings(":9443", false, false));
    host.cluster = Some(members.clone());
    host.seed = Some(go_members);
    let authority = host.authority.clone();
    let (mut rt, worker) = start(&dir, host, true)?;
    let ca = authority.get().unwrap();
    // The test host loads the directory at the first publication.
    let alice = admin(rt.application(0), A)?;
    app_request(
        rt.application(0),
        alice,
        3,
        Exchange::Write(create_space("workloads")),
    )?;
    let machine = Secondary::generate().unwrap();
    let old = runtime::pki::Certificate {
        ca_pem: ca.certificate.clone(),
        certificate_pem: go_certificate(ca, "coflip-prod", &machine.key, false),
        not_after: 0,
    };
    let gateway = rt.gateway();
    let io = rt.io_handle().clone();
    io.block_on(async {
        let names = Arc::new(edge::names::Names::default());
        names.set_default(Some(A));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(edge::cluster::serve(
            listener,
            names,
            members.clone(),
            gateway.clone(),
        ));
        let tls = member(&old, &machine.key);
        assert!(refused(addr, "primary", tls.clone()).await);
        let renew = |tls| timeout(WAIT, http2::renew_certificate(addr, "primary", tls));
        let v = renew(tls.clone()).await.unwrap().unwrap();
        let exchanged = runtime::pki::Certificate {
            ca_pem: v.ca_pem,
            certificate_pem: v.certificate_pem,
            not_after: v.not_after,
        };
        let pin = runtime::pki::fingerprint(&ca.certificate).unwrap();
        assert!(machine.accepts(pin, &exchanged, now));
        assert!(renew(tls.clone()).await.unwrap().is_err());
        assert!(refused(addr, "primary", tls).await);

        let tls = member(&exchanged, &machine.key);
        let (worker, driver) = http2::connect(addr, "primary", tls.clone(), |_| {})
            .await
            .unwrap();
        let tunnel = tokio::spawn(driver);
        let mut control = worker.client.connect(hello()).unwrap();
        assert!(matches!(
            timeout(WAIT, control.next()).await.unwrap().unwrap(),
            msg::Connect::Welcome(_)
        ));
        let again = renew(tls).await.unwrap().unwrap();
        assert_ne!(again.certificate_pem, exchanged.certificate_pem);
        worker.client.close();
        timeout(WAIT, tunnel).await.unwrap().unwrap().unwrap();
        server.abort();
    });
    admin(rt.application(1), A)?;
    rt.shutdown()?;
    worker.join().unwrap();
    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    let node = e.latest::<Node>(2)?.unwrap().value.unwrap();
    assert_eq!(node.unredacted.reported.identifier, machine.identifier);
    e.close()?;
    Ok(())
}

pub(super) fn settings(cluster: &str, require_passkey: bool, backup: bool) -> SystemConfig {
    let flag = |value| BoolSetting {
        value: BoolSettingValue::Bool(value),
    };
    let text = |value: &str| StringSetting {
        value: StringSettingValue::String(value.into()),
    };
    SystemConfig::from(LogicalSystemConfig {
        custody_suite: CustodySuite::Tdh2a,
        id: SingletonId(1),
        network_ula_prefix: [253, 1, 2, 3, 4, 5],
        settings: ClusterSettings {
            retention: RetentionPolicy::forever(),
            repo: RepoSettings { github_token: None },
            assets: ClusterSettingsAssets::HostStore(HostStore {}),
            archive: ClusterSettingsArchive::ArchiveOff(ArchiveOff {}),
            auth: AuthSettings {
                require_passkey: flag(require_passkey),
            },
            host: ClusterSettingsHost::SelfHosted(SelfHosted {
                keep_local_copy: BoolSetting {
                    value: BoolSettingValue::Bool(false),
                },
                public: PublicListener {
                    hostnames: text(""),
                    listen: listen(":8080"),
                    tls: PublicListenerTls::PlainHttp(PlainHttp {}),
                },
                cluster: ClusterListener {
                    listen: listen(cluster),
                },
                backup: if backup {
                    SelfHostedBackup::BackupOn(BackupOn {
                        target: S3Target {
                            access_key_id: text(""),
                            secret_access_key: None,
                            bucket: text(""),
                            path: text(""),
                            region: text(""),
                            endpoint: text(""),
                        },
                        assets_path: text(""),
                        archive_path: text(""),
                    })
                } else {
                    SelfHostedBackup::BackupOff(BackupOff {})
                },
            }),
        },
    })
}

fn change(app: &Application, c: ConnectionId, config: SystemConfig, version: u32) -> Result<()> {
    write(
        app,
        c,
        Mutation::Update {
            entity: config.into(),
            version,
        },
        submission::ENTITY_WRITES,
    )
}

#[test]
fn a_self_hosted_primary_restarts_for_its_listeners_and_a_managed_host_fixes_them() -> Result<()> {
    let dir = directory("host-settings")?;
    let mut host = host_with(
        Master::generate(
            PositiveU32(1),
            datamodel::entities::core::CustodySuite::Tdh2a,
        )
        .unwrap(),
    );
    let managed = host.managed.clone();
    let restart = Arc::new(Notify::new());
    host.listeners = Some(edge::listeners::Watch {
        bound: Some(Listeners {
            public: ":8080".into(),
            tls: PublicListenerTls::PlainHttp(PlainHttp {}),
            cluster: ":9443".into(),
        }),
        changed: restart.clone(),
    });
    host.settings = Some(settings(":9443", true, false));
    let (mut rt, worker) = start(&dir, host, true)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    let pending = || restart.notified().now_or_never().is_some();

    change(app, alice, settings(":9443", false, false), 2)?;
    assert!(!pending());
    change(app, alice, settings(":9444", false, false), 3)?;
    assert!(pending());

    managed.store(true, Ordering::Relaxed);
    for fixed in [
        settings(":9445", false, false),
        settings(":9444", false, true),
    ] {
        assert!(matches!(
            change(app, alice, fixed, 4),
            Err(Error::Law(&engine::law::SYSTEM_CONFIG_HOST_KIND_FIXED))
        ));
    }
    change(app, alice, settings(":9444", true, false), 4)?;
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn only_a_dedicated_log_follows_the_tenants_backup_settings() -> Result<()> {
    use runtime::backup::Config;
    // Leave the bucket's response pending while the engine serves more writes.
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    for ids in [&[A][..], &[A, B][..]] {
        let dir = directory("backup-settings")?;
        let mut host = host_with(
            Master::generate(
                PositiveU32(1),
                datamodel::entities::core::CustodySuite::Tdh2a,
            )
            .unwrap(),
        );
        host.settings = Some(settings(":9443", true, false));
        let (mut rt, worker) = start_for(&dir, host, true, Default::default(), ids)?;
        let target = rt.backup.config.clone();
        let app = rt.application(0);
        let alice = admin(app, A)?;
        app_request(app, alice, 2, Exchange::Write(create_space("backup")))?;
        app_request(
            app,
            alice,
            3,
            Exchange::Write(Operation {
                header: user_header(submission::SECRET_VALUE),
                changes: vec![Mutation::Create(
                    Secret::from(LogicalSecret {
                        id: 0,
                        space_id: None,
                        key: FileName("bucket".into()),
                        directory_id: None,
                        sealed: None,
                        value: Some(NonEmptyBytes(vec![42; 20])),
                    })
                    .into(),
                )],
                signature: None,
            }),
        )?;
        let mut config = settings(":9443", true, true);
        let datamodel::partitions::redacted::ClusterSettingsHost::SelfHosted(h) =
            &mut config.redacted.settings.host
        else {
            unreachable!()
        };
        let SelfHostedBackup::BackupOn(on) = &mut h.backup else {
            unreachable!()
        };
        let b = &mut on.target;
        b.secret_access_key = Some(SecretRef {
            secret_id: 7,
            version: PositiveU32(1),
        });
        b.bucket.value = StringSettingValue::String("history".into());
        b.access_key_id.value = StringSettingValue::String("test".into());
        b.endpoint.value = StringSettingValue::String(format!("http://{}", listener.local_addr()?));
        change(app, alice, config.clone(), 2)?;
        if ids.len() == 1 {
            let Config::Enabled(first) = target.borrow().clone() else {
                panic!("expected tenant backup")
            };
            config.unredacted.settings.auth.require_passkey.value = BoolSettingValue::Bool(false);
            change(app, alice, config, 3)?;
            assert!(
                matches!(&*target.borrow(), Config::Enabled(store) if Arc::ptr_eq(&first, store))
            );
            change(app, alice, settings(":9443", false, false), 4)?;
        }
        assert!(matches!(*target.borrow(), Config::Disabled));
        rt.shutdown()?;
        worker.join().unwrap();
    }
    Ok(())
}
fn listen(value: &str) -> ListenAddress {
    value.parse().unwrap()
}
