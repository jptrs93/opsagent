use super::*;
use runtime::{
    NodeQuery, NodeReply, NodeRequest, Observation, ServerRequest, archive::*, observability::*,
};

fn host() -> TestHost {
    host_with(
        Master::generate(
            PositiveU32(1),
            datamodel::entities::core::CustodySuite::Tdh2a,
        )
        .unwrap(),
    )
}

fn member(app: &mut Application, node: u64) -> Result<ConnectionId> {
    let c = app.connect_member(A, node)?;
    // Barrier on this application's inbox before querying on another thread.
    assert!(matches!(
        app_request(app, c, 1, Exchange::Node(NodeRequest::GithubCredentials)),
        Err(Error::Denied)
    ));
    Ok(c)
}

fn next_query(app: &Application, expected: ConnectionId) -> (ExchangeId, NodeQuery) {
    let ServerRequest::Open {
        connection,
        id,
        query,
    } = app
        .node_requests
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(connection, expected);
    (id, query)
}

fn result(app: &Application, c: ConnectionId, id: u64) -> Result<Reply> {
    typed_reply(&mut VecDeque::from([next_output(app)]), c, ExchangeId(id))
}

#[test]
fn member_queries_route_across_threads_and_retire_on_both_sides() -> Result<()> {
    let dir = directory("member-query")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    let bob = app.connect(A)?;
    app_request(app, bob, 1, app_resume_session(A, 2))?;
    let logs = || {
        Exchange::Observe(Observation::DeploymentLogs(LogQuery {
            scope: WorkloadFilter {
                component: Some(Component::Agent),
                node_id: Some(1),
                ..Default::default()
            },
            ..Default::default()
        }))
    };
    assert!(matches!(
        app_request(app, bob, 2, logs()),
        Err(Error::Denied)
    ));
    assert!(matches!(
        app_request(app, alice, 2, logs()),
        Err(Error::Unavailable)
    ));
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let c = app.connect(A)?;
    let mut n = enroll(app, c, submit(&Secondary::generate().unwrap(), 1))?;
    n.unredacted.status = NodeLifecycleStatus::MemberActive;
    n.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &n, 2)?;
    let one = member(rt.application(1), 1)?;
    let two = member(rt.application(0), 2)?;
    let metrics = || {
        Exchange::Observe(Observation::Metrics(MetricsQuery {
            scope: Scope::Nodes(None),
            mode: Mode::Latest,
            fields: vec![],
        }))
    };
    rt.application(0).open(alice, ExchangeId(3), logs())?;
    let (id, q) = next_query(rt.application(1), one);
    assert!(matches!(q, NodeQuery::QueryLogs(_)));
    rt.application(0).open(alice, ExchangeId(4), metrics())?;
    let (a, q) = next_query(rt.application(1), one);
    assert!(matches!(
        q,
        NodeQuery::QueryMetrics(MetricsQuery {
            scope: Scope::Nodes(Some(1)),
            ..
        })
    ));
    let (b, _) = next_query(rt.application(0), two);
    let samples = |node_id| {
        NodeReply::Metrics(MetricResults {
            data: MetricData::Latest(Latest {
                samples: vec![Sample {
                    source: MetricSource {
                        node_id,
                        instance: None,
                    },
                    ..Default::default()
                }],
                volumes: vec![],
            }),
            warnings: vec![],
        })
    };
    rt.application(0).respond(two, b, samples(2))?;
    rt.application(1).respond(one, a, samples(1))?;
    let Reply::Metrics(rows) = result(rt.application(0), alice, 4)? else {
        panic!()
    };
    let MetricData::Latest(latest) = rows.data else {
        panic!()
    };
    assert_eq!(
        latest
            .samples
            .iter()
            .map(|s| s.source.node_id)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    rt.application(1)
        .respond(one, id, NodeReply::Logs(LogResults::default()))?;
    assert!(matches!(
        result(rt.application(0), alice, 3)?,
        Reply::DeploymentLogs(_)
    ));
    rt.application(0).open(alice, ExchangeId(3), logs())?;
    let (old, _) = next_query(rt.application(1), one);
    rt.application(0)
        .send(alice, ExchangeId(3), Continuation::Stop)?;
    assert!(matches!(
        result(rt.application(0), alice, 3),
        Err(Error::Unavailable)
    ));
    assert!(
        matches!(rt.application(1).node_requests.recv_timeout(Duration::from_secs(5)).unwrap(),
        ServerRequest::Cancel {connection,id} if connection==one && id==old)
    );
    rt.application(0).open(alice, ExchangeId(3), logs())?;
    let (new, _) = next_query(rt.application(1), one);
    assert_ne!(new, old);
    rt.application(1)
        .respond(one, old, NodeReply::Logs(LogResults::default()))?;
    rt.application(1).disconnect(one)?;
    assert!(matches!(
        result(rt.application(0), alice, 3),
        Err(Error::Unavailable)
    ));
    rt.application(0).open(alice, ExchangeId(4), metrics())?;
    let (b, _) = next_query(rt.application(0), two);
    rt.application(0).respond(two, b, samples(2))?;
    assert!(matches!(result(rt.application(0),alice,4)?,Reply::Metrics(m) if m.warnings.len()==1));
    // Replacement closes the old tunnel and fails work tied to it.
    let original = member(rt.application(1), 1)?;
    rt.application(0).open(alice, ExchangeId(5), logs())?;
    next_query(rt.application(1), original);
    let replacement = rt.application(0).connect_member(A, 1)?;
    assert!(
        matches!(next_output(rt.application(1)),Output::Close{connection} if connection==original)
    );
    assert!(matches!(
        result(rt.application(0), alice, 5),
        Err(Error::Unavailable)
    ));
    rt.application(0).open(alice, ExchangeId(5), logs())?;
    let (query, _) = next_query(rt.application(0), replacement);
    rt.application(0)
        .open(alice, ExchangeId(6), Exchange::Logout)?;
    assert!(matches!(
        result(rt.application(0), alice, 5),
        Err(Error::Denied)
    ));
    assert!(matches!(
        result(rt.application(0), alice, 6)?,
        Reply::LoggedOut
    ));
    assert!(
        matches!(rt.application(0).node_requests.recv_timeout(Duration::from_secs(5)).unwrap(),
        ServerRequest::Cancel{connection,id} if connection==replacement && id==query)
    );
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn inventory_and_verified_upload_are_primary_authored_and_replayable() -> Result<()> {
    let dir = directory("member-inventory")?;
    let target = Arc::new(Memory::default());
    let mut services = runtime::Services::default();
    services.archives.insert(A, target.clone());
    let master = Master::generate(
        PositiveU32(1),
        datamodel::entities::core::CustodySuite::Tdh2a,
    )
    .unwrap();
    let machine_key = master.local_file();
    let slots = master.machine_slots(A, 1).unwrap();
    let mut host = host_with(master);
    let mut cfg = cluster::settings(":9443", false, false);
    (cfg.redacted.settings.host, cfg.unredacted.settings.host) =
        datamodel::partitions::split_cluster_settings_host(ClusterSettingsHost::ManagedHost(
            ManagedHost {},
        ));
    cfg.redacted.settings.archive = ClusterSettingsArchive::ArchiveOn(ArchiveOn {
        store: ArchiveOnStore::HostStore(HostStore {}),
    });
    host.settings = Some(cfg);
    let (mut rt, worker) = start_with(&dir, host, true, services)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    let c = member(app, 1)?;
    let send = |req| app_request(app, c, 1, Exchange::Node(req));
    let mut n = primary();
    n.unredacted.reported.architecture = Some(CpuArchitecture::Arm64);
    n.unredacted.reported.release.as_mut().unwrap().version = NonEmptyString("2".into());
    let report = |author| {
        NodeRequest::Write(Operation {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author,
                session: None,
                operation_id: submission::NODE_REPORT,
                author_time: 0,
            },
            changes: vec![Mutation::Update {
                entity: n.clone().into(),
                version: 2,
            }],
            signature: None,
        })
    };
    assert!(matches!(send(report(2)), Err(Error::Denied)));
    assert!(matches!(
        app_request(app, alice, 1, Exchange::Node(report(1))),
        Err(Error::Denied)
    ));
    assert!(matches!(send(report(1))?,Reply::NodeReceipt(ids) if ids==[1]));
    let log = |seq, bytes: &[u8]| {
        LogChunk::from(datamodel::entities::reported::LogicalLogChunk {
            id: 77,
            deployment_id: 0,
            node_id: 99,
            day: 8,
            level: 1,
            seq,
            min_time: 1,
            max_time: 2,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(bytes.len() as u64),
            sha256: Credential(bytes.to_vec()).digest(),
            location: ChunkLocation {
                local: false,
                archive: Some(ChunkArchive {
                    settings_version: PositiveU32(1),
                }),
            },
        })
    };
    let sync = |logs| {
        send(NodeRequest::ChunksSync(Inventory {
            from_day: 8,
            to_day: 8,
            logs,
            ..Default::default()
        }))
    };
    let initial = || Some(vec![log(1, b"foo"), log(2, b"bar")]);
    assert!(matches!(sync(initial())?,Reply::ChunksSync(counts) if counts.created==2));
    assert!(matches!(sync(initial())?,Reply::ChunksSync(counts) if counts==SyncCounts::default()));
    assert!(matches!(sync(None)?,Reply::ChunksSync(counts) if counts==SyncCounts::default()));
    let work = || send(NodeRequest::ChunksUploadWork(WorkRequest::default()));
    let Reply::ChunksUploadWork(w) = work()? else {
        panic!()
    };
    let [a, b] = w.uploads.as_slice() else {
        panic!("{w:?}")
    };
    assert_eq!(
        a.destination.url,
        "memory://logs/0/19700109/L1_0-0_n1_1.parquet"
    );
    assert_eq!(a.chunk.node(), 1);
    assert_eq!(a.chunk.reference().id, 1);
    let confirmed = || send(NodeRequest::ChunksUploaded(vec![a.chunk.reference()]));
    assert!(matches!(confirmed()?, Reply::ChunksUploaded(0)));
    assert!(target.put(&a.destination.url, b"bogus").is_err());
    target.put(&a.destination.url, b"foo")?;
    assert!(matches!(confirmed()?, Reply::ChunksUploaded(1)));
    target.put(&b.destination.url, b"bar")?;
    assert!(matches!(work()?,Reply::ChunksUploadWork(w) if w.archived==1 && w.uploads.is_empty()));
    assert!(
        matches!(sync(Some(vec![log(1,b"changed")]))?,Reply::ChunksSync(counts) if counts.conflicts==1 && counts.released==2)
    );
    let Reply::ArchiveStatus(summary) = app_request(app, alice, 3, Exchange::ArchiveStatus)? else {
        panic!()
    };
    assert!(summary.enabled);
    let totals = &summary.nodes[&1][&Kind::Log];
    assert_eq!(
        (
            totals.local.chunks,
            totals.pending.chunks,
            totals.archived.size_bytes
        ),
        (0, 0, 6)
    );
    rt.shutdown()?;
    worker.join().unwrap();
    fs::remove_file(dir.0.join("1.mat"))?;
    let (mut rt, worker) = start(
        &dir,
        host_with(Master::from_machine(A, CustodySuite::Tdh2a, 1, &machine_key, &slots).unwrap()),
        false,
    )?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    let Reply::ArchiveStatus(summary) = app_request(app, alice, 3, Exchange::ArchiveStatus)? else {
        panic!()
    };
    assert!(!summary.enabled);
    assert_eq!(summary.nodes[&1][&Kind::Log].archived.chunks, 2);
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

fn allow_nodes() -> NodeAccessPolicy {
    NodeAccessPolicy {
        id: 0,
        name: Name("default".into()),
        disabled: false,
        builtin: NodeAccessBuiltin::None,
        nodes: NodeAccessPolicyNodes::AllNodes(AllNodes { excluding: vec![] }),
        rule: NodeAccessRule {
            effect: NodeAccessEffect::Allow,
            selector: NodeAccessSelector {
                permissions: NodeAccessSelectorPermissions::ExactNodePermissions(
                    ExactNodePermissions {
                        permissions: vec![NodePermission::RunDeployments],
                    },
                ),
                spaces: NodeAccessSelectorSpaces::AuthzAllSpaces(AuthzAllSpaces {}),
            },
        },
    }
}

fn deployment() -> Deployment {
    Deployment::from(LogicalDeployment {
        id: 0,
        name: DeploymentName("web".into()),
        space_id: SpaceNumber(1),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![1],
            }),
            restart_generation: 0,
        },
        spec: DeploymentSpec::ContainerSpec(ContainerSpec {
            uses_host_mounts: false,
            service_account: None,
            networking: NetworkingConfig {
                mode: NetworkingMode::Virtual,
                port_forwarding: vec![],
            },
            upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
            container: Container {
                source: ContainerSource::RemoteImage(RemoteImage {
                    image: NonEmptyString("ghcr.io/org/web".into()),
                    version: Some(NonEmptyString("1".into())),
                }),
                runtime: ContainerRuntime {
                    user: None,
                    env_vars: Default::default(),
                    override_command: vec![],
                    override_working_dir: None,
                    default_volume: ContainerRuntimeDefaultVolume::DefaultPath(DefaultPath {}),
                    cross_deployment_mounts: vec![],
                    host_mounts: vec![],
                    asset_mounts: vec![],
                    dev_shm_size_bytes: None,
                    file_descriptor_limit: None,
                    resources: None,
                },
            },
        }),
        dependencies: Default::default(),
    })
}

#[test]
fn preparation_streams_and_stopped_runs_get_a_bounded_log_tail() -> Result<()> {
    let dir = directory("member-stream")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    app_request(app, alice, 1, Exchange::Write(create_space("workloads")))?;
    write(
        app,
        alice,
        Mutation::Create(allow_nodes().into()),
        submission::ENTITY_WRITES,
    )?;
    write(
        app,
        alice,
        Mutation::Create(deployment().into()),
        submission::ENTITY_WRITES,
    )?;
    let peer = rt.application(1).connect_member(A, 1)?;
    let node = rt.application(1);
    assert!(matches!(
        app_request(
            node,
            peer,
            1,
            Exchange::Node(NodeRequest::GithubCredentials)
        )?,
        Reply::GithubCredentials(None)
    ));
    let prepare = || {
        Exchange::Observe(Observation::PrepareOutput(DeploymentRef {
            deployment_id: 2,
            version: PositiveU32(1),
        }))
    };
    rt.application(0).open(alice, ExchangeId(5), prepare())?;
    let (id, query) = next_query(rt.application(1), peer);
    assert!(matches!(query, NodeQuery::PrepareOutput(_)));
    for part in [1, 2] {
        rt.application(1)
            .respond(peer, id, NodeReply::Chunk(vec![part]))?;
        assert!(matches!(result(rt.application(0),alice,5)?,Reply::Chunk(bytes) if bytes==[part]));
    }
    rt.application(1).respond(peer, id, NodeReply::Finished)?;
    assert!(matches!(result(rt.application(0), alice, 5)?, Reply::Done));
    let status = InstanceStatus::from(datamodel::entities::reported::LogicalInstanceStatus {
        instance_id: 2,
        updated_at: 12,
        preparer: None,
        runner: Some(RunnerStatus {
            status: RunningStatus::Crashed,
            running_pid: None,
            running_artifact: String::new(),
            number_of_restarts: 1,
            last_restart_at: Some(10),
            network_diagnostics: vec![],
            exit_code: Some(1),
            crash_reason: Some(CrashReason::StartFailed),
            devices: vec![],
        }),
    });
    let op = Operation {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            operation_id: submission::INSTANCE_STATUSES,
            author_time: 0,
        },
        changes: vec![Mutation::Create(status.into())],
        signature: None,
    };
    app_request(
        rt.application(1),
        peer,
        5,
        Exchange::Node(NodeRequest::Write(op)),
    )?;
    let report = || {
        Exchange::Observe(Observation::RunReport {
            instance_id: 2,
            run: 2,
        })
    };
    rt.application(0).open(alice, ExchangeId(6), report())?;
    let (id, query) = next_query(rt.application(1), peer);
    let NodeQuery::QueryLogs(logs) = query else {
        panic!()
    };
    assert_eq!(
        (logs.scope.run, logs.scope.instance_id, logs.limit),
        (Some(2), Some(2), 20)
    );
    let records = vec![
        LogRecord {
            raw: Some(b"last\r\n".to_vec()),
            ..Default::default()
        },
        LogRecord {
            message: "first".into(),
            ..Default::default()
        },
    ];
    rt.application(1).respond(
        peer,
        id,
        NodeReply::Logs(LogResults {
            records,
            ..Default::default()
        }),
    )?;
    let Reply::RunReport(r) = result(rt.application(0), alice, 6)? else {
        panic!()
    };
    assert_eq!(r.log_lines, ["first", "last"]);
    assert_eq!(r.exit_code, Some(1));
    rt.application(0).open(alice, ExchangeId(5), prepare())?;
    let (id, _) = next_query(rt.application(1), peer);
    rt.application(1)
        .respond(peer, id, NodeReply::Chunk(vec![3]))?;
    assert!(matches!(
        result(rt.application(0), alice, 5)?,
        Reply::Chunk(_)
    ));
    rt.application(1).disconnect(peer)?;
    assert!(matches!(
        result(rt.application(0), alice, 5),
        Err(Error::Unavailable)
    ));
    let Reply::RunReport(r) = app_request(rt.application(0), alice, 6, report())? else {
        panic!()
    };
    assert!(!r.warnings.is_empty() && r.log_lines.is_empty());
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn member_collects_inputs_and_creates_an_instance_session() -> Result<()> {
    let (_dir, mut rt, worker) = with_custody("member-inputs")?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    app_request(app, alice, 1, Exchange::Write(create_space("workloads")))?;
    let create = |entity| {
        write(
            app,
            alice,
            Mutation::Create(entity),
            submission::ENTITY_WRITES,
        )
    };
    create(allow_nodes().into())?;
    create(
        ServiceAccount {
            id: 0,
            name: Label("runner".into()),
        }
        .into(),
    )?;
    create(
        PlainValue::from(LogicalPlainValue {
            id: 0,
            space_id: SpaceNumber(1),
            key: FileName("label".into()),
            directory_id: None,
            value: "demo".into(),
        })
        .into(),
    )?;
    app_request(app, alice, 65, protected(app, alice, "token", b"value")?)?;
    let secret = SecretRef {
        secret_id: 7,
        version: PositiveU32(1),
    };
    let plain = PlainValueRef {
        plain_value_id: 1,
        version: PositiveU32(1),
    };
    let mut d = deployment();
    d.unredacted.spec.as_container_mut().service_account = Some(1);
    d.unredacted.dependencies.secrets.push(secret.clone());
    d.unredacted.dependencies.plain_values.push(plain.clone());
    let spec = d.redacted.spec.as_container_mut();
    spec.container.runtime.env_vars.insert(
        EnvKey("TOKEN".into()),
        ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 }),
    );
    spec.container.runtime.env_vars.insert(
        EnvKey("LABEL".into()),
        ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
            plain_value_index: 0,
        }),
    );
    create(d.into())?;
    let peer = app.connect_member(A, 1)?;
    let recipient = custody::Recipient::new().unwrap();
    let inputs = |secret| {
        Exchange::Node(NodeRequest::RuntimeInputs(
            datamodel::protocols::InputRequest {
                refs: datamodel::protocols::RuntimeInputRefs {
                    secrets: vec![secret],
                    plain_values: vec![plain.clone()],
                },
                recipient: recipient.destination.clone(),
            },
        ))
    };
    let Reply::RuntimeInputs(values) = app_request(app, peer, 1, inputs(secret.clone()))? else {
        panic!()
    };
    let release = values.secrets.into_iter().next().unwrap();
    let datamodel::protocols::InputReleaseReleased::CustodialRelease(v) = release.released else {
        panic!()
    };
    assert_eq!(recipient.decrypt(release.context, *v).unwrap(), b"value");
    assert_eq!(values.plain_values[0].value, "demo");
    // The leader owns the initial pair and cannot enrol as a sibling.
    let holder = custody::Recipient::new().unwrap();
    let join = holder.join(1, 2, CustodySuite::Tdh2a).unwrap();
    assert!(matches!(
        app_request(app, peer, 2, Exchange::Node(NodeRequest::Acquire(join))),
        Err(Error::Denied)
    ));
    assert!(matches!(
        app_request(
            app,
            peer,
            1,
            inputs(SecretRef {
                secret_id: 6,
                version: PositiveU32(1)
            })
        ),
        Err(Error::Denied)
    ));
    let session = InstanceSession::from(LogicalInstanceSession {
        signing_public_key: None,
        id: 0,
        node_id: 1,
        instance_id: 2,
        service_account_id: 1,
        secret_hash: Credential(b"proof".to_vec()).digest(),
    });
    let op = Operation {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            operation_id: submission::CREATE_INSTANCE_SESSION,
            author_time: 0,
        },
        changes: vec![Mutation::Create(session.into())],
        signature: None,
    };
    assert!(
        matches!(app_request(app,peer,1,Exchange::Node(NodeRequest::Write(op)))?,Reply::NodeReceipt(ids) if ids==[1])
    );
    let container = app.connect(A)?;
    let resume = |token: &[u8]| Exchange::ResumeSession(Credential(token.to_vec()));
    assert!(matches!(
        app_request(app, container, 1, resume(b"s_1.wrong")),
        Err(Error::Denied)
    ));
    let Reply::Authenticated(identity) = app_request(app, container, 1, resume(b"s_1.proof"))?
    else {
        panic!()
    };
    assert_eq!(identity.caller, Caller::InstanceSession(1));
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn reverse_query_reaches_a_portable_worker_client() -> Result<()> {
    use ::client::{Client, Frame, Message as External, msg};
    let dir = directory("member-wire")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let alice = admin(rt.application(0), A)?;
    let node = member(rt.application(1), 1)?;
    let mut tunnel = runtime::tunnel::Tunnel::new(node);
    let (client, mut driver) = Client::connect();
    rt.application(0).open(
        alice,
        ExchangeId(3),
        Exchange::Observe(Observation::DeploymentLogs(LogQuery {
            scope: WorkloadFilter {
                component: Some(Component::Agent),
                node_id: Some(1),
                ..Default::default()
            },
            ..Default::default()
        })),
    )?;
    let (id, query) = next_query(rt.application(1), node);
    let frame = tunnel.reverse(id, query)?;
    let request = driver
        .receive(Frame::decode(&frame.encode()).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(request.id, id);
    assert!(matches!(
        request.message,
        External::QueryLogs(msg::QueryLogs::Request(_))
    ));
    client
        .respond(
            id,
            msg::QueryLogs::Result(LogResults {
                records: vec![LogRecord {
                    message: "ready".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
        )
        .unwrap();
    let response = Frame::decode(&driver.outgoing.try_recv().unwrap().encode()).unwrap();
    assert!(tunnel.receive(rt.application(1), response)?.is_none());
    let Reply::DeploymentLogs(rows) = result(rt.application(0), alice, 3)? else {
        panic!()
    };
    assert_eq!(rows.records[0].message, "ready");
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn worker_applies_withdrawal_before_termination() -> Result<()> {
    check_rollover("member-drain", NetworkingMode::Host)
}

#[test]
fn unchanged_target_terminates_in_the_next_block_without_a_report() -> Result<()> {
    check_rollover("member-no-flip", NetworkingMode::Virtual)
}

fn node_frame(reply: Reply) -> projection::NodeFrame {
    let Reply::NodeData(d) = reply else { panic!() };
    let runtime::node_subscription::Data::Projection(frame, _) = d.data else {
        panic!()
    };
    frame
}

fn check_rollover(name: &str, mode: NetworkingMode) -> Result<()> {
    let dir = directory(name)?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    assert!(matches!(
        app_request(app, alice, 2, Exchange::MemberHello(hello())),
        Err(Error::Denied)
    ));
    app_request(app, alice, 1, Exchange::Write(create_space("workloads")))?;
    write(
        app,
        alice,
        Mutation::Create(allow_nodes().into()),
        submission::ENTITY_WRITES,
    )?;
    let mut web = deployment();
    let c = web.unredacted.spec.as_container_mut();
    c.upgrade_strategy = ContainerSpecUpgradeStrategy::Rollover(Rollover {
        readiness_signal: None,
    });
    write(
        app,
        alice,
        Mutation::Create(web.clone().into()),
        submission::ENTITY_WRITES,
    )?;
    web.unredacted.id = 2;
    web.unredacted.spec.as_container_mut().networking.mode = mode;
    web.unredacted.scheduling.restart_generation = 1;
    write(
        app,
        alice,
        Mutation::Update {
            entity: web.into(),
            version: 2,
        },
        submission::ENTITY_WRITES,
    )?;
    let app = rt.application(1);
    let peer = app.connect_from(
        A,
        runtime::Peer::Member(1),
        Some("192.0.2.1".parse().unwrap()),
    )?;
    app_request(app, peer, 1, Exchange::Node(NodeRequest::GithubCredentials))?;
    assert!(matches!(
        app_request(app, peer, 3, Exchange::MemberHello(hello()))?,
        Reply::Welcome(_)
    ));
    assert!(matches!(result(app, peer, 3)?, Reply::Resets(_)));
    let snapshot = node_frame(result(app, peer, 3)?);
    let route = vec![4, 1, 2, 3, 0, 1];
    assert!(snapshot.snapshot && snapshot.entries.contains_key(&route));
    let status = InstanceStatus::from(datamodel::entities::reported::LogicalInstanceStatus {
        instance_id: 3,
        updated_at: 12,
        preparer: None,
        runner: Some(RunnerStatus {
            status: RunningStatus::Running,
            running_pid: Some(PositiveU32(1)),
            running_artifact: String::new(),
            number_of_restarts: 0,
            last_restart_at: None,
            network_diagnostics: vec![],
            exit_code: None,
            crash_reason: None,
            devices: vec![],
        }),
    });
    let op = Operation {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            operation_id: submission::INSTANCE_STATUSES,
            author_time: 0,
        },
        changes: vec![Mutation::Create(status.into())],
        signature: None,
    };
    app.open(peer, ExchangeId(5), Exchange::Node(NodeRequest::Write(op)))?;
    let frame = node_frame(result(app, peer, 3)?);
    if mode == NetworkingMode::Host {
        assert_eq!(frame.entries[&route], None);
    } else {
        assert!(!frame.entries.contains_key(&route));
    }
    assert!(matches!(result(app, peer, 5)?, Reply::NodeReceipt(_)));
    if mode == NetworkingMode::Host {
        let progress = |reconciliation_error| {
            Exchange::NetworkStatus(datamodel::protocols::NetworkProgress {
                persisted_seq: frame.block_seq,
                applied_seq: frame.block_seq,
                reconciliation_error,
            })
        };
        assert!(matches!(
            app_request(app, peer, 7, progress(Some("failed".into())))?,
            Reply::Done
        ));
        assert!(matches!(
            app_request(app, peer, 9, progress(None))?,
            Reply::Done
        ));
    }
    let end = node_frame(result(app, peer, 3)?);
    assert_eq!(end.block_seq, frame.block_seq + 1);
    let projection::NodeLeaf::Assignment(a) = end.entries[&vec![2, 1, 2, 2]].as_deref().unwrap()
    else {
        panic!()
    };
    assert_eq!(a.instance.state, InstanceTarget::Terminate);
    rt.shutdown()?;
    worker.join().unwrap();
    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    let observed = e.latest::<NodeObservedStatus>(1)?.unwrap().value.unwrap();
    assert_eq!(observed.redacted.remote_address, "192.0.2.1");
    e.close()?;
    Ok(())
}

#[test]
fn entity_tunnel_pairs_scoped_versions_with_redacted_history() -> Result<()> {
    use super::super::edge_tests::{recv, reply, send};
    use ::client::{Message as External, msg::Connect, payload as p};
    use datamodel::Record;
    use engine::series::{DEPLOYMENT, NODE, NODE_PROFILE};
    use runtime::{Peer, wire::Command};
    let dir = directory("entities-wire")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    app_request(app, alice, 1, Exchange::Write(create_space("workloads")))?;
    write(
        app,
        alice,
        Mutation::Create(allow_nodes().into()),
        submission::ENTITY_WRITES,
    )?;
    let mut web = deployment();
    web.redacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .override_command = vec!["private-entrypoint".into()];
    write(
        app,
        alice,
        Mutation::Create(web.clone().into()),
        submission::ENTITY_WRITES,
    )?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let c = app.connect(A)?;
    let mut peer = enroll(app, c, submit(&Secondary::generate().unwrap(), 1))?;
    peer.unredacted.status = NodeLifecycleStatus::MemberActive;
    peer.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &peer, 2)?;
    let mut remote = web.clone();
    remote.unredacted.name = DeploymentName("remote".into());
    remote.unredacted.scheduling.placement =
        SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
            nodes: vec![peer.unredacted.id],
        });
    remote
        .redacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .override_command = vec!["remote-private-entrypoint".into()];
    write(
        app,
        alice,
        Mutation::Create(remote.into()),
        submission::ENTITY_WRITES,
    )?;
    let gateway = rt.gateway();
    io_runtime().block_on(async {
        let mut peer = gateway.connect(A, Peer::Member(1)).await.unwrap();
        assert!(matches!(recv(&mut peer).await, Command::SetLimit(_)));
        let mut greeting = hello();
        greeting.entities = true;
        let mut stale = greeting.clone();
        stale.redacted_through = Some(p::RedactedCursor {
            block_seq: PositiveU64(500),
            control_hash: [0; 32],
        });
        send(&peer, 1, Connect::Hello(stale)).await;
        assert!(matches!(
            reply(&mut peer, 1).await,
            External::Connect(Connect::Rebase(_))
        ));
        send(&peer, 3, Connect::Hello(greeting)).await;
        let External::Connect(Connect::Welcome(w)) = reply(&mut peer, 3).await else {
            panic!()
        };
        assert_eq!(w.mode, p::SubscriptionMode::Entities);
        assert!(matches!(
            reply(&mut peer, 3).await,
            External::Connect(Connect::Resets(_))
        ));
        let mut through = 0;
        let mut replay = projection::EntityReplay::default();
        let mut derived = ::client::cluster::NodeProjection::default();
        let snapshot = loop {
            match reply(&mut peer, 3).await {
                External::Connect(Connect::Replay(b)) => {
                    let frames = b.redacted_frames(through).unwrap();
                    assert_eq!(frames.len() as u64, b.through - through);
                    for frame in frames {
                        replay.core(&frame).unwrap();
                    }
                    assert!(
                        !b.data
                            .windows(b"private-entrypoint".len())
                            .any(|s| s == b"private-entrypoint")
                    );
                    through = b.through;
                }
                External::Connect(Connect::EntitySnapshot(s)) => break s,
                _ => panic!("expected redacted replay followed by entity snapshot"),
            }
        };
        assert!(through >= w.head);
        assert_eq!(snapshot.block_seq, through);
        derived
            .apply(replay.snapshot(1, &snapshot).unwrap(), true)
            .unwrap();
        assert!(snapshot.entries.iter().all(|e| matches!(
            (e.entity_type, e.entity_id),
            (NODE, 1) | (NODE_PROFILE, _) | (DEPLOYMENT, 2)
        ) && e.payload.is_some()));
        let deployment = snapshot
            .entries
            .iter()
            .find(|e| e.entity_type == DEPLOYMENT && e.entity_id == 2)
            .unwrap();
        assert_eq!(deployment.version, 1);
        web.unredacted.id = 2;
        assert_eq!(deployment.payload.as_ref().unwrap(), &web.encoded());
        let local = snapshot
            .entries
            .iter()
            .find(|e| e.entity_type == NODE)
            .unwrap();
        assert_eq!(local.entity_id, 1);
        let mut node = Node::decode(local.payload.as_ref().unwrap()).unwrap();
        node.unredacted.operator.name = Label("renamed".into());
        update(rt.application(0), alice, &node, local.version + 1).unwrap();
        let External::Connect(Connect::EntityUpdate(u)) = reply(&mut peer, 3).await else {
            panic!()
        };
        assert_eq!(u.entities.block_seq, through + 1);
        assert_eq!(u.core.block_seq, u.entities.block_seq);
        derived.apply(replay.update(1, &u).unwrap(), false).unwrap();
        assert!(
            u.core
                .events
                .iter()
                .flat_map(|e| &e.mutations)
                .any(|m| m.header.entity_type == NODE
                    && m.header.entity_id == 1
                    && m.header.version == local.version + 1)
        );
        let entries = &u.entities.entries;
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .any(|e| e.version == local.version && e.payload.is_none())
        );
        assert!(
            entries
                .iter()
                .any(|e| e.version == local.version + 1
                    && e.payload.as_ref() == Some(&node.encoded()))
        );

        // The replacement only changes connection status. Compare the
        // locally derived tree with a fresh ordinary projection.
        let mut other = gateway.connect(A, Peer::Member(1)).await.unwrap();
        assert!(matches!(recv(&mut other).await, Command::SetLimit(_)));
        send(&other, 1, Connect::Hello(hello())).await;
        assert!(matches!(
            reply(&mut other, 1).await,
            External::Connect(Connect::Welcome(w)) if w.mode == p::SubscriptionMode::Projection
        ));
        assert!(matches!(
            reply(&mut other, 1).await,
            External::Connect(Connect::Resets(_))
        ));
        let External::Connect(Connect::Snapshot(frame)) = reply(&mut other, 1).await else {
            panic!()
        };
        let mut ordinary = ::client::cluster::NodeProjection::default();
        ordinary.apply(frame, true).unwrap();
        assert_eq!(derived.leaves, ordinary.leaves);
    });
    admin(rt.application(1), A)?;
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[test]
fn projection_tunnel_follows_one_member_connection() -> Result<()> {
    use super::super::edge_tests::{recv, reply, send};
    use ::client::{Message as External, msg, payload as p};
    use runtime::{Peer, wire::Command};
    let dir = directory("projection-wire")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let alice = admin(rt.application(0), A)?;
    let gateway = rt.gateway();
    io_runtime().block_on(async {
        let mut first = gateway.connect(A, Peer::Member(1)).await.unwrap();
        assert!(matches!(recv(&mut first).await, Command::SetLimit(_)));
        send(&first, 1, msg::Connect::Hello(hello())).await;
        let External::Connect(msg::Connect::Welcome(welcome)) = reply(&mut first, 1).await else {
            panic!()
        };
        assert_eq!(welcome.mode, p::SubscriptionMode::Projection);
        assert!(matches!(
            reply(&mut first, 1).await,
            External::Connect(msg::Connect::Resets(_))
        ));
        let External::Connect(msg::Connect::Snapshot(snapshot)) = reply(&mut first, 1).await else {
            panic!()
        };
        assert!(snapshot.snapshot && !snapshot.entries.is_empty());
        assert_eq!(snapshot.block_seq, welcome.head);
        app_request(
            rt.application(0),
            alice,
            3,
            Exchange::Write(create_space("workloads")),
        )
        .unwrap();
        let External::Connect(msg::Connect::Update(update)) = reply(&mut first, 1).await else {
            panic!()
        };
        assert!(update.core.is_none());
        let update = update.projection;
        assert!(!update.snapshot);
        assert_eq!(update.block_seq, snapshot.block_seq + 1);
        send(
            &first,
            3,
            msg::NetworkStatus::Request(p::NetworkProgress {
                applied_seq: update.block_seq,
                persisted_seq: update.block_seq,
                reconciliation_error: None,
            }),
        )
        .await;
        assert!(matches!(
            reply(&mut first, 3).await,
            External::NetworkStatus(msg::NetworkStatus::Result(_))
        ));
        let mut second = gateway
            .connect_from(A, Peer::Member(1), Some("2001:db8::1".parse().unwrap()))
            .await
            .unwrap();
        assert!(matches!(recv(&mut second).await, Command::SetLimit(_)));
        // The cursors describe stored history. Neither authorizes access.
        let mut greeting = hello();
        greeting.redacted_through = Some(datamodel::protocols::RedactedCursor {
            block_seq: PositiveU64(500),
            control_hash: [0; 32],
        });
        greeting.full_through = Some(BlockReference {
            block_seq: PositiveU64(1000),
            epoch: PositiveU64(1),
            core_head_hash: [0; 32],
            reported_head_hash: [0; 32],
        });
        send(&second, 1, msg::Connect::Hello(greeting)).await;
        assert!(matches!(
            reply(&mut second, 1).await,
            External::Connect(msg::Connect::Welcome(w)) if w.mode == p::SubscriptionMode::Projection
        ));
        assert!(matches!(
            reply(&mut second, 1).await,
            External::Connect(msg::Connect::Resets(_))
        ));
        let External::Connect(msg::Connect::Snapshot(replacement)) = reply(&mut second, 1).await
        else {
            panic!()
        };
        assert_eq!(replacement.block_seq, update.block_seq + 1);
        assert!(
            tokio::time::timeout(Duration::from_secs(5), &mut first.terminated)
                .await
                .unwrap()
                .is_err()
        );
        drop(first);
    });
    // Drain the second application inbox and the tenant queue before shutdown.
    let app = rt.application(1);
    admin(app, A)?;
    rt.shutdown()?;
    worker.join().unwrap();
    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    let observed = e.latest::<NodeObservedStatus>(1)?.unwrap();
    assert_eq!(observed.metadata.authorship.version.0, 3);
    let value = observed.value.unwrap();
    assert_eq!(value.redacted.remote_address, "2001:db8::1");
    assert!(!value.unredacted.is_connected);
    e.close()?;
    Ok(())
}

#[test]
fn progress_bypasses_the_tenant_queue_during_log_sync() -> Result<()> {
    let dir = directory("member-sync")?;
    let host = host();
    let (log, worker) = Log::open(&dir.0, 1 << 20)?.start(1 << 16)?;
    let mut writer = Committer::new(log.clone());
    writer.attach(
        A,
        Engine::create(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?,
        |_, _| unreachable!(),
    )?;
    writer.run(
        A,
        |engine| {
            engine.start_primary(1, 1, 0)?;
            enrollment::bootstrap(engine, A, &host, primary())
        },
        |p| host.sign(A, p),
    )?;
    writer.wait()?.unwrap();
    writer.detach(&A).close()?;
    drop(writer);
    let engine = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    let mut rt = EngineRuntime::new(log, 4.try_into().unwrap());
    rt.attach(
        TenantConfig {
            id: A,
            engine,
            primary: Primary { node: 1, epoch: 1 },
        },
        0,
        &host,
    )?;
    rt.receive(Input {
        charge: None,
        tenant: A,
        connection: ALICE,
        message: Incoming::NodeConnected {
            node: 1,
            source: None,
        },
    });
    assert!(rt.run_ready(1, &host)?);
    rt.receive(request(A, ALICE, 1, Request::MemberHello(hello())));
    rt.receive(request(
        A,
        ALICE,
        2,
        Request::NetworkStatus(datamodel::protocols::NetworkProgress {
            persisted_seq: 1,
            applied_seq: 1,
            reconciliation_error: None,
        }),
    ));
    assert!(matches!(reply(&mut rt.outbox, ALICE, 2)?, Reply::Done));
    assert!(!rt.run_ready(2, &host)?);
    accept(&mut rt, 3)?;
    assert!(rt.run_ready(3, &host)?);
    assert!(matches!(
        reply(&mut rt.outbox, ALICE, 1)?,
        Reply::Welcome(_)
    ));
    assert!(matches!(reply(&mut rt.outbox, ALICE, 1)?, Reply::Resets(_)));
    let snapshot = node_frame(reply(&mut rt.outbox, ALICE, 1)?);
    assert_eq!(snapshot.block_seq, 2);
    assert!(close(rt, 4, &host)?.is_empty());
    worker.join().unwrap();
    Ok(())
}

/// Exercise both halves of the member exchange with no custodian on the
/// primary. A second connected holder has to obtain its material via a
/// reverse request rather than borrowing the primary's vault.
#[test]
fn independent_custodians_compete_for_genesis_then_transfer() -> Result<()> {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        remote_acquisition(suite)?;
    }
    Ok(())
}

fn remote_acquisition(suite: CustodySuite) -> Result<()> {
    use datamodel::protocols::{CustodySource, messages::AcquireCustody as M};
    let dir = directory("remote-custody")?;
    let mut host = host_with(Master::generate(PositiveU32(1), suite).unwrap());
    host.managed.store(true, Ordering::Relaxed);
    host.bootstrap_custody = true;
    let recovery = host.recovery.clone();
    let mut cfg = cluster::settings(":9443", false, false);
    cfg.unredacted.custody_suite = suite;
    host.settings = Some(cfg);
    let clock = host.time.clone();
    let (mut rt, thread) = start_for(&dir, host, true, Default::default(), &[A])?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let mut nodes = vec![];
    for i in 2..=3 {
        let c = app.connect(A)?;
        let mut n = enroll(app, c, submit(&Secondary::generate().unwrap(), 1))?;
        n.unredacted.status = NodeLifecycleStatus::MemberActive;
        n.unredacted.operator.name = Label(format!("holder-{i}"));
        n.unredacted.operator.enrolled_time = Some(1);
        update(app, alice, &n, 2)?;
        nodes.push(n);
    }
    // The space event and reservation share a block. The matching
    // public key cannot become available until a holder comes online.
    app_request(app, alice, 4, Exchange::Write(create_space("payments")))?;
    assert!(matches!(
        app_request(app, alice, 5, Exchange::CustodialKey(1)),
        Err(Error::Unavailable)
    ));
    let first = member(app, 2)?;
    let second = member(app, 3)?;
    let acquire = |a| {
        Exchange::Node(NodeRequest::Acquire(
            custody::Recipient::new()
                .unwrap()
                .join(a, 2, suite)
                .unwrap(),
        ))
    };
    let Reply::MintOffer(old) = app_request(app, first, 10, acquire(1))? else {
        panic!("missing first offer")
    };
    assert!(matches!(
        app_request(app, second, 11, acquire(2))?,
        Reply::RetryCustody(_)
    ));
    clock.store(31_000, Ordering::Relaxed);
    let Reply::MintOffer(mint) = app_request(app, second, 12, acquire(2))? else {
        panic!("reservation did not expire")
    };
    let signer = auth::vault::node_signer(&Credential(vec![1; 32]));
    let (_, _, stale) =
        auth::vault::accept_mint(&old, recovery.get().unwrap(), 2, 0, &signer).unwrap();
    app.send(
        first,
        ExchangeId(10),
        Continuation::Acquire(Box::new(M::ConfirmMint(stale))),
    )?;
    assert!(matches!(result(app, first, 10), Err(Error::Unavailable)));
    let (holder, ctx, proof) =
        auth::vault::accept_mint(&mint, recovery.get().unwrap(), 3, 0, &signer).unwrap();
    app.send(
        second,
        ExchangeId(12),
        Continuation::Acquire(Box::new(M::ConfirmMint(proof))),
    )?;
    let Reply::ConfirmedCustody(source) = result(app, second, 12)? else {
        panic!("missing mint receipt")
    };
    // The key is established, but there is no reported donor yet.
    assert!(matches!(
        app_request(app, first, 13, acquire(1))?,
        Reply::RetryCustody(_)
    ));
    let mut node = nodes.pop().unwrap();
    let mut reported = KeyMaterialStatus {
        private_keys: vec![],
        custodian_shares: vec![],
        primary_shares: vec![],
        machine_slots: vec![],
    };
    match source {
        CustodySource::CustodyAssignmentId(2) => reported.private_keys.push(2),
        CustodySource::CustodianPairId(id) => reported.custodian_shares.push(id),
        _ => panic!("wrong source"),
    }
    node.redacted.reported.key_material = Some(reported);
    let report = Operation {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 3,
            session: None,
            operation_id: submission::NODE_REPORT,
            author_time: 31_000,
        },
        changes: vec![Mutation::Update {
            entity: node.into(),
            version: 3,
        }],
        signature: None,
    };
    app_request(app, second, 14, Exchange::Node(NodeRequest::Write(report)))?;
    let recipient = custody::Recipient::new().unwrap();
    let request = recipient.join(1, 2, suite).unwrap();
    app.open(
        first,
        ExchangeId(15),
        Exchange::Node(NodeRequest::Acquire(request.clone())),
    )?;
    let (id, query) = next_query(app, second);
    let NodeQuery::Transfer(transfer) = query else {
        panic!("expected custody transfer")
    };
    assert_eq!(transfer.source, source);
    assert_eq!(transfer.custody, ctx);
    app.respond(
        second,
        id,
        NodeReply::Transfer(holder.transfer(&transfer).unwrap()),
    )?;
    let Reply::JoinOffer(offer) = result(app, first, 15)? else {
        panic!("expected offer")
    };
    let (other, confirmation) = recipient.accept(2, &request, &offer).unwrap();
    assert_eq!(
        other.public() == holder.public(),
        suite == CustodySuite::Standard
    );
    app.send(
        first,
        ExchangeId(15),
        Continuation::Acquire(Box::new(M::ConfirmJoin(confirmation))),
    )?;
    let Reply::ConfirmedCustody(joined) = result(app, first, 15)? else {
        panic!("missing join receipt")
    };
    assert_ne!(source, joined);
    // An abandoned mint for another key is released immediately by
    // disconnect, even without advancing the test clock.
    let system = |a| {
        Exchange::Node(NodeRequest::Acquire(
            custody::Recipient::new()
                .unwrap()
                .join(a, 1, suite)
                .unwrap(),
        ))
    };
    assert!(matches!(
        app_request(app, first, 16, system(1))?,
        Reply::MintOffer(_)
    ));
    app.disconnect(first)?;
    assert!(matches!(
        app_request(app, second, 17, system(2))?,
        Reply::MintOffer(_)
    ));
    rt.shutdown()?;
    thread.join().unwrap();
    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    assert!(matches!(e.current_key(None), Err(Error::Unavailable)));
    assert_eq!(e.current_key(Some(SpaceNumber(1)))?, ctx.key);
    let created = e.latest::<Space>(1)?.unwrap().metadata.acceptance;
    let reserved = e.version::<CustodialKey>(2, 1)?.unwrap();
    assert!(reserved.value.unwrap().public_key().is_none());
    assert_eq!(reserved.metadata.acceptance.block_seq, created.block_seq);
    let established = e.latest::<CustodialKey>(2)?.unwrap().metadata.acceptance;
    assert!(established.block_seq > created.block_seq);
    assert_eq!(
        established.write_seq,
        e.latest::<CustodialKeyRecovery>(1)?
            .unwrap()
            .metadata
            .acceptance
            .write_seq
    );
    assert_eq!(e.records::<CustodialKeyRecovery>()?.len(), 1);
    assert_eq!(
        e.records::<CustodianPair>()?.len(),
        if suite == CustodySuite::Tdh2a { 2 } else { 0 }
    );
    assert!(e.assignment(1)?.is_none());
    e.close()?;
    Ok(())
}

#[path = "handover.rs"]
mod handover;
