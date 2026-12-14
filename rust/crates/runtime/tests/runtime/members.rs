use super::*;
use datamodel::entities::reported::*;
use runtime::{
    NodeQuery, NodeReply, NodeRequest, Observation, ServerRequest, archive::*, observability::*,
};

fn host() -> TestHost {
    host_with(Master::generate(PositiveU32(1)).unwrap())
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
    n.status = NodeLifecycleStatus::MemberNormal;
    n.operator.enrolled_time = Some(1);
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
    let master = Master::generate(PositiveU32(1)).unwrap();
    let (root, code) = master.wrap().unwrap();
    let (mut rt, worker) = start_with(&dir, host_with(master), true, services)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    let c = member(app, 1)?;
    let send = |req| app_request(app, c, 1, Exchange::Node(req));
    let mut n = primary();
    n.reported.architecture = Some(CpuArchitecture::Arm64);
    n.reported.agent.as_mut().unwrap().version = NonEmptyString("2".into());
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
    let log = |seq, bytes: &[u8]| LogChunk {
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
            archive: Some(ChunkLocationArchive::S3Archive(S3Archive {})),
        },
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
        host_with(Master::recover(&root, &code).unwrap()),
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
        nodes: NodeSelector {
            exact_nodes: None,
            all_nodes_excluding: Some(vec![]),
        },
        rule: NodeAccessRule {
            effect: NodeAccessRuleEffect::NodeAccessAllow(NodeAccessAllow {}),
            selector: NodeAccessSelector {
                permissions: NodePermissionSelector {
                    exact_permissions: Some(vec![NodePermission::RunDeployments]),
                    all_permissions_excluding: None,
                },
                spaces: AuthzSpaceSelector {
                    exact_spaces: None,
                    all_spaces_excluding: Some(vec![]),
                },
            },
        },
    }
}

fn deployment() -> Deployment {
    Deployment {
        id: 0,
        name: NonEmptyString("web".into()),
        space_id: SpaceNumber(1),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![1],
            }),
            restart_generation: 0,
        },
        spec: DeploymentSpec {
            service_account: None,
            networking: NetworkingConfig {
                mode: NetworkingMode::Virtual,
                port_forwarding: vec![],
                ingress: vec![],
            },
            workload: DeploymentSpecWorkload::ContainerSpec(ContainerSpec {
                source: ContainerSpecSource::RemoteImage(RemoteImage {
                    image: "ghcr.io/org/web".into(),
                }),
                version: "1".into(),
                upgrade_strategy: ContainerUpgradeStrategy::Recreate,
                readiness_signal: None,
                runtime: ContainerRuntime {
                    user: String::new(),
                    env_vars: Default::default(),
                    override_command: vec![],
                    override_working_dir: String::new(),
                    default_volume: DefaultVolumeMount {
                        container_path: "/data".into(),
                        disabled: false,
                    },
                    cross_deployment_mounts: vec![],
                    mounts: vec![],
                    asset_mounts: vec![],
                    dev_shm_size_kb: None,
                    file_descriptor_limit: None,
                    issued_tls_mount: None,
                    resources: None,
                },
            }),
        },
    }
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
    let status = InstanceStatus {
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
    };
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
    let dir = directory("member-inputs")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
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
        PlainValue {
            id: 0,
            space_id: SpaceNumber(1),
            fs: PlainValueFs {
                key: FileName("label".into()),
                directory_id: None,
            },
            value: "demo".into(),
        }
        .into(),
    )?;
    write(
        app,
        alice,
        Mutation::Create(
            Secret {
                id: 0,
                space_id: SpaceNumber(1),
                fs: SecretFs {
                    key: FileName("token".into()),
                    directory_id: None,
                },
                sealed: None,
                value: Some(NonEmptyBytes(b"value".to_vec())),
            }
            .into(),
        ),
        submission::SECRET_VALUE,
    )?;
    let secret = SecretRef {
        secret_id: 7,
        version: PositiveU32(1),
    };
    let plain = PlainValueRef {
        plain_value_id: 1,
        version: PositiveU32(1),
    };
    let mut d = deployment();
    d.spec.service_account = Some(1);
    let DeploymentSpecWorkload::ContainerSpec(spec) = &mut d.spec.workload;
    spec.runtime.env_vars.insert(
        EnvKey("TOKEN".into()),
        ContainerRuntimeEnvVars::SecretEnv(SecretEnv {
            secret: secret.clone(),
        }),
    );
    spec.runtime.env_vars.insert(
        EnvKey("LABEL".into()),
        ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
            plain_value: plain.clone(),
        }),
    );
    create(d.into())?;
    let peer = app.connect_member(A, 1)?;
    let inputs = |secret| {
        Exchange::Node(NodeRequest::RuntimeInputs(runtime::InputRefs {
            secrets: vec![secret],
            plain_values: vec![plain.clone()],
        }))
    };
    let Reply::RuntimeInputs(values) = app_request(app, peer, 1, inputs(secret))? else {
        panic!()
    };
    assert_eq!(values.secrets[0].1.0, b"value");
    assert_eq!(values.plain_values[0].1, "demo");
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
    let session = InstanceSession {
        id: 0,
        node_id: 1,
        instance_id: 2,
        service_account_id: 1,
        secret_hash: Credential(b"proof".to_vec()).digest(),
    };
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

fn check_rollover(name: &str, mode: NetworkingMode) -> Result<()> {
    let dir = directory(name)?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let app = rt.application(0);
    let alice = admin(app, A)?;
    assert!(matches!(
        app_request(app, alice, 2, Exchange::FollowProjection),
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
    let DeploymentSpecWorkload::ContainerSpec(c) = &mut web.spec.workload;
    c.upgrade_strategy = ContainerUpgradeStrategy::Rollover;
    write(
        app,
        alice,
        Mutation::Create(web.clone().into()),
        submission::ENTITY_WRITES,
    )?;
    web.id = 2;
    web.spec.networking.mode = mode;
    web.scheduling.restart_generation = 1;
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
    let Reply::Projection(snapshot) = app_request(app, peer, 3, Exchange::FollowProjection)? else {
        panic!()
    };
    let route = vec![5, 1, 2, 5, 0, 1];
    assert!(snapshot.snapshot && snapshot.entries.contains_key(&route));
    let status = InstanceStatus {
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
    };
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
    let Reply::Projection(frame) = result(app, peer, 3)? else {
        panic!()
    };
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
    let Reply::Projection(end) = result(app, peer, 3)? else {
        panic!()
    };
    assert_eq!(end.block_seq, frame.block_seq + 1);
    let projection::NodeLeaf::Assignment(a) = end.entries[&vec![3, 1, 4, 2]].as_deref().unwrap()
    else {
        panic!()
    };
    assert_eq!(a.instance.state, InstanceTarget::Terminate);
    rt.shutdown()?;
    worker.join().unwrap();
    let e = Engine::open(dir.0.join("1.mat"), PageSize::new(16384).unwrap())?;
    let observed = e.latest::<NodeObservedStatus>(1)?.unwrap().value.unwrap();
    assert_eq!(observed.remote_address, "192.0.2.1");
    e.close()?;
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
        send(&first, 1, msg::FollowProjection::Request(p::Empty {})).await;
        let External::FollowProjection(msg::FollowProjection::Snapshot(snapshot)) =
            reply(&mut first, 1).await
        else {
            panic!()
        };
        assert!(snapshot.snapshot && !snapshot.entries.is_empty());
        app_request(
            rt.application(0),
            alice,
            3,
            Exchange::Write(create_space("workloads")),
        )
        .unwrap();
        let External::FollowProjection(msg::FollowProjection::Update(update)) =
            reply(&mut first, 1).await
        else {
            panic!()
        };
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
        send(&second, 1, msg::FollowProjection::Request(p::Empty {})).await;
        let External::FollowProjection(msg::FollowProjection::Snapshot(replacement)) =
            reply(&mut second, 1).await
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
        send(&second, 1, msg::FollowProjection::Stop(p::Empty {})).await;
        assert!(matches!(
            reply(&mut second, 1).await,
            External::FollowProjection(msg::FollowProjection::Stopped(_))
        ));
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
    assert_eq!(value.remote_address, "2001:db8::1");
    assert!(!value.is_connected);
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
        tenant: A,
        connection: ALICE,
        message: Incoming::NodeConnected {
            node: 1,
            source: None,
        },
    });
    assert!(rt.run_ready(1, &host)?);
    rt.receive(request(A, ALICE, 1, Request::FollowProjection));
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
    let Reply::Projection(snapshot) = reply(&mut rt.outbox, ALICE, 1)? else {
        panic!()
    };
    assert_eq!(snapshot.block_seq, 2);
    assert!(close(rt, 4, &host)?.is_empty());
    worker.join().unwrap();
    Ok(())
}
