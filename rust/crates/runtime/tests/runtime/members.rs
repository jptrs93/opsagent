use super::*;
use runtime::{
    NodeQuery, NodeReply, NodeRequest, Observation, ServerRequest, archive::*, observability::*,
};

fn host() -> TestHost {
    host_with(NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a))
}

/// The principal of the leader of a fixture tenant.
pub(super) fn leader_principal() -> u32 {
    control::leader(&founded(&founding_of(1, &LEADER, false)).state).id
}

/// The check of a reader that holds a control state and reads no pair: each
/// contribution is by a principal that may answer for the key of the
/// release, under the signing key of that principal.
fn signed_in(
    state: &datamodel::control::ControlState,
) -> impl Fn(
    &datamodel::protocols::CustodyKeyContext,
    &datamodel::protocols::ReleaseContribution,
    &[u8; 32],
) -> bool
+ '_ {
    move |key, c, digest| auth::custodian::signed_for_scope(state, key, c, digest)
}

/// What a node states that it holds of the keys it acquired.
fn holdings(acquired: &[(u64, datamodel::protocols::CustodySource)]) -> KeyMaterialStatus {
    use datamodel::protocols::CustodySourceHolder as By;
    let mut status = KeyMaterialStatus {
        guard_keys: vec![],
        private_keys: vec![],
        leader_shares: vec![],
        custodian_shares: vec![],
    };
    for (key, source) in acquired {
        match source.holder {
            By::CustodyEntitlementId(_) => status.private_keys.push(*key),
            By::CustodianPairId(pair) => status.custodian_shares.push(pair),
            By::LeaderAndStandbys(_) => panic!("a worker holds no key of the leader scope"),
        }
    }
    status
}

fn inventory_report(
    principal: u32,
    seed: &MachineKeys,
    material: KeyMaterialStatus,
    author_time: i64,
) -> Exchange {
    let row = PrincipalInventory::from(LogicalPrincipalInventory {
        id: 0,
        principal_id: principal,
        signing_key: seed.principal_key(),
        material,
    });
    Exchange::Node(NodeRequest::Write(Operation {
        signing_context_hint: None,
        header: EventHeader {
            author_kind: AuthorKind::ControlPrincipal,
            author: u64::from(principal),
            session: None,
            operation_id: datamodel::operation_id::cluster::REPORT_INVENTORY,
            author_time,
            nonce: Some(datamodel::protocols::ProposedWrite::fresh_nonce()),
        },
        changes: vec![Mutation::Create(row.into()).into()],
        signature: None,
    }))
}

fn member(app: &mut Application, node: u64) -> Result<ConnectionId> {
    let c = app.connect_member(*A, node)?;
    // Barrier on this application's inbox before querying on another thread.
    let _ = app_request(app, c, 1, Exchange::Node(NodeRequest::IngressKey));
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
    let alice = admin(app, *A)?;
    let bob = app.connect(*A)?;
    app_request(app, bob, 1, app_resume_session(*A, 2))?;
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
    let c = app.connect(*A)?;
    let mut n = enroll(app, c, submit(&MachineKeys::generate().unwrap(), 1))?;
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
        NodeReply::Metrics(datamodel::views::of(&MetricResults {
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
        }))
    };
    rt.application(0).respond(two, b, samples(2))?;
    rt.application(1).respond(one, a, samples(1))?;
    let Reply::Metrics(rows) = result(rt.application(0), alice, 4)? else {
        panic!()
    };
    let MetricData::Latest(latest) = rows.to_owned_record().unwrap().data else {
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
    rt.application(1).respond(
        one,
        id,
        NodeReply::Logs(datamodel::views::of(&LogResults::default())),
    )?;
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
    rt.application(1).respond(
        one,
        old,
        NodeReply::Logs(datamodel::views::of(&LogResults::default())),
    )?;
    rt.application(1).disconnect(one)?;
    assert!(matches!(
        result(rt.application(0), alice, 3),
        Err(Error::Unavailable)
    ));
    rt.application(0).open(alice, ExchangeId(4), metrics())?;
    let (b, _) = next_query(rt.application(0), two);
    rt.application(0).respond(two, b, samples(2))?;
    assert!(
        matches!(result(rt.application(0),alice,4)?,Reply::Metrics(m) if m.warnings().len()==1)
    );
    // Replacement closes the old tunnel and fails work tied to it.
    let original = member(rt.application(1), 1)?;
    rt.application(0).open(alice, ExchangeId(5), logs())?;
    next_query(rt.application(1), original);
    let replacement = rt.application(0).connect_member(*A, 1)?;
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
    services.archives.insert(*A, target.clone());
    let node_keys = NodeKeys::new(LEADER.clone(), CustodySuite::Tdh2a);
    let shares = dir.0.join("shares");
    node_keys.attach_store(&shares)?;
    let mut host = host_with(node_keys);
    let mut cfg = cluster::settings(":9443", false);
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
    let alice = admin(app, *A)?;
    let c = member(app, 1)?;
    let send = |req| app_request(app, c, 1, Exchange::Node(req));
    let mut n = primary();
    n.unredacted.reported.architecture = Some(CpuArchitecture::Arm64);
    n.unredacted.reported.release.as_mut().unwrap().version = SoftwareVersion("2".into());
    let report = |author| {
        NodeRequest::Write(Operation {
            signing_context_hint: None,
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author,
                session: None,
                operation_id: submission::NODE_REPORT,
                author_time: 0,
                nonce: Some(datamodel::protocols::ProposedWrite::fresh_nonce()),
            },
            changes: vec![
                Mutation::Update {
                    entity: n.clone().into(),
                    version: 2,
                }
                .into(),
            ],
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
    fs::remove_file(dir.0.join(state_file(&A)))?;
    let (mut rt, worker) = start(
        &dir,
        host_with(restarted(LEADER.clone(), CustodySuite::Tdh2a, &shares)),
        false,
    )?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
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

fn source() -> Source {
    Source {
        id: 0,
        name: Label("web".into()),
        space_id: Some(SpaceNumber(1)),
        available_to: vec![],
        origin: SourceOrigin::SourceImage(SourceImage {
            image: NonEmptyString("ghcr.io/org/web".into()),
        }),
        verification: SourceVerification::PinnedInput(PinnedInput {}),
        credential: None,
    }
}

fn deployment() -> Deployment {
    let source = ContainerSource::RemoteImage(RemoteImage {
        image: NonEmptyString("ghcr.io/org/web".into()),
        version: Some(NonEmptyString("1".into())),
    });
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
            source_ref: SourceRef {
                source_id: 1,
                version: PositiveU32(1),
            },
            input_digest: datamodel::signing::input_digest(&source),
            artifact_sha256: Some([0xAB; 32]),
            input_signature: None,
            uses_host_mounts: false,
            service_account: None,
            networking: NetworkingConfig {
                connects_to: vec![],
                mode: NetworkingMode::Virtual,
                port_forwarding: vec![],
            },
            upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
            container: Container {
                source,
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
    let alice = admin(app, *A)?;
    create_owned_space(app, alice, 1, "workloads", 1)?;
    write(
        app,
        alice,
        Mutation::Create(allow_nodes().into()),
        submission::ENTITY_WRITES,
    )?;
    write(
        app,
        alice,
        Mutation::Create(source().into()),
        submission::ENTITY_WRITES,
    )?;
    write(
        app,
        alice,
        Mutation::Create(deployment().into()),
        submission::ENTITY_WRITES,
    )?;
    let peer = rt.application(1).connect_member(*A, 1)?;
    let node = rt.application(1);
    assert!(matches!(
        app_request(node, peer, 1, Exchange::Node(NodeRequest::IngressKey))?,
        Reply::IngressKey(_)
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
            .respond(peer, id, NodeReply::Chunk(vec![part].into()))?;
        assert!(
            matches!(result(rt.application(0),alice,5)?,Reply::Chunk(bytes) if bytes.as_ref()==[part])
        );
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
            running_artifact: None,
            number_of_restarts: 1,
            last_restart_at: Some(10),
            exit_code: Some(1),
            crash_reason: Some(CrashReason::StartFailed),
            devices: vec![],
        }),
    });
    let op = Operation {
        signing_context_hint: None,
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            operation_id: submission::INSTANCE_STATUSES,
            author_time: 0,
            nonce: Some(datamodel::protocols::ProposedWrite::fresh_nonce()),
        },
        changes: vec![Mutation::Create(status.into()).into()],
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
        NodeReply::Logs(datamodel::views::of(&LogResults {
            records,
            ..Default::default()
        })),
    )?;
    let Reply::RunReport(r) = result(rt.application(0), alice, 6)? else {
        panic!()
    };
    assert_eq!(r.log_lines, ["first", "last"]);
    assert_eq!(r.exit_code, Some(1));
    rt.application(0).open(alice, ExchangeId(5), prepare())?;
    let (id, _) = next_query(rt.application(1), peer);
    rt.application(1)
        .respond(peer, id, NodeReply::Chunk(vec![3].into()))?;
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
fn member_collects_inputs_and_same_id_workload_subscriptions_stay_separate() -> Result<()> {
    let (_dir, mut rt, worker, seed) = with_custody("member-inputs")?;
    let signer = auth::authority::NodeSigner::new(*A, &seed);
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    create_owned_space(app, alice, 1, "workloads", 1)?;
    let create = |app: &mut Application, entity| {
        write(
            app,
            alice,
            Mutation::Create(entity),
            submission::ENTITY_WRITES,
        )
    };
    create(app, allow_nodes().into())?;
    create(
        app,
        SpaceServiceAccount {
            id: 0,
            space_id: SpaceNumber(1),
            name: Label("runner".into()),
        }
        .into(),
    )?;
    let plain = entity_writes(files::create_plain_value(
        SpaceNumber(1),
        FileName("label".into()),
        None,
        "demo".into(),
    ));
    app_request(app, alice, 41, Exchange::Write(plain))?;
    app_request(app, alice, 65, protected(app, alice, "token", b"value")?)?;
    app_request(
        app,
        alice,
        66,
        protected(app, alice, "registry", b"credential")?,
    )?;
    let credential = SecretRef {
        secret_id: 4,
        version: PositiveU32(1),
    };
    create(
        app,
        Source {
            credential: Some(credential.clone()),
            ..source()
        }
        .into(),
    )?;
    let secret = SecretRef {
        secret_id: 3,
        version: PositiveU32(1),
    };
    let plain = PlainValueRef {
        plain_value_id: 1,
        version: PositiveU32(1),
    };
    let mut d = deployment();
    d.unredacted.spec.as_container_mut().service_account = Some(ServiceAccountRef::space(1));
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
    create(app, d.into())?;
    let peer = app.connect_member(*A, 1)?;
    let current = position(app, *A)?;
    let recipient = custody::Recipient::new().unwrap();
    let inputs = |secret: SecretRef| {
        let mut request = recipient.request(datamodel::protocols::ReleaseContext {
            requester: datamodel::protocols::Requester::Node,
            instance_id: None,
            purpose: datamodel::protocols::ReleasePurpose::RuntimeInput,
            control_head: current.control_head,
            ..reveal_context(secret.clone(), 1)
        });
        signer.sign_release(&mut request).unwrap();
        Exchange::Node(NodeRequest::RuntimeInputs(
            datamodel::protocols::InputRequest {
                refs: datamodel::protocols::RuntimeInputRefs {
                    secrets: vec![secret.clone()],
                    plain_values: vec![plain.clone()],
                },
                requests: vec![request],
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
    // The principal of the leader is the author of both contributions.
    let leader = leader_principal();
    assert_eq!(
        (v.custodian.author, v.leader.as_ref().map(|c| c.author)),
        (leader, Some(leader))
    );
    let signed = signed_in(&current.state);
    assert_eq!(
        recipient.decrypt(release.context, *v, signed).unwrap(),
        b"value"
    );
    assert_eq!(values.plain_values[0].value, "demo");
    // The source credential is available only through a signed fetch for
    // this assignment, independently of its ordinary runtime inputs.
    assert!(matches!(
        app_request(app, peer, 4, inputs(credential.clone())),
        Err(Error::Denied)
    ));
    let fetch = |id| {
        let mut request = recipient.request(datamodel::protocols::ReleaseContext {
            requester: datamodel::protocols::Requester::Node,
            instance_id: Some(id),
            purpose: datamodel::protocols::ReleasePurpose::SourceFetch,
            control_head: current.control_head,
            ..reveal_context(credential.clone(), 1)
        });
        signer.sign_release(&mut request).unwrap();
        Exchange::Node(NodeRequest::SourceCredential(Box::new(request)))
    };
    assert!(matches!(
        app_request(app, peer, 5, fetch(3)),
        Err(Error::Denied)
    ));
    let Reply::SourceCredential(release) = app_request(app, peer, 6, fetch(2))? else {
        panic!()
    };
    let datamodel::protocols::InputReleaseReleased::CustodialRelease(parts) = release.released
    else {
        panic!()
    };
    assert_eq!(
        recipient
            .decrypt(release.context, *parts, signed_in(&current.state))
            .unwrap(),
        b"credential"
    );
    // The leader owns the initial pair and cannot enrol as a sibling.
    let entitlement = control::entitlement(&current.state, leader).unwrap();
    let (_, join) = join_request(
        &seed,
        current.control_head,
        leader,
        entitlement.value.id,
        2,
        CustodySuite::Tdh2a,
    );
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
    let local = open_workload(app, peer, &signer, 2, ServiceAccountRef::space(1))?;
    create(
        app,
        ClusterServiceAccount {
            id: 0,
            name: Label("runner".into()),
        }
        .into(),
    )?;
    let mut second = deployment();
    second.unredacted.name = DeploymentName("second".into());
    second.unredacted.spec.as_container_mut().service_account = Some(ServiceAccountRef::cluster(1));
    create(app, second.into())?;
    let cluster = open_workload(app, peer, &signer, 3, ServiceAccountRef::cluster(1))?;

    // A snapshot is sent individually, then later blocks are grouped by
    // principal. Equal numeric IDs must remain independent on both paths.
    for (connection, own, other) in [
        (local, vec![2, 1, 11, 1], vec![1, 18, 1]),
        (cluster, vec![1, 18, 1], vec![2, 1, 11, 1]),
    ] {
        app.open(connection, ExchangeId(4), Exchange::SubscribeState)?;
        assert!(matches!(
            next_output(app),
            Output::Send {
                message: Message::Sidecars { .. },
                ..
            }
        ));
        let Reply::Following(initial) = typed_reply(
            &mut VecDeque::from([next_output(app)]),
            connection,
            ExchangeId(4),
        )?
        else {
            panic!()
        };
        let changes = &initial.core.as_ref().unwrap().changes;
        assert!(changes.iter().any(|c| c.path == own));
        assert!(!changes.iter().any(|c| c.path == other));
    }
    let renamed = ClusterServiceAccount {
        id: 1,
        name: Label("renamed".into()),
    };
    write(
        app,
        alice,
        Mutation::Update {
            entity: renamed.into(),
            version: 2,
        },
        submission::ENTITY_WRITES,
    )?;
    let Output::Send {
        connection,
        message: Message::Update { state, .. },
    } = next_output(app)
    else {
        panic!()
    };
    assert_eq!(connection, cluster);
    assert!(
        state
            .block
            .as_ref()
            .unwrap()
            .core
            .as_ref()
            .unwrap()
            .changes
            .iter()
            .any(|c| c.path == [1, 18, 1])
    );
    // The reply is a barrier after publication. A stray update to the
    // other subscriber would be delivered first.
    app_request(app, local, 5, Exchange::StateSnapshot)?;
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

fn open_workload(
    app: &mut Application,
    peer: ConnectionId,
    signer: &auth::authority::NodeSigner,
    instance_id: u64,
    account: ServiceAccountRef,
) -> Result<ConnectionId> {
    let author = account.author_kind();
    let session = InstanceSession::from(LogicalInstanceSession {
        signing_public_key: Some(
            MachineKeys::from_file(&[82 + instance_id as u8; 128])
                .unwrap()
                .signing_key()
                .public_key
                .0
                .try_into()
                .unwrap(),
        ),
        id: 0,
        node_id: 1,
        instance_id,
        service_account: account,
        secret_hash: Credential(b"proof".to_vec()).digest(),
    });
    let create = Mutation::Create(session.into());
    let mut proposal = datamodel::protocols::ProposedWrite {
        signing_context_hint: None,
        header: datamodel::protocols::ProposalHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            operation_id: submission::CREATE_INSTANCE_SESSION,
            author_time: 0,
            nonce: datamodel::protocols::ProposedWrite::fresh_nonce(),
        },
        mutations: vec![create.clone().into()],
        signature: None,
    };
    signer.sign(&mut proposal, None).unwrap();
    let op = Operation {
        signing_context_hint: None,
        header: proposal.header.into(),
        changes: vec![create.into()],
        signature: proposal.signature,
    };
    let Reply::NodeReceipt(ids) =
        app_request(app, peer, 1, Exchange::Node(NodeRequest::Write(op)))?
    else {
        panic!()
    };
    let [session_id] = ids.as_slice() else {
        panic!()
    };
    let session_id = *session_id;
    let container = app.connect(*A)?;
    let resume = |token: &[u8]| Exchange::ResumeSession(Credential(token.to_vec()));
    assert!(matches!(
        app_request(
            app,
            container,
            1,
            resume(format!("s_{session_id}.wrong").as_bytes())
        ),
        Err(Error::Denied)
    ));
    let Reply::Authenticated(identity) = app_request(
        app,
        container,
        1,
        resume(format!("s_{session_id}.proof").as_bytes()),
    )?
    else {
        panic!()
    };
    assert_eq!(identity.caller, Caller::InstanceSession(session_id));
    assert_eq!(identity.kind.author_kind(), author);
    Ok(container)
}

#[test]
fn reverse_query_reaches_a_portable_worker_client() -> Result<()> {
    use ::client::{Client, Frame, Message as External, msg};
    let dir = directory("member-wire")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let alice = admin(rt.application(0), *A)?;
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
    assert_eq!(rows.records().next().unwrap().message(), "ready");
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
    let runtime::node_subscription::Data::Projection(frame) = d.data else {
        panic!()
    };
    frame
}

fn check_rollover(name: &str, mode: NetworkingMode) -> Result<()> {
    let dir = directory(name)?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    assert!(matches!(
        app_request(app, alice, 2, Exchange::MemberSubscribe(hello())),
        Err(Error::Denied)
    ));
    create_owned_space(app, alice, 1, "workloads", 1)?;
    let mut placement = allow_nodes();
    if mode == NetworkingMode::Host {
        let NodeAccessSelectorPermissions::ExactNodePermissions(permissions) =
            &mut placement.rule.selector.permissions
        else {
            unreachable!()
        };
        permissions.permissions.push(NodePermission::UseHostNetwork);
        let grant = SpaceGrant {
            id: 0,
            space_id: SpaceNumber(1),
            name: None,
            disabled: false,
            subjects: SpaceGrantSubjects::AuthzExactUsers(AuthzExactUsers { users: vec![9] }),
            terms: SpaceGrantTerms {
                grant: SpaceGrantTermsGrant::SpaceRules(SpaceRules {
                    rules: vec![SpaceRule {
                        effect: SpaceRuleEffect::AuthzAllow(AuthzAllow {
                            delegation_allowed: false,
                        }),
                        kind: SpaceRuleKind::AuthzDeploymentRule(AuthzDeploymentRule {
                            permissions: vec![AuthzDeploymentPermission::UseHostNetwork],
                            targets: None,
                        }),
                    }],
                }),
            },
        };
        write(
            app,
            alice,
            Mutation::Create(grant.into()),
            submission::ENTITY_WRITES,
        )?;
    }
    write(
        app,
        alice,
        Mutation::Create(placement.into()),
        submission::ENTITY_WRITES,
    )?;
    write(
        app,
        alice,
        Mutation::Create(source().into()),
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
        *A,
        runtime::Peer::Member(1),
        Some("192.0.2.1".parse().unwrap()),
    )?;
    app_request(app, peer, 1, Exchange::Node(NodeRequest::IngressKey))?;
    assert!(matches!(
        app_request(app, peer, 3, Exchange::MemberSubscribe(hello()))?,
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
            running_artifact: None,
            number_of_restarts: 0,
            last_restart_at: None,
            exit_code: None,
            crash_reason: None,
            devices: vec![],
        }),
    });
    let op = Operation {
        signing_context_hint: None,
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            operation_id: submission::INSTANCE_STATUSES,
            author_time: 0,
            nonce: Some(datamodel::protocols::ProposedWrite::fresh_nonce()),
        },
        changes: vec![Mutation::Create(status.into()).into()],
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
            app_request(app, peer, 7, progress(true))?,
            Reply::Done
        ));
        assert!(matches!(
            app_request(app, peer, 9, progress(false))?,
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
    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    let observed = e.latest::<NodeObservedStatus>(1)?.unwrap().value.unwrap();
    assert_eq!(observed.redacted.remote_address, "192.0.2.1");
    e.close()?;
    Ok(())
}

#[test]
fn entity_tunnel_pairs_scoped_versions_with_redacted_history() -> Result<()> {
    use super::super::edge_tests::{recv, reply, send};
    use ::client::{Message as External, msg::ClusterSubscribe, payload as p};
    use datamodel::Record;
    use engine::series::{DEPLOYMENT, NODE, NODE_PROFILE};
    use runtime::{Peer, wire::Command};
    let dir = directory("entities-wire")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    create_owned_space(app, alice, 1, "workloads", 1)?;
    write(
        app,
        alice,
        Mutation::Create(allow_nodes().into()),
        submission::ENTITY_WRITES,
    )?;
    write(
        app,
        alice,
        Mutation::Create(source().into()),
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
    let c = app.connect(*A)?;
    let mut peer = enroll(app, c, submit(&MachineKeys::generate().unwrap(), 1))?;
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
        let mut peer = gateway.connect(*A, Peer::Member(1)).await.unwrap();
        assert!(matches!(recv(&mut peer).await, Command::SetLimit(_)));
        super::super::edge_tests::greet(&mut peer).await;
        let mut greeting = hello();
        greeting.entities = true;
        let mut stale = greeting.clone();
        stale.core_through = Some(p::CoreCursor {
            block_seq: PositiveU64(500),
            control_head: [0; 32],
        });
        send(&peer, 1, ClusterSubscribe::Hello(stale)).await;
        // The node pinned no checkpoint, so the rebase is the control
        // sequence from the founding, with the entitlement of the leader.
        let External::ClusterSubscribe(ClusterSubscribe::Rebase(control)) = reply(&mut peer, 1).await else {
            panic!()
        };
        assert!(control.checkpoint.is_none());
        assert_eq!((control.first.0, control.writes.len()), (1, 2));
        send(&peer, 3, ClusterSubscribe::Hello(greeting)).await;
        let External::ClusterSubscribe(ClusterSubscribe::Welcome(w)) = reply(&mut peer, 3).await else {
            panic!()
        };
        assert_eq!(w.mode, p::SubscriptionMode::Entities);
        assert!(matches!(
            reply(&mut peer, 3).await,
            External::ClusterSubscribe(ClusterSubscribe::Resets(_))
        ));
        let mut through = 0;
        let mut replay = projection::EntityReplay::new(1);
        let mut derived = ::client::cluster::NodeProjection::default();
        let snapshot = loop {
            match reply(&mut peer, 3).await {
                External::ClusterSubscribe(ClusterSubscribe::Replay(b)) => {
                    let frames = b.redacted_frames(through).unwrap();
                    assert_eq!(frames.last().unwrap().block_seq, b.through);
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
                External::ClusterSubscribe(ClusterSubscribe::EntitySnapshot(s)) => break s,
                _ => panic!("expected redacted replay followed by entity snapshot"),
            }
        };
        assert!(through >= w.head);
        assert_eq!(snapshot.block_seq, through);
        derived
            .apply(replay.snapshot(&snapshot).unwrap(), true)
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
        // Every version of the own node is sent. The leader reported its
        // inventory before this connection.
        let local = snapshot
            .entries
            .iter()
            .filter(|e| e.entity_type == NODE)
            .max_by_key(|e| e.version)
            .unwrap();
        assert_eq!(local.entity_id, 1);
        let mut node = Node::decode(local.payload.as_ref().unwrap()).unwrap();
        node.unredacted.operator.name = Label("renamed".into());
        update(rt.application(0), alice, &node, local.version + 1).unwrap();
        let External::ClusterSubscribe(ClusterSubscribe::EntityUpdate(u)) = reply(&mut peer, 3).await else {
            panic!()
        };
        assert_eq!(u.entities.block_seq, through + 1);
        assert_eq!(u.core.block_seq, u.entities.block_seq);
        derived.apply(replay.update(&u).unwrap(), false).unwrap();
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
        let mut other = gateway.connect(*A, Peer::Member(1)).await.unwrap();
        assert!(matches!(recv(&mut other).await, Command::SetLimit(_)));
        super::super::edge_tests::greet(&mut other).await;
        send(&other, 1, ClusterSubscribe::Hello(hello())).await;
        assert!(matches!(
            reply(&mut other, 1).await,
            External::ClusterSubscribe(ClusterSubscribe::Welcome(w)) if w.mode == p::SubscriptionMode::Projection
        ));
        assert!(matches!(
            reply(&mut other, 1).await,
            External::ClusterSubscribe(ClusterSubscribe::Resets(_))
        ));
        let External::ClusterSubscribe(ClusterSubscribe::Snapshot(frame)) = reply(&mut other, 1).await else {
            panic!()
        };
        let mut ordinary = ::client::cluster::NodeProjection::default();
        ordinary.apply(frame, true).unwrap();
        assert_eq!(derived.leaves, ordinary.leaves);
    });
    admin(rt.application(1), *A)?;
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
    let alice = admin(rt.application(0), *A)?;
    let gateway = rt.gateway();
    io_runtime().block_on(async {
        let mut first = gateway.connect(*A, Peer::Member(1)).await.unwrap();
        assert!(matches!(recv(&mut first).await, Command::SetLimit(_)));
        super::super::edge_tests::greet(&mut first).await;
        send(&first, 1, msg::ClusterSubscribe::Hello(hello())).await;
        let External::ClusterSubscribe(msg::ClusterSubscribe::Welcome(welcome)) = reply(&mut first, 1).await else {
            panic!()
        };
        assert_eq!(welcome.mode, p::SubscriptionMode::Projection);
        assert!(matches!(
            reply(&mut first, 1).await,
            External::ClusterSubscribe(msg::ClusterSubscribe::Resets(_))
        ));
        let External::ClusterSubscribe(msg::ClusterSubscribe::Snapshot(snapshot)) = reply(&mut first, 1).await else {
            panic!()
        };
        assert!(snapshot.snapshot && !snapshot.entries.is_empty());
        assert_eq!(snapshot.block_seq, welcome.head);
        // The greeting has already delivered both decisions.
        let control = snapshot.control.as_ref().unwrap();
        assert!(control.checkpoint.is_none());
        assert_eq!((control.first.0, control.writes.len()), (3, 0));
        app_request(
            rt.application(0),
            alice,
            3,
            Exchange::Write(create_space("workloads")),
        )
        .unwrap();
        let External::ClusterSubscribe(msg::ClusterSubscribe::Update(update)) = reply(&mut first, 1).await else {
            panic!()
        };
        assert!(!update.snapshot && update.control.is_none());
        assert_eq!(update.block_seq, snapshot.block_seq + 1);
        send(
            &first,
            3,
            msg::NetworkStatus::Request(p::NetworkProgress {
                applied_seq: update.block_seq,
                persisted_seq: update.block_seq,
                reconciliation_error: false,
            }),
        )
        .await;
        assert!(matches!(
            reply(&mut first, 3).await,
            External::NetworkStatus(msg::NetworkStatus::Result(_))
        ));
        let mut second = gateway
            .connect_from(*A, Peer::Member(1), Some("2001:db8::1".parse().unwrap()))
            .await
            .unwrap();
        assert!(matches!(recv(&mut second).await, Command::SetLimit(_)));
        super::super::edge_tests::greet(&mut second).await;
        // The cursors describe stored history. Neither authorizes access.
        let mut greeting = hello();
        greeting.core_through = Some(datamodel::protocols::CoreCursor {
            block_seq: PositiveU64(500),
            control_head: [0; 32],
        });
        greeting.full_through = Some(datamodel::control::BlockReference {
            block_seq: 1000,
            write_seq: 1200,
            core_head_hash: [0; 32],
            reported_head_hash: [0; 32],
        });
        send(&second, 1, msg::ClusterSubscribe::Hello(greeting)).await;
        assert!(matches!(
            reply(&mut second, 1).await,
            External::ClusterSubscribe(msg::ClusterSubscribe::Welcome(w)) if w.mode == p::SubscriptionMode::Projection
        ));
        assert!(matches!(
            reply(&mut second, 1).await,
            External::ClusterSubscribe(msg::ClusterSubscribe::Resets(_))
        ));
        let External::ClusterSubscribe(msg::ClusterSubscribe::Snapshot(replacement)) = reply(&mut second, 1).await
        else {
            panic!()
        };
        // The custodian of the leader minted the key of the space in a
        // block of its own.
        assert_eq!(replacement.block_seq, update.block_seq + 2);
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
    admin(app, *A)?;
    rt.shutdown()?;
    worker.join().unwrap();
    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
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
    // A custodian on the leader would mint the ingress key in the first turn.
    host.managed.store(true, Ordering::Relaxed);
    let (log, worker) = Log::open(&dir.0, 1 << 20)?.start(1 << 16)?;
    let mut writer = Committer::new(log.clone());
    writer.attach(
        *A,
        Engine::create(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?,
        |_, _| unreachable!(),
    )?;
    writer.run(
        *A,
        |engine| {
            found_host(engine, *A, &host, 0)?;
            // Start with the inventory current so only the connection
            // writes to the block whose sync this test stalls.
            runtime::report_inventory(engine, *A, &host.vault.current().unwrap(), 0)
        },
        |p| host.sign(*A, p),
    )?;
    writer.wait()?.unwrap();
    writer.detach(&A).close()?;
    drop(writer);
    let engine = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    let mut rt = EngineRuntime::new(log, 4.try_into().unwrap());
    rt.attach(
        TenantConfig {
            id: *A,
            engine,
            primary: Primary { node: 1, epoch: 1 },
        },
        0,
        &host,
    )?;
    rt.receive(Input {
        charge: None,
        tenant: *A,
        connection: ALICE,
        message: Incoming::MemberAuthenticated { node: 1 },
    });
    rt.receive(Input {
        charge: None,
        tenant: *A,
        connection: ALICE,
        message: Incoming::NodeConnected {
            node: 1,
            source: None,
        },
    });
    assert!(rt.run_ready(1, &host)?);
    rt.receive(request(*A, ALICE, 1, Request::MemberSubscribe(hello())));
    rt.receive(request(
        *A,
        ALICE,
        2,
        Request::NetworkStatus(datamodel::protocols::NetworkProgress {
            persisted_seq: 1,
            applied_seq: 1,
            reconciliation_error: false,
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
/// leader. A second connected holder has to obtain its material via a
/// reverse request rather than borrowing the vault of the leader.
#[test]
fn independent_custodians_compete_for_genesis_then_transfer() -> Result<()> {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        remote_acquisition(suite)?;
    }
    Ok(())
}

fn remote_acquisition(suite: CustodySuite) -> Result<()> {
    use auth::custodian::{Admission, Seat};
    use datamodel::protocols::{
        CustodySourceHolder, KeyWork, KeyWorkKind, KeyWorkMaterial, messages::AcquireCustody as M,
    };
    let dir = directory("remote-custody")?;
    let mut host = host_with(NodeKeys::new(LEADER.clone(), suite));
    host.managed.store(true, Ordering::Relaxed);
    let mut cfg = cluster::settings(":9443", false);
    cfg.unredacted.custody_suite = suite;
    host.settings = Some(cfg);
    let clock = host.time.clone();
    let (mut rt, thread) = start_for(&dir, host, true, Default::default(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let seeds = [
        MachineKeys::generate().unwrap(),
        MachineKeys::generate().unwrap(),
    ];
    let mut nodes = vec![];
    for (i, seed) in (2..).zip(&seeds) {
        let c = app.connect(*A)?;
        let mut n = enroll(app, c, submit(seed, 1))?;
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
        app_request(
            app,
            alice,
            5,
            Exchange::CustodialKey(KeyScope::Space(SpaceNumber(1)))
        ),
        Err(Error::Unavailable)
    ));
    let first = member(app, 2)?;
    let second = member(app, 3)?;
    // The admission of a node gives it no key. Nobody may hold the pending
    // keys, and a node cannot ask as the principal of another node.
    let work = |kind, principal_id| {
        [1, 3].map(|key| KeyWork {
            kind,
            principal_id,
            material: KeyWorkMaterial::CustodialKeyId(key),
        })
    };
    let founded = position(app, *A)?;
    assert_eq!(
        inventory(app, *A)?.work,
        work(KeyWorkKind::NeedsOperator, None)
    );
    let (_, borrowed) = join_request(
        &seeds[0],
        founded.control_head,
        leader_principal(),
        1,
        3,
        suite,
    );
    assert!(matches!(
        app_request(
            app,
            first,
            9,
            Exchange::Node(NodeRequest::Acquire(borrowed))
        ),
        Err(Error::Denied)
    ));
    // The root gives each node a principal with an entitlement. From that
    // decision on the keys are work of the first of them, and the nodes
    // compete with no step of an operator.
    let mut principals = vec![];
    for seed in &seeds {
        principals.push(entitle(app, *A, seed.principal_key(), all_scopes())?);
    }
    let current = position(app, *A)?;
    assert_eq!(
        inventory(app, *A)?.work,
        work(KeyWorkKind::Acquire, Some(principals[0]))
    );
    let entitled = |i: usize| {
        control::entitlement(&current.state, principals[i])
            .unwrap()
            .value
            .id
    };
    let recovery = control::custody_recipient(&current.state);
    let ask = |i: usize, key| {
        join_request(
            &seeds[i],
            current.control_head,
            principals[i],
            entitled(i),
            key,
            suite,
        )
    };
    let acquire = |i| Exchange::Node(NodeRequest::Acquire(ask(i, 3).1));
    // A request that the principal signed before the decision is stale.
    let (_, early) = join_request(
        &seeds[0],
        founded.control_head,
        principals[0],
        entitled(0),
        3,
        suite,
    );
    assert!(matches!(
        app_request(app, first, 9, Exchange::Node(NodeRequest::Acquire(early))),
        Err(Error::Stale)
    ));
    let Reply::MintOffer(old) = app_request(app, first, 10, acquire(0))? else {
        panic!("missing first offer")
    };
    assert!(matches!(
        app_request(app, second, 11, acquire(1))?,
        Reply::RetryCustody(_)
    ));
    clock.store(31_000, Ordering::Relaxed);
    let Reply::MintOffer(mint) = app_request(app, second, 12, acquire(1))? else {
        panic!("reservation did not expire")
    };
    let (_, _, stale) = auth::vault::accept_mint(
        &old,
        recovery,
        current.control_head,
        u64::from(principals[0]),
        0,
        &seeds[0].signer(),
    )
    .unwrap();
    app.send(
        first,
        ExchangeId(10),
        Continuation::Acquire(Box::new(M::ConfirmMint(stale))),
    )?;
    assert!(matches!(result(app, first, 10), Err(Error::Unavailable)));
    let (holder, ctx, proof) = auth::vault::accept_mint(
        &mint,
        recovery,
        current.control_head,
        u64::from(principals[1]),
        0,
        &seeds[1].signer(),
    )
    .unwrap();
    app.send(
        second,
        ExchangeId(12),
        Continuation::Acquire(Box::new(M::ConfirmMint(proof))),
    )?;
    let Reply::ConfirmedCustody(source) = result(app, second, 12)? else {
        panic!("missing mint receipt")
    };
    match source.holder {
        CustodySourceHolder::CustodyEntitlementId(id) => {
            assert_eq!((id, suite), (entitled(1), CustodySuite::Standard))
        }
        CustodySourceHolder::CustodianPairId(_) => assert_eq!(suite, CustodySuite::Tdh2a),
        CustodySourceHolder::LeaderAndStandbys(_) => panic!("wrong source"),
    }
    // The key is established, but there is no reported donor yet.
    assert!(matches!(
        app_request(app, first, 13, acquire(0))?,
        Reply::RetryCustody(_)
    ));
    app_request(
        app,
        second,
        14,
        inventory_report(principals[1], &seeds[1], holdings(&[(3, source)]), 31_000),
    )?;
    let (recipient, request) = ask(0, 3);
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
    assert_eq!(transfer.request, request.request);
    // The holder gives its share for the request that the principal of a
    // covering entitlement signed on the control head that the holder
    // verified, and signs the transfer as its own principal.
    let admission = Admission {
        control_head: current.control_head,
        state: &current.state,
        key: &transfer.custody,
    };
    assert!(
        auth::custodian::transfer(
            &holder,
            &transfer,
            &Admission {
                control_head: founded.control_head,
                state: &founded.state,
                key: &transfer.custody,
            },
            principals[1],
            &seeds[1].signer(),
        )
        .is_none()
    );
    let given = auth::custodian::transfer(
        &holder,
        &transfer,
        &admission,
        principals[1],
        &seeds[1].signer(),
    )
    .unwrap();
    app.respond(second, id, NodeReply::Transfer(given))?;
    let Reply::JoinOffer(offer) = result(app, first, 15)? else {
        panic!("expected offer")
    };
    let seat = Seat {
        cluster: *A,
        principal: principals[0],
        suite,
        entitlement: entitled(0),
        key: &ctx.key,
    };
    let (other, confirmation) = seat
        .join(&recipient, &request, &offer, &current.state)
        .unwrap();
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
    let system = |i| Exchange::Node(NodeRequest::Acquire(ask(i, 1).1));
    assert!(matches!(
        app_request(app, first, 16, system(0))?,
        Reply::MintOffer(_)
    ));
    app.disconnect(first)?;
    assert!(matches!(
        app_request(app, second, 17, system(1))?,
        Reply::MintOffer(_)
    ));
    rt.shutdown()?;
    thread.join().unwrap();
    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    assert!(matches!(
        e.current_key(KeyScope::Ingress),
        Err(Error::Unavailable)
    ));
    assert_eq!(e.current_key(KeyScope::Space(SpaceNumber(1)))?, ctx.key);
    let created = e.latest::<Space>(1)?.unwrap().metadata.acceptance;
    let reserved = e.version::<CustodialKey>(3, 1)?.unwrap();
    assert!(reserved.value.unwrap().public_key().is_none());
    assert_eq!(reserved.metadata.acceptance.block_seq, created.block_seq);
    let established = e.latest::<CustodialKey>(3)?.unwrap().metadata.acceptance;
    assert!(established.block_seq > created.block_seq);
    assert_eq!(
        established.write_seq,
        e.latest::<CustodialKeyRecovery>(2)?
            .unwrap()
            .metadata
            .acceptance
            .write_seq
    );
    // The leader scope and the space.
    assert_eq!(e.records::<CustodialKeyRecovery>()?.len(), 2);
    assert_eq!(
        e.records::<CustodianPair>()?.len(),
        if suite == CustodySuite::Tdh2a { 3 } else { 0 }
    );
    // The leader holds no entitlement, and each node holds by its own.
    let state = &e.control().unwrap().state;
    assert!(control::entitlement(state, leader_principal()).is_none());
    for i in 0..2 {
        assert_eq!(e.bound_node(principals[i]), Some(i as u64 + 2));
        assert_eq!(
            e.custody_pair(3, Holder::Entitlement(entitled(i)))?
                .is_some(),
            suite == CustodySuite::Tdh2a
        );
    }
    e.close()?;
    Ok(())
}

#[test]
fn a_custodian_primary_answers_a_session_reveal_without_asking_a_holder() -> Result<()> {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        session_reveal("reveal-own", suite, false, false)?;
    }
    Ok(())
}

#[test]
fn a_primary_without_custodian_material_routes_a_session_reveal_to_a_holder() -> Result<()> {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        session_reveal("reveal-remote", suite, true, false)?;
    }
    Ok(())
}

/// The mint of a managed host and the join of any other: the root decides
/// after the offer, and again once the node holds the key.
#[test]
fn a_decision_after_the_offer_costs_a_custodian_one_pass_and_later_ones_keep_its_pair() -> Result<()>
{
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        session_reveal("decided-join", suite, false, true)?;
        session_reveal("decided-mint", suite, true, true)?;
    }
    Ok(())
}

/// With `decided` a decision that touches no key lands between the offer
/// and the confirmation of the node, and another before the reveal.
fn session_reveal(name: &str, suite: CustodySuite, managed: bool, decided: bool) -> Result<()> {
    use datamodel::protocols::{ShareRole, messages::AcquireCustody as M};
    let dir = directory(name)?;
    let mut host = host_with(NodeKeys::new(LEADER.clone(), suite));
    host.managed.store(managed, Ordering::Relaxed);
    let mut cfg = cluster::settings(":9443", false);
    cfg.unredacted.custody_suite = suite;
    host.settings = Some(cfg);
    let (mut rt, thread) = start_for(&dir, host, true, Default::default(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let c = app.connect(*A)?;
    let seed = MachineKeys::generate().unwrap();
    let mut node = enroll(app, c, submit(&seed, 1))?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &node, 2)?;
    let principal = entitle(app, *A, seed.principal_key(), all_scopes())?;
    create_custody_space(app, alice, 4, "payments", 1)?;
    let worker = member(app, 2)?;
    let mut current = position(app, *A)?;
    let entitlement = control::entitlement(&current.state, principal)
        .unwrap()
        .value
        .id;
    let ask = |app: &Application, exchange, current: &control::Verified| -> Result<_> {
        let (recipient, join) = join_request(
            &seed,
            current.control_head,
            principal,
            entitlement,
            3,
            suite,
        );
        let acquire = Exchange::Node(NodeRequest::Acquire(join.clone()));
        Ok(
            match (managed, app_request(app, worker, exchange, acquire)?) {
                (true, Reply::MintOffer(offer)) => {
                    let recovery = control::custody_recipient(&current.state);
                    let (holder, _, proof) = auth::vault::accept_mint(
                        &offer,
                        recovery,
                        current.control_head,
                        u64::from(principal),
                        0,
                        &seed.signer(),
                    )
                    .unwrap();
                    (holder, M::ConfirmMint(proof))
                }
                (false, Reply::JoinOffer(offer)) => {
                    // The leader gives its own share, as the principal that leads.
                    assert_eq!(offer.transfer.sender, Some(leader_principal()));
                    let seat = auth::custodian::Seat {
                        cluster: *A,
                        principal,
                        suite,
                        entitlement,
                        key: &offer.custody.key,
                    };
                    let (holder, proof) = seat
                        .join(&recipient, &join, &offer, &current.state)
                        .unwrap();
                    (holder, M::ConfirmJoin(proof))
                }
                _ => panic!("unexpected custody offer"),
            },
        )
    };
    let unrelated = |seed: u8| {
        let key = MachineKeys::from_file(&[seed; 128])
            .unwrap()
            .principal_key();
        move |p: &mut ::client::root::Proposal<'_>| {
            p.create_principal(key);
        }
    };
    if decided {
        let (_, early) = ask(app, 9, &current)?;
        current = decide(app, *A, unrelated(41))?;
        app.send(
            worker,
            ExchangeId(9),
            Continuation::Acquire(Box::new(early)),
        )?;
        assert!(matches!(result(app, worker, 9), Err(Error::Stale)));
    }
    // The next pass gets another offer at once.
    let (holder, proof) = ask(app, 10, &current)?;
    app.send(
        worker,
        ExchangeId(10),
        Continuation::Acquire(Box::new(proof)),
    )?;
    let Reply::ConfirmedCustody(source) = result(app, worker, 10)? else {
        panic!("missing custody receipt")
    };
    app_request(
        app,
        worker,
        11,
        inventory_report(principal, &seed, holdings(&[(3, source)]), 0),
    )?;
    if decided {
        current = decide(app, *A, unrelated(42))?;
    }
    app_request(app, alice, 5, protected(app, alice, "token", b"value")?)?;
    let recipient = custody::Recipient::new().unwrap();
    let reader = issuer_reader(app)?;
    let request = issuer_release(
        app,
        reader,
        &recipient,
        SecretRef {
            secret_id: 3,
            version: PositiveU32(1),
        },
    );
    let context = request.context.clone();
    app.open(
        reader,
        ExchangeId(7),
        Exchange::RevealSecret(Box::new(request)),
    )?;
    if managed {
        let (id, query) = next_query(app, worker);
        let NodeQuery::Contribute(call) = query else {
            panic!("expected a contribution request")
        };
        assert_eq!(call.source, source);
        // The principal of the worker is the author of its contribution
        // and signs it.
        let signer = seed.signer();
        let contribution = holder
            .contribute(
                ShareRole::Custodian,
                call.source,
                principal,
                &call.request,
                &call.parts,
                |digest| signer.sign(digest).as_ref().try_into().unwrap(),
            )
            .unwrap();
        app.respond(worker, id, NodeReply::Contribution(contribution))?;
    }
    let Reply::Secret(released) = result(app, reader, 7)? else {
        panic!("missing release")
    };
    // The custodian share is of the worker where the leader holds none, and
    // the leader share of a pair is of the leader.
    let leader = leader_principal();
    let content = &released.content;
    assert_eq!(
        content.custodian.author,
        if managed { principal } else { leader }
    );
    assert_eq!(
        content.leader.as_ref().map(|c| c.author),
        (suite == CustodySuite::Tdh2a).then_some(leader)
    );
    let signed = signed_in(&current.state);
    assert_eq!(
        recipient
            .decrypt(context, released.content, signed)
            .unwrap(),
        b"value"
    );
    assert!(app.node_requests.try_recv().is_err());
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}

/// The custodian of the leader takes a key the way a custodian on a worker
/// does. It mints a pending key and joins an established one from a holder,
/// and its inventory enters the state in a report of its own node.
#[test]
fn the_custodian_of_the_leader_joins_a_key_it_lost_from_a_connected_holder() -> Result<()> {
    use auth::custodian::{Admission, Seat};
    use datamodel::protocols::{
        CustodySourceHolder, KeyRequestMaterial, ScopeShare, messages::AcquireCustody as M,
    };
    let suite = CustodySuite::Standard;
    let dir = directory("leader-join")?;
    let node_keys = NodeKeys::new(LEADER.clone(), suite);
    let shares = dir.0.join("shares");
    node_keys.attach_store(&shares)?;
    let mut host = host_with(node_keys);
    let vault = host.vault.current().unwrap();
    let mut cfg = cluster::settings(":9443", false);
    cfg.unredacted.custody_suite = suite;
    host.settings = Some(cfg);
    let (mut rt, thread) = start_for(&dir, host, true, Default::default(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let c = app.connect(*A)?;
    let seed = MachineKeys::generate().unwrap();
    let mut node = enroll(app, c, submit(&seed, 1))?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &node, 2)?;
    let principal = entitle(app, *A, seed.principal_key(), all_scopes())?;
    app_request(app, alice, 4, Exchange::Write(create_space("payments")))?;
    let worker = member(app, 2)?;
    let current = position(app, *A)?;
    let entitled = |principal| {
        control::entitlement(&current.state, principal)
            .unwrap()
            .value
            .id
    };
    let entitlement = entitled(principal);
    let (recipient, join) = join_request(
        &seed,
        current.control_head,
        principal,
        entitlement,
        3,
        suite,
    );
    let acquire = Exchange::Node(NodeRequest::Acquire(join.clone()));
    let Reply::JoinOffer(offer) = app_request(app, worker, 10, acquire)? else {
        panic!("the leader holds the key and gives it")
    };
    let seat = Seat {
        cluster: *A,
        principal,
        suite,
        entitlement,
        key: &offer.custody.key,
    };
    let (holder, proof) = seat
        .join(&recipient, &join, &offer, &current.state)
        .unwrap();
    app.send(
        worker,
        ExchangeId(10),
        Continuation::Acquire(Box::new(M::ConfirmJoin(proof))),
    )?;
    let Reply::ConfirmedCustody(source) = result(app, worker, 10)? else {
        panic!("missing join receipt")
    };
    assert_eq!(
        source.holder,
        CustodySourceHolder::CustodyEntitlementId(entitlement)
    );
    app_request(
        app,
        worker,
        11,
        inventory_report(principal, &seed, holdings(&[(3, source)]), 0),
    )?;

    // The leader loses the key. The next custody change makes it look.
    vault.retire(holder.public())?;
    app_request(app, alice, 6, Exchange::Write(create_space("billing")))?;
    let (id, query) = next_query(app, worker);
    let NodeQuery::Transfer(transfer) = query else {
        panic!("expected a custody transfer")
    };
    // The principal of the leader asks by its own entitlement, on the
    // control head in force.
    let leader = leader_principal();
    assert_eq!(transfer.request.principal_id, leader);
    assert_eq!(transfer.request.control_head, current.control_head);
    assert_eq!(
        transfer.request.material,
        KeyRequestMaterial::ScopeShare(ScopeShare {
            entitlement_id: entitled(leader),
            key_id: transfer.custody.key.id,
        })
    );
    assert_eq!(transfer.custody.key.id, 3);
    let admission = Admission {
        control_head: current.control_head,
        state: &current.state,
        key: &transfer.custody,
    };
    let given =
        auth::custodian::transfer(&holder, &transfer, &admission, principal, &seed.signer())
            .unwrap();
    app.respond(worker, id, NodeReply::Transfer(given))?;
    app_request(
        app,
        alice,
        8,
        Exchange::CustodialKey(KeyScope::Space(SpaceNumber(2))),
    )?;
    assert!(vault.share(holder.public()).is_some());
    assert!(app.node_requests.try_recv().is_err());
    rt.shutdown()?;
    thread.join().unwrap();

    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    let inventory = e
        .principal_inventory(leader_principal())?
        .unwrap()
        .0
        .unredacted
        .id;
    let leader = e.latest::<PrincipalInventory>(inventory)?.unwrap();
    let held = |n: &PrincipalInventory| n.redacted.material.private_keys.clone();
    assert_eq!(held(leader.value.as_ref().unwrap()), [1, 2, 3, 4]);
    // A mint leaves the node alone. The report of the leader follows it
    // in the same block as an event of its own.
    let minted = e.latest::<CustodialKey>(4)?.unwrap().metadata.acceptance;
    let reported = (1..=leader.metadata.authorship.version.0)
        .filter_map(|v| e.version::<PrincipalInventory>(inventory, v).unwrap())
        .find(|row| held(row.value.as_ref().unwrap()).contains(&4))
        .unwrap()
        .metadata
        .acceptance;
    assert_eq!(reported.block_seq, minted.block_seq);
    assert_eq!(reported.write_seq, minted.write_seq + 1);
    e.close()?;

    // The reports of the leader verify when the log replays.
    fs::remove_file(dir.0.join(state_file(&A)))?;
    let host = host_with(restarted(LEADER.clone(), suite, &shares));
    let (mut rt, thread) = start_for(&dir, host, false, Default::default(), &[*A])?;
    admin(rt.application(0), *A)?;
    rt.shutdown()?;
    thread.join().unwrap();
    Ok(())
}

#[test]
fn the_custodian_of_the_leader_takes_a_new_pair_for_a_share_it_lost() -> Result<()> {
    use auth::custodian::{Admission, Seat};
    use datamodel::protocols::{
        CustodySourceHolder, KeyRequestMaterial, ScopeShare, messages::AcquireCustody as M,
    };
    let suite = CustodySuite::Tdh2a;
    let dir = directory("leader-join-pair")?;
    let shares = dir.0.join("shares");
    let node_keys = NodeKeys::new(LEADER.clone(), suite);
    node_keys.attach_store(&shares)?;
    let mut host = host_with(node_keys);
    let mut cfg = cluster::settings(":9443", false);
    cfg.unredacted.custody_suite = suite;
    host.settings = Some(cfg);
    let (mut rt, thread) = start_for(&dir, host, true, Default::default(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let c = app.connect(*A)?;
    let seed = MachineKeys::generate().unwrap();
    let mut node = enroll(app, c, submit(&seed, 1))?;
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    node.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &node, 2)?;
    let principal = entitle(app, *A, seed.principal_key(), all_scopes())?;
    app_request(app, alice, 4, Exchange::Write(create_space("payments")))?;
    let worker = member(app, 2)?;
    let current = position(app, *A)?;
    let entitled = |principal| {
        control::entitlement(&current.state, principal)
            .unwrap()
            .value
            .id
    };
    let entitlement = entitled(principal);
    let (recipient, join) = join_request(
        &seed,
        current.control_head,
        principal,
        entitlement,
        3,
        suite,
    );
    let acquire = Exchange::Node(NodeRequest::Acquire(join.clone()));
    let Reply::JoinOffer(offer) = app_request(app, worker, 10, acquire)? else {
        panic!("the leader holds the key and gives it")
    };
    let seat = Seat {
        cluster: *A,
        principal,
        suite,
        entitlement,
        key: &offer.custody.key,
    };
    let (holder, proof) = seat
        .join(&recipient, &join, &offer, &current.state)
        .unwrap();
    app.send(
        worker,
        ExchangeId(10),
        Continuation::Acquire(Box::new(M::ConfirmJoin(proof))),
    )?;
    let Reply::ConfirmedCustody(source) = result(app, worker, 10)? else {
        panic!("missing join receipt")
    };
    let CustodySourceHolder::CustodianPairId(given) = source.holder else {
        panic!("a share of a pair")
    };
    app_request(
        app,
        worker,
        11,
        inventory_report(principal, &seed, holdings(&[(3, source)]), 0),
    )?;
    rt.shutdown()?;
    thread.join().unwrap();

    let leader = leader_principal();
    let own = |e: &Engine| -> Result<CustodianPair> {
        Ok(e.custody_pair(3, Holder::Entitlement(entitled(leader)))?
            .unwrap())
    };
    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    let lost = own(&e)?;
    e.close()?;
    let node_keys = restarted(LEADER.clone(), suite, &shares);
    node_keys.retire(lost.custodian_point)?;
    let host = host_with(node_keys);
    let vault = host.vault.current().unwrap();
    let clock = host.time.clone();
    let (mut rt, thread) = start_for(&dir, host, false, Default::default(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    let worker = member(app, 2)?;
    app_request(app, alice, 6, Exchange::Write(create_space("billing")))?;
    let (id, query) = next_query(app, worker);
    let NodeQuery::Transfer(transfer) = query else {
        panic!("expected a custody transfer")
    };
    assert_eq!(transfer.request.principal_id, leader);
    assert_eq!(
        transfer.request.material,
        KeyRequestMaterial::ScopeShare(ScopeShare {
            entitlement_id: entitled(leader),
            key_id: transfer.custody.key.id,
        })
    );
    assert_eq!(
        transfer.source.holder,
        CustodySourceHolder::CustodianPairId(given)
    );
    let give = |transfer: &_, position: &control::Verified| {
        let admission = Admission {
            control_head: position.control_head,
            state: &position.state,
            key: &offer.custody,
        };
        auth::custodian::transfer(&holder, transfer, &admission, principal, &seed.signer()).unwrap()
    };
    // The root decides while the donor works. The transfer for the request
    // under the earlier head completes nothing, and the custodian asks again
    // after its pause.
    let later = decide(app, *A, |p| {
        p.create_principal(MachineKeys::from_file(&[41; 128]).unwrap().principal_key());
    })?;
    app.respond(worker, id, NodeReply::Transfer(give(&transfer, &current)))?;
    assert_eq!(position(app, *A)?, later);
    clock.store(2_000, Ordering::Relaxed);
    assert_eq!(position(app, *A)?, later);
    let (id, query) = next_query(app, worker);
    let NodeQuery::Transfer(transfer) = query else {
        panic!("expected a second custody transfer")
    };
    assert_eq!(transfer.request.control_head, later.control_head);
    app.respond(worker, id, NodeReply::Transfer(give(&transfer, &later)))?;
    app_request(
        app,
        alice,
        8,
        Exchange::CustodialKey(KeyScope::Space(SpaceNumber(2))),
    )?;
    rt.shutdown()?;
    thread.join().unwrap();

    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    let taken = own(&e)?;
    assert_ne!(taken.id, lost.id);
    assert!(custody::valid_pair(
        &offer.custody,
        &taken,
        later.control_head
    ));
    assert!(vault.share(taken.custodian_point).is_some());
    assert!(vault.share(taken.leader_point).is_some());
    let stated = e.reported_material(1)?.unwrap();
    for list in [&stated.leader_shares, &stated.custodian_shares] {
        assert!(list.contains(&taken.id));
        assert!(!list.contains(&lost.id));
    }
    e.close()?;
    Ok(())
}

/// A decision may land between a request and its completion. The leader
/// checks the request again before it completes, and the principal signs
/// again on the new control head.
#[test]
fn a_key_request_under_an_old_head_is_stale_and_is_served_when_signed_again() -> Result<()> {
    use datamodel::protocols::{AcquireRequest, JoinOffer, messages::AcquireCustody as M};
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let (dir, mut rt, thread, _) = with_custody_suite("stale-request", suite)?;
        let app = rt.application(0);
        let alice = admin(app, *A)?;
        let seed = MachineKeys::generate().unwrap();
        accepted(app, alice, &seed, 1)?;
        let principal = entitle(app, *A, seed.principal_key(), all_scopes())?;
        app_request(app, alice, 4, Exchange::Write(create_space("payments")))?;
        let worker = member(app, 2)?;
        let before = position(app, *A)?;
        let entitlement = control::entitlement(&before.state, principal)
            .unwrap()
            .value
            .id;
        let ask = |position: &control::Verified| {
            join_request(
                &seed,
                position.control_head,
                principal,
                entitlement,
                3,
                suite,
            )
        };
        let acquire = |join: &AcquireRequest| Exchange::Node(NodeRequest::Acquire(join.clone()));
        let accept = |position: &control::Verified,
                      recipient: &custody::Receiver,
                      join: &AcquireRequest,
                      offer: &JoinOffer| {
            let seat = auth::custodian::Seat {
                cluster: *A,
                principal,
                suite,
                entitlement,
                key: &offer.custody.key,
            };
            let joined = seat.join(recipient, join, offer, &position.state);
            M::ConfirmJoin(joined.unwrap().1)
        };
        let (recipient, join) = ask(&before);
        let Reply::JoinOffer(offer) = app_request(app, worker, 10, acquire(&join))? else {
            panic!("the leader holds the key and gives it")
        };
        let proof = accept(&before, &recipient, &join, &offer);
        // Another principal gets an entitlement, which moves the control
        // head and leaves this one as it was.
        let other = MachineKeys::generate().unwrap();
        entitle(app, *A, other.principal_key(), all_scopes())?;
        let after = position(app, *A)?;
        assert_ne!(after.control_head, before.control_head);
        assert_eq!(
            control::entitlement(&after.state, principal),
            control::entitlement(&before.state, principal)
        );
        app.send(
            worker,
            ExchangeId(10),
            Continuation::Acquire(Box::new(proof)),
        )?;
        assert!(matches!(result(app, worker, 10), Err(Error::Stale)));
        assert!(matches!(
            app_request(app, worker, 11, acquire(&join)),
            Err(Error::Stale)
        ));
        let (recipient, join) = ask(&after);
        let Reply::JoinOffer(offer) = app_request(app, worker, 12, acquire(&join))? else {
            panic!("the request on the control head in force is served")
        };
        let proof = accept(&after, &recipient, &join, &offer);
        app.send(
            worker,
            ExchangeId(12),
            Continuation::Acquire(Box::new(proof)),
        )?;
        assert!(matches!(
            result(app, worker, 12)?,
            Reply::ConfirmedCustody(_)
        ));
        rt.shutdown()?;
        thread.join().unwrap();
        // The attempt that went stale left no pair behind.
        let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
        let of_principal = e
            .records::<CustodianPair>()?
            .into_iter()
            .filter(|pair| pair.holder() == Holder::Entitlement(entitlement))
            .count();
        assert_eq!(
            of_principal,
            if suite == CustodySuite::Tdh2a { 1 } else { 0 }
        );
        e.close()?;
    }
    Ok(())
}

/// The root narrows an entitlement. No share of a scope that it lost goes
/// to its principal any more, and what the principal held of that scope is
/// replaced: under the standard suite the scope gets a new key epoch, under
/// the threshold suite the pair of the entitlement is deleted.
#[test]
fn a_narrowed_entitlement_stops_transfers_and_the_lost_scope_rotates() -> Result<()> {
    use datamodel::protocols::messages::AcquireCustody as M;
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        let (dir, mut rt, thread, _) = with_custody_suite("narrowed", suite)?;
        let app = rt.application(0);
        let alice = admin(app, *A)?;
        let seed = MachineKeys::generate().unwrap();
        accepted(app, alice, &seed, 1)?;
        let principal = entitle(app, *A, seed.principal_key(), all_scopes())?;
        app_request(app, alice, 4, Exchange::Write(create_space("payments")))?;
        let worker = member(app, 2)?;
        let before = position(app, *A)?;
        let entitled = |principal| {
            control::entitlement(&before.state, principal)
                .unwrap()
                .value
                .id
        };
        let entitlement = entitled(principal);
        let ask = |position: &control::Verified, key| {
            join_request(
                &seed,
                position.control_head,
                principal,
                entitlement,
                key,
                suite,
            )
        };
        let (recipient, join) = ask(&before, 3);
        let acquire = Exchange::Node(NodeRequest::Acquire(join.clone()));
        let Reply::JoinOffer(offer) = app_request(app, worker, 10, acquire)? else {
            panic!("the leader holds the key and gives it")
        };
        let old = offer.custody.key.clone();
        let seat = auth::custodian::Seat {
            cluster: *A,
            principal,
            suite,
            entitlement,
            key: &old,
        };
        let (_, proof) = seat.join(&recipient, &join, &offer, &before.state).unwrap();
        app.send(
            worker,
            ExchangeId(10),
            Continuation::Acquire(Box::new(M::ConfirmJoin(proof))),
        )?;
        assert!(matches!(
            result(app, worker, 10)?,
            Reply::ConfirmedCustody(_)
        ));

        let ingress = ExactScope {
            scope: KeyScope::Ingress.into(),
        };
        let after = decide(app, *A, |proposal| {
            let selectors = vec![CustodyEntitlementSelectors::ExactScope(ingress)];
            proposal.set_entitlement(principal, selectors);
        })?;
        assert_eq!(
            control::entitlement(&after.state, principal)
                .unwrap()
                .value
                .id,
            entitlement
        );
        // The entitlement covers ingress alone now. A request for the key
        // of the space is refused on the control head in force as on the
        // earlier one, and a request for the key of ingress is served.
        let acquire = |position: &control::Verified, key| {
            Exchange::Node(NodeRequest::Acquire(ask(position, key).1))
        };
        assert!(matches!(
            app_request(app, worker, 11, acquire(&after, 3)),
            Err(Error::Denied)
        ));
        assert!(matches!(
            app_request(app, worker, 12, acquire(&before, 3)),
            Err(Error::Stale)
        ));
        assert!(matches!(
            app_request(app, worker, 13, acquire(&after, 1))?,
            Reply::JoinOffer(_)
        ));
        // The custodian of the leader establishes the next epoch of the
        // key of the space, which the principal does not get either.
        let space = KeyScope::Space(SpaceNumber(1));
        let Reply::CustodialKey(current) =
            app_request(app, alice, 6, Exchange::CustodialKey(space))?
        else {
            panic!()
        };
        if suite == CustodySuite::Standard {
            assert_eq!(current.key.epoch.0, old.epoch.0 + 1);
            assert_ne!(current.key.public_key(), old.public_key());
            assert!(matches!(
                app_request(app, worker, 14, acquire(&after, current.key.id)),
                Err(Error::Denied)
            ));
        } else {
            assert_eq!(current.key, old);
        }
        rt.shutdown()?;
        thread.join().unwrap();
        let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
        assert_eq!(e.current_key(space)?, current.key);
        let leader = Holder::Entitlement(entitled(leader_principal()));
        if suite == CustodySuite::Tdh2a {
            assert!(
                e.custody_pair(3, Holder::Entitlement(entitlement))?
                    .is_none()
            );
            assert!(e.custody_pair(3, leader)?.is_some());
        }
        e.close()?;
    }
    Ok(())
}

/// The root replaces the keys of both wrapping recipients in one decision.
/// The leader asks the node that alone holds the key of a space for its
/// copy and makes the copies of the keys of its own principal and of its
/// guard key. Every copy is current after that. Under the threshold suite
/// the copy of the node holds its share of the pair beside the leader
/// share that the leader sealed for the request.
#[test]
fn rotated_recipients_lead_to_copies_by_every_holder_and_of_the_guard_key() -> Result<()> {
    for suite in [CustodySuite::Standard, CustodySuite::Tdh2a] {
        rotated_recipients(suite)?;
    }
    Ok(())
}

/// The inventory once the reconciler of the leader has reached a state.
fn settled(
    app: &mut Application,
    reached: impl Fn(&datamodel::protocols::RecoveryInventory) -> bool,
) -> Result<Box<datamodel::protocols::RecoveryInventory>> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let found = inventory(app, *A)?;
        if reached(&found) {
            return Ok(found);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the reconciler did not settle: {:?} {:?}",
            found.work,
            found.coverage
        );
        thread::sleep(Duration::from_millis(50));
    }
}

fn rotated_recipients(suite: CustodySuite) -> Result<()> {
    use ::client::root::Purpose;
    use datamodel::{
        entities::core::{CustodialKeyRecovery, CustodianPairHolder, ShareProof},
        partitions::{
            redacted::CustodialKeyRecoveryMaterial as Sealed,
            unredacted::CustodialKeyRecoveryMaterial as Points,
        },
        protocols::{
            CustodySourceHolder as By, KeyWork, KeyWorkKind, KeyWorkMaterial,
            messages::AcquireCustody as M,
        },
        wire::OperationErrorRejection as Refused,
    };
    let dir = directory("rotated-recipients")?;
    let mut host = host_with(NodeKeys::new(LEADER.clone(), suite));
    host.managed.store(true, Ordering::Relaxed);
    let mut cfg = cluster::settings(":9443", false);
    cfg.unredacted.custody_suite = suite;
    host.settings = Some(cfg);
    let clock = host.time.clone();
    let (mut rt, thread) = start_for(&dir, host, true, Default::default(), &[*A])?;
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    let seed = MachineKeys::generate().unwrap();
    accepted(app, alice, &seed, 1)?;
    // The leader holds the key of ingress and the node the keys of the
    // spaces. The key of the leader scope is of the leader in any case.
    let ingress = ExactScope {
        scope: KeyScope::Ingress.into(),
    };
    let mut principal = 0;
    let before = decide(app, *A, |proposal| {
        proposal.set_entitlement(
            leader_principal(),
            vec![CustodyEntitlementSelectors::ExactScope(ingress)],
        );
        principal = proposal.create_principal(seed.principal_key());
        let spaces = CustodyEntitlementSelectors::AllSpaces(AllSpaces {});
        proposal.set_entitlement(principal, vec![spaces]);
    })?;
    let entitlement = control::entitlement(&before.state, principal)
        .unwrap()
        .value
        .id;
    app_request(app, alice, 4, Exchange::Write(create_space("payments")))?;
    let worker = member(app, 2)?;
    let (_, join) = join_request(&seed, before.control_head, principal, entitlement, 3, suite);
    let acquire = Exchange::Node(NodeRequest::Acquire(join));
    let Reply::MintOffer(offer) = app_request(app, worker, 10, acquire)? else {
        panic!("nobody holds the key of the space")
    };
    let signer = seed.signer();
    let (share, _, proof) = auth::vault::accept_mint(
        &offer,
        control::custody_recipient(&before.state),
        before.control_head,
        u64::from(principal),
        0,
        &signer,
    )
    .unwrap();
    app.send(
        worker,
        ExchangeId(10),
        Continuation::Acquire(Box::new(M::ConfirmMint(proof))),
    )?;
    let Reply::ConfirmedCustody(source) = result(app, worker, 10)? else {
        panic!("missing mint receipt")
    };
    // A copy takes the points of a pair and reads neither proof.
    let blank = ShareProof {
        challenge: [0; 32],
        response: [0; 32],
        second_response: None,
    };
    let pair = match source.holder {
        By::CustodyEntitlementId(id) => {
            assert_eq!((id, suite), (entitlement, CustodySuite::Standard));
            None
        }
        By::CustodianPairId(id) => Some(CustodianPair {
            id,
            key_id: 3,
            holder: CustodianPairHolder::CustodyEntitlementId(entitlement),
            custodian_point: share.public(),
            leader_point: offer.terms.leader_point.unwrap(),
            custodian_proof: blank.clone(),
            leader_proof: blank,
        }),
        By::LeaderAndStandbys(_) => panic!("wrong source"),
    };
    assert_eq!(pair.is_some(), suite == CustodySuite::Tdh2a);
    app_request(
        app,
        worker,
        11,
        inventory_report(principal, &seed, holdings(&[(3, source)]), 0),
    )?;

    // The custodian of the leader establishes the key of ingress alone.
    let established = settled(app, |found| {
        found.work.is_empty() && found.coverage.keys.len() == 3
    })?;
    let old = established.coverage.clone();
    assert_eq!(
        old.custody,
        WrappingKeyRef::from(control::custody_recipient(&before.state))
    );
    for key in &old.keys {
        assert_eq!(
            (&key.copies[..], key.current),
            (&[old.custody.clone()][..], true)
        );
    }
    let [guard] = &old.guard_keys[..] else {
        panic!("the founding established one guard version")
    };
    assert_eq!(
        (&guard.copies[..], guard.current),
        (&[old.guard.clone()][..], true)
    );

    let rotated = decide(app, *A, |proposal| {
        proposal.rotate_recipient(Purpose::Custody).unwrap();
        proposal.rotate_recipient(Purpose::Guard).unwrap();
    })?;
    let recipient = control::custody_recipient(&rotated.state);
    let custody = WrappingKeyRef::from(recipient);
    let guard = WrappingKeyRef::from(control::guard_recipient(&rotated.state));
    for (new, old) in [(&custody, &old.custody), (&guard, &old.guard)] {
        assert_eq!(
            (new.recipient_id, new.version.0),
            (old.recipient_id, old.version.0 + 1)
        );
    }
    // The node signs the copy that the leader asks for, as it signs any
    // write of its own.
    let copy_for = |to, request: &datamodel::protocols::RewrapRequest| {
        let leader_share = request
            .pair
            .as_ref()
            .map(|p| p.wrapped_leader_share.clone());
        let copy = custody::recovery_copy(
            to,
            &request.custody,
            &share,
            pair.as_ref().zip(leader_share),
        );
        let mut write = datamodel::protocols::ProposedWrite {
            signing_context_hint: None,
            header: datamodel::protocols::ProposalHeader {
                author_kind: AuthorKind::ControlPrincipal,
                author: u64::from(principal),
                session: None,
                operation_id: datamodel::operation_id::cluster::REWRAP_CUSTODY,
                author_time: clock.load(Ordering::Relaxed),
                nonce: datamodel::protocols::ProposedWrite::fresh_nonce(),
            },
            mutations: vec![Mutation::Create(copy.unwrap().into()).into()],
            signature: None,
        };
        auth::authority::NodeSigner::new(*A, &seed)
            .sign(&mut write, None)
            .unwrap();
        NodeReply::Rewrap(Box::new(write))
    };
    let asked = |app: &Application| {
        let (id, NodeQuery::Rewrap(request)) = next_query(app, worker) else {
            panic!("expected a request for a copy")
        };
        assert_eq!(request.recipient, custody);
        assert_eq!(request.custody.key.id, 3);
        assert_eq!(
            request.pair.as_ref().map(|asked| asked.pair_id),
            pair.as_ref().map(|pair| pair.id)
        );
        (id, request)
    };
    let answered = |app: &Application, id| {
        let answer = app
            .node_requests
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let ServerRequest::Answer {
            connection,
            id: of,
            result,
        } = answer
        else {
            panic!("expected the answer to the copy, got {answer:?}")
        };
        assert_eq!((connection, of), (worker, id));
        result
    };
    // A copy for the version that the root replaced is refused by its
    // law. The copy stays work of the node, and the leader asks for it
    // again when the time of the first request is over.
    let (id, request) = asked(app);
    let earlier = control::custody_recipient(&before.state);
    app.respond(worker, id, copy_for(earlier, &request))?;
    let refused = answered(app, id).unwrap_err();
    assert!(matches!(refused.rejection, Refused::LawViolations(_)));
    let waiting = settled(app, |found| found.work.len() == 1)?;
    assert_eq!(
        waiting.work,
        [KeyWork {
            kind: KeyWorkKind::RewrapCustody,
            principal_id: Some(principal),
            material: KeyWorkMaterial::CustodialKeyId(3),
        }]
    );
    assert!(app.node_requests.try_recv().is_err());
    clock.store(31_000, Ordering::Relaxed);
    inventory(app, *A)?;
    let (id, request) = asked(app);
    app.respond(worker, id, copy_for(recipient, &request))?;
    assert_eq!(answered(app, id).unwrap().entity_ids.len(), 1);

    let after = settled(app, |found| {
        let c = &found.coverage;
        c.keys.iter().all(|key| key.current) && c.guard_keys.iter().all(|key| key.current)
    })?;
    assert!(after.work.is_empty());
    assert_eq!(
        (&after.coverage.custody, &after.coverage.guard),
        (&custody, &guard)
    );
    assert_eq!(after.coverage.keys.len(), 3);
    for key in &after.coverage.keys {
        assert_eq!(key.copies, [old.custody.clone(), custody.clone()]);
    }
    let [covered] = &after.coverage.guard_keys[..] else {
        panic!("the rotation of a recipient makes no guard version")
    };
    assert_eq!(covered.copies, [old.guard.clone(), guard]);
    assert!(app.node_requests.try_recv().is_err());
    rt.shutdown()?;
    thread.join().unwrap();

    let e = Engine::open(dir.0.join(state_file(&A)), PageSize::new(16384).unwrap())?;
    assert!(e.key_work()?.0.is_empty());
    let copies = e.records::<CustodialKeyRecovery>()?;
    let of_space = |copy: &&CustodialKeyRecovery| {
        copy.unredacted.key_id == 3 && copy.unredacted.recipient == custody
    };
    let [copy] = &copies.iter().filter(of_space).collect::<Vec<_>>()[..] else {
        panic!("one copy of the key of the space for the version in force")
    };
    match (&copy.redacted.material, &copy.unredacted.material) {
        (Sealed::Standard(_), Points::Standard(_)) => assert_eq!(pair, None),
        (Sealed::Threshold(shares), Points::Threshold(points)) => {
            let (pair, asked) = (pair.unwrap(), request.pair.unwrap());
            assert_eq!(
                (points.custodian_point, points.leader_point),
                (pair.custodian_point, pair.leader_point)
            );
            assert_eq!(shares.wrapped_leader_share, asked.wrapped_leader_share);
        }
        _ => panic!("the two parts of the copy are of one suite"),
    }
    e.close()?;
    Ok(())
}

#[test]
fn a_member_that_answers_with_a_malformed_message_is_closed_and_its_queries_fail_over() -> Result<()>
{
    use super::super::edge_tests::{recv, reply, send};
    use ::client::{Message as External, msg, payload as p};
    use datamodel::{codec, operation_id::cluster};
    use runtime::{Peer, wire::Command};

    let dir = directory("member-answer")?;
    let (mut rt, worker) = start(&dir, host(), true)?;
    let g = rt.gateway();
    let app = rt.application(0);
    let alice = admin(app, *A)?;
    write(
        app,
        alice,
        Mutation::Create(invite().into()),
        submission::ENTITY_WRITES,
    )?;
    let c = app.connect(*A)?;
    let mut n = enroll(app, c, submit(&MachineKeys::generate().unwrap(), 1))?;
    n.unredacted.status = NodeLifecycleStatus::MemberActive;
    n.unredacted.operator.enrolled_time = Some(1);
    update(app, alice, &n, 2)?;
    let two = member(app, 2)?;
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
    let metrics = Exchange::Observe(Observation::Metrics(MetricsQuery {
        scope: Scope::Nodes(None),
        mode: Mode::Latest,
        fields: vec![],
    }));
    let rows = |count| {
        msg::QueryLogs::Result(LogResults {
            records: vec![LogRecord::default(); count],
            ..Default::default()
        })
    };
    io_runtime().block_on(async {
        let connect = || async {
            let mut one = g.connect(*A, Peer::Member(1)).await.unwrap();
            assert!(matches!(recv(&mut one).await, Command::SetLimit(_)));
            super::super::edge_tests::greet(&mut one).await;
            send(&one, 1, msg::IngressKey::Request(p::Empty {})).await;
            reply(&mut one, 1).await;
            one
        };
        let mut one = connect().await;
        app.open(alice, ExchangeId(3), logs()).unwrap();
        app.open(alice, ExchangeId(5), metrics).unwrap();
        let mut asked = vec![];
        for _ in 0..2 {
            let Command::Send(body) = recv(&mut one).await else {
                panic!()
            };
            asked.push(protocol::Frame::decode(&body).unwrap());
        }
        let [query, other] = asked.as_slice() else {
            panic!()
        };
        assert!(matches!(query.message, External::QueryLogs(_)));
        assert!(matches!(other.message, External::QueryMetrics(_)));
        let (pending, _) = next_query(app, two);

        let mut malformed = vec![];
        codec::put_varint(&mut malformed, query.id.0);
        codec::put_varint(&mut malformed, cluster::QUERY_LOGS.into());
        let body = [(protocol::tag::QueryLogs::Result << 3 | 2) as u8, 0xff];
        codec::put_len_prefixed(&mut malformed, &body);
        one.input.reserve().await.submit(malformed.into()).unwrap();
        let closed = tokio::time::timeout(Duration::from_secs(5), one.output.recv());
        assert!(closed.await.unwrap().is_none());

        assert!(matches!(result(app, alice, 3), Err(Error::Unavailable)));
        let sample = Sample {
            source: MetricSource {
                node_id: 2,
                instance: None,
            },
            ..Default::default()
        };
        let answer = NodeReply::Metrics(datamodel::views::of(&MetricResults {
            data: MetricData::Latest(Latest {
                samples: vec![sample],
                volumes: vec![],
            }),
            warnings: vec![],
        }));
        app.respond(two, pending, answer).unwrap();
        let Ok(Reply::Metrics(merged)) = result(app, alice, 5) else {
            panic!()
        };
        assert_eq!(
            merged.warnings().collect::<Vec<_>>(),
            ["metrics unavailable on node 1"]
        );
        assert!(app_request(app, alice, 7, Exchange::Head).is_ok());

        let mut one = connect().await;
        app.open(alice, ExchangeId(9), logs()).unwrap();
        let Command::Send(body) = recv(&mut one).await else {
            panic!()
        };
        let query = protocol::Frame::decode(&body).unwrap();
        send(&one, query.id.0, rows(3)).await;
        assert!(matches!(
            result(app, alice, 9),
            Ok(Reply::DeploymentLogs(rows)) if rows.records().len() == 3
        ));
    });
    rt.shutdown()?;
    worker.join().unwrap();
    Ok(())
}

#[path = "handover.rs"]
mod handover;

#[path = "root_custody.rs"]
mod root_custody;
