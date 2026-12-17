use super::*;
use client::cluster::NodeProjection;
use datamodel::{
    Record,
    entities::core::*,
    projections::*,
    wire::{ApiEndpoint, StatusWatermark, WriteStreamOpening},
};
use serde_json::json;
use std::{collections::BTreeMap, net::IpAddr};

fn config(dir: &tempfile::TempDir) -> Config {
    Config {
        data: dir.path().to_owned(),
        cluster: "primary:9443".into(),
        primary: None,
        underlay_address: None,
        web_ca: None,
        releases: None,
        invite: None,
        reconciler: "opendeploy-reconciler".into(),
        enroll_only: false,
        observe_only: false,
    }
}

#[test]
fn accepted_report_whose_reply_was_lost_is_skipped_after_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let ack = |version| WriteStreamOpening {
        node_status_version: 2,
        status_watermarks: vec![StatusWatermark {
            instance_id: 9,
            version,
        }],
    };
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(ack(6));
    let starting = json!({"instance_id":9,"runner":{"status":4}});
    let running = json!({"instance_id":9,"runner":{"status":2,"running_pid":1}});
    s.record(9, &starting)?;
    s.record(9, &starting)?;
    s.record(9, &running)?;
    assert_eq!(s.pending(9)?, vec![(7, starting), (8, running.clone())]);
    drop(s);
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(ack(7));
    assert_eq!(s.pending(9)?, vec![(8, running.clone())]);
    s.accepted(9, 8);
    assert_eq!(
        s.db.keys(worker_store::series::REPORTS, &9u64.to_be_bytes())?
            .len(),
        2
    );
    s.record(9, &running)?;
    assert!(s.pending(9)?.is_empty());
    assert_eq!(s.latest(9)?, Some(running.clone()));
    s.resume(ack(15));
    s.record(9, &running)?;
    assert_eq!(s.pending(9)?, vec![(16, running)]);
    Ok(())
}

fn proxy() -> serde_json::Value {
    json!({
        "version": "v1.0.0",
        "sha256": "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=",
        "binary": "/var/lib/opendeploy/proxy/v1.0.0",
    })
}

fn assigned() -> Assignment {
    let env = ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 });
    let container = Container {
        source: ContainerSource::RemoteImage(RemoteImage {
            image: NonEmptyString("alpine".into()),
            version: Some(NonEmptyString("3.21".into())),
        }),
        runtime: ContainerRuntime {
            user: None,
            env_vars: BTreeMap::from([(EnvKey("TOKEN".into()), env)]),
            override_command: vec!["sleep".into(), "30".into()],
            override_working_dir: None,
            default_volume: ContainerRuntimeDefaultVolume::NoVolume(NoVolume {}),
            cross_deployment_mounts: vec![],
            host_mounts: vec![],
            asset_mounts: vec![],
            dev_shm_size_bytes: None,
            file_descriptor_limit: None,
            resources: None,
        },
    };
    Assignment {
        instance_id: 9,
        instance: Instance {
            id: 9,
            node_id: 2,
            instance_ordinal: 0,
            state: InstanceTarget::RunServing,
            deployment: DeploymentRef {
                deployment_id: 12,
                version: PositiveU32(5),
            },
            pending_resource: None,
            ending: None,
        },
        config: Deployment::from(LogicalDeployment {
            id: 12,
            name: DeploymentName("api".into()),
            space_id: SpaceNumber(1),
            volume_id: None,
            spec: DeploymentSpec::ContainerSpec(ContainerSpec {
                uses_host_mounts: false,
                container,
                upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
                networking: NetworkingConfig {
                    mode: NetworkingMode::Virtual,
                    port_forwarding: vec![],
                },
                service_account: Some(77),
            }),
            scheduling: Scheduling {
                running: true,
                restart_generation: 2,
                placement: SchedulingPlacement::DedicatedNodesScheduling(
                    DedicatedNodesScheduling { nodes: vec![2] },
                ),
            },
            dependencies: DeploymentDependencies {
                secrets: vec![SecretRef {
                    secret_id: 25,
                    version: PositiveU32(3),
                }],
                ..Default::default()
            },
        }),
    }
}

fn worker_node() -> Node {
    Node::from(LogicalNode {
        signing_public_key: NonEmptyBytes(vec![1; 32]),
        id: 2,
        status: NodeLifecycleStatus::MemberActive,
        operator: NodeOperator {
            name: Label("worker".into()),
            enrolled_time: Some(100),
        },
        reported: NodeReported {
            key_material: None,
            identifier: "worker-key".into(),
            underlay_address: enrollment::underlay(IpAddr::from([10, 0, 0, 2])),
            wg_public_key: openssl::base64::encode_block(&[2; 32]),
            host_addresses: vec![],
            architecture: Some(CpuArchitecture::Arm64),
            capacity: None,
            release: None,
        },
        profile: None,
        invite: None,
        release: None,
        capabilities: NodeCapabilities::of(true),
    })
}

#[test]
fn assignment_resolves_shared_slots_and_rejects_an_unused_pin() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let store = store::Store::open(&cfg, 2)?;
    let logs = worker_logs::Store::new(&cfg.data, 2, store.db.clone())?;
    let api = ApiEndpoint {
        scheme: "https".into(),
        host: "example.org".into(),
        port: 443,
        ca_pem: String::new(),
    };
    let mut a = assigned();
    let deps = &mut a.config.unredacted.dependencies;
    deps.addresses.push(DeploymentAddress {
        deployment_id: 75,
        space_id: SpaceNumber(1),
    });
    deps.volumes.push(DeploymentVolume { deployment_id: 76 });
    deps.assets.push(AssetRef {
        asset_id: 77,
        version: PositiveU32(2),
    });
    deps.plain_values.push(PlainValueRef {
        plain_value_id: 78,
        version: PositiveU32(4),
    });
    let r = &mut a.config.redacted.spec.as_container_mut().container.runtime;
    r.env_vars.extend([
        (
            EnvKey("PEER".into()),
            ContainerRuntimeEnvVars::AddressEnv(AddressEnv { address_index: 0 }),
        ),
        (
            EnvKey("FILE".into()),
            ContainerRuntimeEnvVars::AssetEnv(AssetEnv { asset_index: 0 }),
        ),
        (
            EnvKey("LABEL".into()),
            ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
                plain_value_index: 0,
            }),
        ),
    ]);
    r.asset_mounts.push(AssetMount {
        asset_index: 0,
        permission: FilePermission::ReadOnly,
        container_path: ContainerPath("/asset".into()),
    });
    r.cross_deployment_mounts.push(CrossDeploymentMount {
        volume_index: 0,
        permission: FilePermission::ReadOnly,
        container_path: ContainerPath("/peer".into()),
    });
    let projection = |a: &Assignment| NodeProjection {
        block_seq: 19,
        leaves: BTreeMap::from([
            (
                vec![1],
                ClusterULA {
                    ula_prefix: [0xfd, 1, 2, 3, 4, 5],
                }
                .encoded(),
            ),
            (vec![2, 2, 2, 9], a.encode_leaf()),
            (
                vec![2, 2, 5],
                NodeEntityLeaf {
                    node: worker_node(),
                    version: 2,
                }
                .encoded(),
            ),
        ]),
    };
    let live = desired::build(&projection(&a), &api, &store, &logs, proxy())?;
    let runtime = &live["state"]["instances"][0]["config"]["deployment"]["spec"]["workload"]["value"]
        ["container"]["runtime"];
    let env = &runtime["env_vars"];
    assert_eq!(
        env["PEER"]["value"]["address"],
        json!({"deployment_id":75,"space_id":1})
    );
    assert_eq!(
        env["LABEL"]["value"]["plain_value"]["plain_value"],
        json!({"plain_value_id":78,"version":4})
    );
    let asset = &env["FILE"]["value"]["asset"]["asset"];
    assert_eq!(asset, &json!({"asset_id":77,"version":2}));
    assert_eq!(&runtime["asset_mounts"][0]["asset"], asset);
    assert_eq!(runtime["cross_deployment_mounts"][0]["deployment_id"], 76);
    a.config.unredacted.dependencies.secrets.push(SecretRef {
        secret_id: 80,
        version: PositiveU32(1),
    });
    assert_eq!(
        desired::build(&projection(&a), &api, &store, &logs, proxy())
            .unwrap_err()
            .to_string(),
        "invalid deployment dependency declaration"
    );
    Ok(())
}

// This fixture is consumed by TestRustProjection in the Go child.
#[test]
fn rust_projection_matches_reconciler_fixture() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let s = store::Store::open(&cfg, 2)?;
    let logs = worker_logs::Store::new(&cfg.data, 2, s.db.clone())?;
    let peer = |n| PeerNode {
        underlay_address: Some(PeerNodeUnderlayAddress::IPv4Address(IPv4Address {
            octets: [10, 0, 0, n],
        })),
        wg_public_key: openssl::base64::encode_block(&[n; 32]),
        wg_listen_port: Port(51820),
    };
    let node = worker_node();
    let local = |ports: &[u32]| {
        SelfNode {
            peer_node: peer(2),
            ingress_publish: ports
                .iter()
                .map(|&p| IngressPublish {
                    address: None,
                    port: Port(p),
                })
                .collect(),
        }
        .encoded()
    };
    let mut projection = NodeProjection {
        block_seq: 19,
        leaves: BTreeMap::from([
            (
                vec![1],
                ClusterULA {
                    ula_prefix: [0xfd, 1, 2, 3, 4, 5],
                }
                .encoded(),
            ),
            (vec![2, 2, 2, 9], assigned().encode_leaf()),
            (
                vec![2, 2, 3],
                vec![LiveDeployment {
                    deployment_id: 12,
                    volume_id: 42,
                }]
                .encoded(),
            ),
            (vec![2, 2, 4], local(&[80, 443])),
            (vec![2, 2, 5], NodeEntityLeaf { node, version: 2 }.encoded()),
            (
                vec![2, 2, 7, 11],
                NodeIngress {
                    version: 6,
                    ingress: Ingress {
                        id: 11,
                        hostname: Hostname("cache.example.org".into()),
                        listen: vec![],
                        config: IngressConfig::HttpsConfig(HttpsConfig {
                            cert_source: Some(HttpsConfigCertSource::SecretCertSource(
                                SecretCertSource {
                                    secret: SecretRef {
                                        secret_id: 27,
                                        version: PositiveU32(2),
                                    },
                                },
                            )),
                            routes: [("/", 8080), ("/api", 9090)]
                                .into_iter()
                                .map(|(path, port)| HttpsRoute {
                                    path_prefix: path.into(),
                                    target: IngressTarget {
                                        deployment_id: 13,
                                        container_port: Port(port),
                                    },
                                    strip_prefix: path != "/",
                                    backend_protocol: HttpBackendProtocol::Http1,
                                    max_request_body_bytes: Some(PositiveU64(2048)),
                                    flush_interval_ms: Some(PositiveU32(15)),
                                })
                                .collect(),
                        }),
                    },
                }
                .encoded(),
            ),
            (
                vec![3, 1, 1, 1],
                Peer {
                    node_id: 1,
                    peer_node: peer(1),
                }
                .encode_leaf(),
            ),
            (vec![4, 1, 13, 3, 0, 1], vec![]),
            (
                vec![5, 1, 13],
                DnsService {
                    deployment_id: 13,
                    name: "cache".into(),
                    ordinals: vec![0],
                }
                .encode_leaf(),
            ),
        ]),
    };
    let api = ApiEndpoint {
        scheme: "https".into(),
        host: "example.org".into(),
        port: 443,
        ca_pem: String::new(),
    };
    let live = desired::build(&projection, &api, &s, &logs, proxy())?;
    s.snapshot(&live)?;
    let stored = s.stored(proxy())?.unwrap();
    assert_eq!(stored["proxy"], proxy());
    assert_eq!(stored["state"]["stored"], true);
    assert_eq!(stored["state"]["acme"]["live"], false);
    assert_eq!(stored["state"]["live"], serde_json::Value::Null);
    assert_eq!(stored["state"]["instances"], live["state"]["instances"]);
    assert_eq!(stored["state"]["ingress"], live["state"]["ingress"]);
    let fixture = include_str!("../../../reconciler/cmd/reconciler/testdata/desired.json");
    assert_eq!(live, serde_json::from_str::<serde_json::Value>(fixture)?);
    let path = vec![2, 2, 7, 11];
    let mut next = NodeIngress::decode(&projection.leaves[&path]).unwrap();
    next.version += 1;
    next.ingress.config = IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
        host_port: Some(Port(443)),
        target: IngressTarget {
            deployment_id: 13,
            container_port: Port(5432),
        },
    });
    projection.block_seq += 1;
    projection.leaves.insert(path.clone(), next.encoded());
    assert!(desired::build(&projection, &api, &s, &logs, proxy()).is_err());
    projection.leaves.insert(vec![2, 2, 4], local(&[443]));
    let updated = desired::build(&projection, &api, &s, &logs, proxy())?;
    let published = &updated["state"]["ingress"][0];
    assert_eq!(published["version"], 7);
    assert_eq!(
        published["ingress"]["config"]["tls_passthrough"]["target"]["container_port"],
        5432
    );
    assert_eq!(updated["state"]["instances"], live["state"]["instances"]);

    // Two hostnames on the same proxy port cannot have different scopes.
    let address = IPv4Address {
        octets: [10, 0, 0, 2],
    };
    let mut host = worker_node();
    host.unredacted
        .reported
        .host_addresses
        .push(NodeReportedHostAddresses::IPv4Address(address.clone()));
    projection.leaves.insert(
        vec![2, 2, 5],
        NodeEntityLeaf {
            node: host,
            version: 3,
        }
        .encoded(),
    );
    let mut restricted = next.clone();
    restricted.ingress.id = 12;
    restricted.ingress.hostname = Hostname("private.example.org".into());
    restricted.ingress.listen = vec![IngressListen {
        node: None,
        addresses: vec![IngressListenAddresses::IPv4Prefix(IPv4Prefix {
            address: address.clone(),
            prefix_length: 32,
        })],
    }];
    let private = vec![2, 2, 7, 12];
    projection
        .leaves
        .insert(private.clone(), restricted.encoded());
    assert!(desired::build(&projection, &api, &s, &logs, proxy()).is_err());
    projection.block_seq += 1;
    projection.leaves.remove(&path);
    projection.leaves.insert(
        vec![2, 2, 4],
        SelfNode {
            peer_node: peer(2),
            ingress_publish: vec![IngressPublish {
                address: Some(IngressPublishAddress::IPv4Address(address)),
                port: Port(443),
            }],
        }
        .encoded(),
    );
    desired::build(&projection, &api, &s, &logs, proxy())?;
    projection.leaves.remove(&private);
    projection.leaves.insert(vec![2, 2, 4], local(&[]));
    let withdrawn = desired::build(&projection, &api, &s, &logs, proxy())?;
    assert_eq!(withdrawn["state"]["ingress"], json!([]));
    assert_eq!(withdrawn["state"]["instances"], live["state"]["instances"]);
    Ok(())
}

#[test]
fn sealed_inputs_are_keyed_by_kind_id_and_version_and_removed_on_eviction() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let s = store::Store::open(&cfg, 2)?;
    let row = |kind, version| json!({"Kind":kind,"RefID":25,"RefVersion":version,"Nonce":"YWJj","Ciphertext":"eHl6"});
    s.save_input(&row(1, 3))?;
    s.save_input(&row(2, 3))?;
    s.save_input(&row(1, 4))?;
    drop(s);
    let mut s = store::Store::open(&cfg, 2)?;
    assert_eq!(s.inputs()?.as_array().unwrap().len(), 3);
    s.drop_input([1, 25, 3])?;
    let bodies = s.inputs()?;
    let rows = bodies.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&row(2, 3)) && rows.contains(&row(1, 4)));
    let logs = worker_logs::Store::new(&cfg.data, 2, s.db.clone())?;
    logs.instance(25, 11, 3, 1)?;
    s.evict()?;
    drop(logs);
    drop(s);
    let s = store::Store::open(&cfg, 2)?;
    assert!(
        s.db.get(worker_store::series::INSTANCES, &25u64.to_be_bytes())?
            .is_some()
    );
    assert_eq!(s.inputs()?, json!([]));
    Ok(())
}

fn core_frame(seq: u64) -> datamodel::wire::CoreStreamFrame {
    datamodel::wire::CoreStreamFrame {
        block_seq: seq,
        epoch: 1,
        time: 10,
        reported_head_hash: [0; 32],
        signature: vec![0],
        core_head: datamodel::block::StreamHead {
            write_seq: 1,
            hash: [1; 32],
            state_root: [2; 32],
        },
        events: vec![],
    }
}

fn batch(
    seq: u64,
    changes: Vec<datamodel::operations::Mutation>,
) -> datamodel::protocols::ReplayBatch {
    use datamodel::{
        block::*,
        protocols::{BatchFormat, ReplayBatch},
        wire::CoreEvent,
    };
    let mut frame = core_frame(seq);
    frame.events.push(CoreEvent::from_full(&WriteEvent {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            author_time: 10,
            operation_id: 0,
        },
        signature: None,
        mutations: changes.into_iter().map(Into::into).collect(),
    }));
    ReplayBatch {
        first: seq,
        format: BatchFormat::Plain,
        through: seq,
        data: vec![frame].encoded(),
    }
}

#[test]
fn redacted_core_resumes_after_reported_only_blocks_and_tracks_custodial_keys() -> Result<()> {
    use datamodel::{
        operations::Mutation as Change,
        protocols::{BatchFormat, ReplayBatch},
    };
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    store.save_replay(
        batch(
            1,
            vec![Change::Create(
                CustodialKey {
                    id: 9,
                    space_id: Some(SpaceNumber(9)),
                    epoch: PositiveU64(1),
                    state: CustodialKeyState::Established(Established {
                        public_key: [4; 32],
                    }),
                }
                .into(),
            )],
        ),
        |_| Ok(()),
    )?;
    let mut reported = ReplayBatch {
        first: 2,
        through: 4,
        format: BatchFormat::Plain,
        data: vec![],
    };
    assert!(store.save_replay(reported.clone(), |_| Ok(())).is_err());
    reported.data = (2..=4).map(core_frame).collect::<Vec<_>>().encoded();
    store.save_replay(reported.clone(), |_| Ok(()))?;
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    assert_eq!(store.core_cursor()?, 4);
    let kind = datamodel::operations::EntityType::CustodialKey;
    assert_eq!(store.custody_records::<CustodialKey>(kind)?[0].id, 9);
    assert!(store.save_replay(reported, |_| Ok(())).is_err());
    let valid = batch(
        5,
        vec![Change::Delete {
            entity_type: kind,
            id: 9,
            version: 2,
        }],
    );
    let mut duplicate = valid.clone();
    duplicate.data.extend_from_slice(&valid.data);
    assert!(store.save_replay(duplicate, |_| Ok(())).is_err());
    let mut gap = valid.clone();
    gap.first = 6;
    gap.through = 6;
    gap.data.clear();
    assert!(store.save_replay(gap, |_| Ok(())).is_err());
    let mut truncated = valid.clone();
    truncated.data.pop();
    assert!(store.save_replay(truncated, |_| Ok(())).is_err());
    assert_eq!(store.core_cursor()?, 4);
    assert_eq!(store.custody_records::<CustodialKey>(kind)?[0].id, 9);
    store.save_replay(valid, |_| Ok(()))?;
    assert!(store.custody_records::<CustodialKey>(kind)?.is_empty());
    assert_eq!(store.core_cursor()?, 5);
    assert!(store.save_core(7, [core_frame(6), core_frame(8)]).is_err());
    assert!(store.save_core(7, [core_frame(6)]).is_err());
    assert_eq!(store.core_cursor()?, 5);
    store.save_core(6, [core_frame(6)])?;
    store.read_core(|_| Ok(()))?;
    let mut tx = worker_store::Batch::default();
    tx.delete(worker_store::series::CORE, 3u64.to_be_bytes());
    store.db.commit(tx)?;
    assert!(store.read_core(|_| Ok(())).is_err());
    Ok(())
}

#[test]
fn projection_controls_survive_reconnect_and_reject_a_fork() -> Result<()> {
    use auth::{credentials::Credential, vault::replication::ReplicaMachine};
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let root = ReplicaMachine::from_machine(Credential(vec![42; 32]));
    let leader = ReplicaMachine::from_machine(Credential(vec![7; 32]));
    let signed = |statement: ControlStatement| ControlRecord {
        id: statement.sequence.0,
        signatures: vec![ControlSignature {
            signer: ControlSignatureSigner::ControlRootSigner(ControlRootSigner {}),
            signature: root.sign(&statement.digest()),
        }],
        statement,
    };
    let mut s = ControlStatement {
        sequence: PositiveU64(1),
        parent: ControlStatementParent::ControlGenesis(ControlGenesis {
            nonce: [1; 32],
            root_commitment: [0; 32],
        }),
        leader: ControlMember {
            node_id: 7,
            signing_public_key: leader.public_key(),
        },
        standbys: vec![],
        policy: ControlPolicy {
            write_trust: datamodel::entities::core::WriteTrust::VerifiedWrites,
            root_signing_public_key: root.public_key(),
            authorities: vec![],
            promotion_quorum: None,
        },
    };
    let first = signed(s.clone());
    let mut store = store::Store::open(&cfg, 2)?;
    store.save_control(std::slice::from_ref(&first), true)?;
    s.parent = ControlStatementParent::ControlSuccessor(ControlSuccessor {
        previous_hash: s.digest(),
        resume_from: BlockReference {
            epoch: PositiveU64(1),
            block_seq: PositiveU64(10),
            core_head_hash: [4; 32],
            reported_head_hash: [5; 32],
        },
    });
    s.sequence.0 = 2;
    let second = signed(s.clone());
    let mut bad = second.clone();
    bad.signatures[0].signature.0[0] ^= 1;
    assert!(store.save_control(&[bad], false).is_err());
    store.save_control(std::slice::from_ref(&second), false)?;
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    assert!(
        store
            .save_control(std::slice::from_ref(&first), true)
            .is_err()
    );
    let ControlStatementParent::ControlSuccessor(parent) = &mut s.parent else {
        unreachable!()
    };
    parent.resume_from.block_seq.0 += 1;
    assert!(
        store
            .save_control(&[first.clone(), signed(s)], true)
            .is_err()
    );
    initialize_identity(dir.path())?;
    assert_eq!(
        store.instance_signer(&cfg)?.tenant,
        first.statement.digest()
    );
    store.save_control(&[first, second], true)?;
    assert_eq!(store.core_cursor()?, 0);
    Ok(())
}

#[test]
fn worker_storage_is_exclusive_and_snapshots_respect_replay_mode() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    assert!(store::Store::open(&cfg, 2).is_err());
    store.entities = false;
    store.snapshot(&json!({}))?;
    store.record(
        0,
        &json!({"proxy":{"version":"v1.0.0","runner":{"status":2}}}),
    )?;
    drop(store);
    let mut store = store::Store::open(&cfg, 2)?;
    assert_eq!(
        store.stored(proxy())?.unwrap()["proxy"]["status"]["runner"]["status"],
        2
    );
    let changed = json!({"version":"v2.0.0"});
    assert_eq!(store.stored(changed.clone())?.unwrap()["proxy"], changed);
    store.entities = true;
    assert!(store.stored(proxy())?.is_none());
    store.snapshot(&json!({}))?;
    assert!(store.stored(proxy())?.is_some());
    Ok(())
}

#[test]
fn worker_requires_the_selected_subscription_and_every_core_frame() -> Result<()> {
    use client::{
        msg::Connect,
        payload::{NodeUpdate, SubscriptionMode::*},
    };
    use datamodel::wire::ProjectionFrame;
    use subscription::Subscription;
    let dir = tempfile::tempdir()?;
    let mut store = store::Store::open(&config(&dir), 2)?;
    let snapshot = ProjectionFrame {
        snapshot: true,
        block_seq: 1,
        entries: vec![],
        control: vec![],
    };
    store.entities = true;
    for mode in [Full, Projection, Redacted] {
        assert!(Subscription::open(&store, mode, 1).is_err());
    }
    let mut sub = Subscription::open(&store, Entities, 1)?;
    assert!(
        sub.receive(&mut store, Connect::Snapshot(snapshot.clone()))
            .is_err()
    );
    store.entities = false;
    assert!(Subscription::open(&store, Entities, 1).is_err());
    let mut sub = Subscription::open(&store, Redacted, 1)?;
    assert!(
        sub.receive(&mut store, Connect::Snapshot(snapshot.clone()))
            .is_err()
    );
    let mut initial_frame = core_frame(1);
    initial_frame.core_head.write_seq = 0;
    store.save_core(1, [initial_frame.clone()])?;
    let mut sub = Subscription::open(&store, Redacted, 1)?;
    let initial = sub.receive(&mut store, Connect::Snapshot(snapshot.clone()))?;
    assert!(initial.desired && initial.custody);
    let update = |core| {
        Connect::Update(Box::new(NodeUpdate {
            projection: ProjectionFrame {
                snapshot: false,
                block_seq: 2,
                ..snapshot.clone()
            },
            core,
        }))
    };
    assert!(sub.receive(&mut store, update(None)).is_err());
    assert!(
        sub.receive(&mut store, update(Some(core_frame(3))))
            .is_err()
    );
    assert_eq!(store.core_cursor()?, 1);
    initial_frame.block_seq = 2;
    let noop = sub.receive(&mut store, update(Some(initial_frame)))?;
    assert!(!noop.desired && !noop.custody);
    assert_eq!(sub.projection.block_seq, 2);
    assert_eq!(store.core_cursor()?, 2);
    Ok(())
}

fn verified_frame(
    seq: u64,
    previous: u64,
    writes: Vec<(u32, Vec<datamodel::operations::Mutation>)>,
) -> datamodel::wire::CoreStreamFrame {
    use datamodel::{block::*, wire::CoreEvent};
    let mut frame = core_frame(seq);
    frame.core_head.write_seq = previous + writes.len() as u64;
    for (operation_id, changes) in writes {
        frame.events.push(CoreEvent::from_full(&WriteEvent {
            header: EventHeader {
                author_kind: AuthorKind::Node,
                author: 1,
                session: None,
                author_time: 10,
                operation_id,
            },
            signature: None,
            mutations: changes.into_iter().map(Into::into).collect(),
        }));
    }
    frame
}

#[test]
fn invalid_history_cannot_advance_worker_replay_or_resume() -> Result<()> {
    use client::{
        msg::Connect,
        payload::SubscriptionMode::{Entities, Redacted},
    };
    use datamodel::{
        operation_id::client::ENTITY_WRITES,
        operations::Mutation::Create,
        protocols::{BatchFormat, ReplayBatch},
    };
    use subscription::Subscription;
    let dir = tempfile::tempdir()?;
    let mut store = store::Store::open(&config(&dir), 2)?;
    let first = verified_frame(
        1,
        0,
        vec![(
            ENTITY_WRITES,
            vec![Create(
                Space {
                    id: SpaceNumber(1),
                    name: Label("global".into()),
                }
                .into(),
            )],
        )],
    );
    let mut second = first.clone();
    second.block_seq = 2;
    second.core_head.write_seq = 2;
    let batch = ReplayBatch {
        first: 1,
        through: 2,
        format: BatchFormat::Plain,
        data: vec![first.clone(), second.clone()].encoded(),
    };
    for mode in [Redacted, Entities] {
        store.entities = mode == Entities;
        let mut sub = Subscription::open(&store, mode, 2)?;
        assert!(
            sub.receive(&mut store, Connect::Replay(batch.clone()))
                .is_err()
        );
        assert!(!sub.live);
        assert_eq!(store.core_cursor()?, 0);
    }
    // Simulate a cached prefix from before validation was introduced.
    store.save_core(2, [first, second])?;
    for mode in [Redacted, Entities] {
        store.entities = mode == Entities;
        assert!(Subscription::open(&store, mode, 2).is_err());
    }
    Ok(())
}

#[test]
fn entity_snapshot_and_atomic_updates_rebuild_the_same_desired_state_on_reconnect() -> Result<()> {
    use client::{
        msg::Connect,
        payload::{EntityEntry, EntityFrame, EntityUpdate, SubscriptionMode::Entities},
    };
    use datamodel::operations::{EntityType, Mutation::Create};
    use subscription::Subscription;
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let mut store = store::Store::open(&cfg, 2)?;
    store.entities = true;
    let mut sub = Subscription::open(&store, Entities, 1)?;
    let system = SystemConfig::from(LogicalSystemConfig {
        custody_suite: CustodySuite::Standard,
        id: SingletonId(1),
        network_ula_prefix: [253, 1, 2, 3, 4, 5],
        settings: ClusterSettings {
            retention: RetentionPolicy::forever(),
            repo: RepoSettings { github_token: None },
            assets: ClusterSettingsAssets::HostStore(HostStore {}),
            archive: ClusterSettingsArchive::ArchiveOff(ArchiveOff {}),
            auth: AuthSettings {
                require_passkey: BoolSetting {
                    value: BoolSettingValue::Bool(false),
                },
            },
            host: ClusterSettingsHost::ManagedHost(ManagedHost {}),
        },
    });
    let profile = NodeProfile::from(LogicalNodeProfile {
        id: 1,
        name: Label("worker-profile".into()),
        ssh: None,
        sudo: None,
    });
    let profile_entry = EntityEntry {
        entity_type: EntityType::NodeProfile as u32,
        entity_id: profile.unredacted.id,
        version: 1,
        payload: Some(profile.encoded()),
    };
    let mut node = worker_node();
    node.set_profile_reference(profile.unredacted.id, 1);
    node.redacted.reported.key_material = Some(KeyMaterialStatus {
        private_keys: vec![],
        custodian_shares: vec![],
        primary_shares: vec![],
        machine_slots: vec![],
    });
    let own = EntityEntry {
        entity_type: EntityType::Node as u32,
        entity_id: 2,
        version: 1,
        payload: Some(node.encoded()),
    };
    use datamodel::{
        operation_id::{SYSTEM, client as op},
        protocols::{BatchFormat, ReplayBatch},
    };
    let secret = Secret::from(LogicalSecret {
        id: 1,
        space_id: Some(SpaceNumber(1)),
        key: FileName("token".into()),
        directory_id: None,
        value: None,
        sealed: Some(SecretSealed::CustodialSealed(CustodialSealed {
            key_id: 1,
            encrypted_value: NonEmptyBytes(vec![1]),
            wrap_hash: [0; 32],
            sealed_dek_wrap: KeeperSeal {
                keeper_key_version: PositiveU32(1),
                ciphertext: NonEmptyBytes(vec![1]),
                nonce: NonEmptyBytes(vec![1]),
            },
        })),
    });
    let frame = verified_frame(
        1,
        0,
        vec![
            (SYSTEM | 15, vec![Create(system.into())]),
            (op::ENTITY_WRITES, vec![Create(profile.into())]),
            (
                SYSTEM | 9,
                vec![
                    Create(node.clone().into()),
                    Create(
                        Space {
                            id: SpaceNumber(1),
                            name: Label("global".into()),
                        }
                        .into(),
                    ),
                ],
            ),
            (op::SECRET_VALUE, vec![Create(secret.into())]),
        ],
    );
    let replay = ReplayBatch {
        first: 1,
        through: 1,
        format: BatchFormat::Plain,
        data: vec![frame].encoded(),
    };
    sub.receive(&mut store, Connect::Replay(replay))?;
    assert!(!sub.live);
    sub.receive(
        &mut store,
        Connect::EntitySnapshot(EntityFrame {
            block_seq: 1,
            entries: vec![own.clone(), profile_entry.clone()],
        }),
    )?;
    assert_eq!(desired::self_node(&sub.projection, 2)?.node, node);

    let mut assignment = assigned();
    assignment.instance_id = 2;
    assignment.instance.id = 2;
    assignment.instance.deployment.deployment_id = 2;
    assignment.config.unredacted.id = 2;
    assignment.instance.deployment.version = PositiveU32(1);
    assignment
        .config
        .unredacted
        .spec
        .as_container_mut()
        .service_account = None;
    assignment.config.unredacted.dependencies.secrets = vec![SecretRef {
        secret_id: 1,
        version: PositiveU32(1),
    }];
    let payload = EntityEntry {
        entity_type: EntityType::Deployment as u32,
        entity_id: assignment.config.unredacted.id,
        version: 1,
        payload: Some(assignment.config.encoded()),
    };
    let route = Ingress {
        id: 1,
        hostname: Hostname("api.example.org".into()),
        listen: vec![],
        config: IngressConfig::TlsPassthroughConfig(TlsPassthroughConfig {
            host_port: None,
            target: IngressTarget {
                deployment_id: assignment.config.unredacted.id,
                container_port: Port(9001),
            },
        }),
    };
    let core = verified_frame(
        2,
        4,
        vec![
            (
                op::ENTITY_WRITES,
                vec![Create(assignment.config.clone().into())],
            ),
            (SYSTEM | 2, vec![Create(assignment.instance.clone().into())]),
            (op::ENTITY_WRITES, vec![Create(route.into())]),
        ],
    );
    let pair = EntityUpdate {
        core,
        entities: EntityFrame {
            block_seq: 2,
            entries: vec![payload.clone()],
        },
    };
    let mut invalid = pair.clone();
    invalid.core.events[1].mutations[0].header.version = 3;
    let saved = sub.projection.leaves.clone();
    assert!(
        sub.receive(&mut store, Connect::EntityUpdate(Box::new(invalid)))
            .is_err()
    );
    assert_eq!(store.core_cursor()?, 1);
    assert_eq!(sub.projection.leaves, saved);
    let result = sub.receive(&mut store, Connect::EntityUpdate(Box::new(pair)))?;
    assert!(result.desired);
    assert_eq!(store.core_cursor()?, 2);
    assert_eq!(
        sub.projection.leaves[&vec![2, 2, 2, 2]],
        assignment.encode_leaf()
    );
    let previous = sub.projection.leaves.clone();
    let empty = EntityUpdate {
        core: verified_frame(3, 7, vec![]),
        entities: EntityFrame {
            block_seq: 3,
            entries: vec![],
        },
    };
    assert!(
        !sub.receive(&mut store, Connect::EntityUpdate(Box::new(empty)))?
            .desired
    );
    assert_eq!(store.core_cursor()?, 3);
    drop(store);

    let mut store = store::Store::open(&cfg, 2)?;
    store.entities = true;
    let mut resumed = Subscription::open(&store, Entities, 3)?;
    resumed.receive(
        &mut store,
        Connect::EntitySnapshot(EntityFrame {
            block_seq: 3,
            entries: vec![payload, own, profile_entry],
        }),
    )?;
    assert_eq!(resumed.projection.leaves, previous);
    let api = ApiEndpoint {
        scheme: "https".into(),
        host: "example.org".into(),
        port: 443,
        ca_pem: String::new(),
    };
    let logs = worker_logs::Store::new(&cfg.data, 2, store.db.clone())?;
    let machine = desired::build(&resumed.projection, &api, &store, &logs, proxy())?;
    let state = &machine["state"];
    assert!(state.get("profile").is_none());
    let own =
        crate::state::SelfState::resolve(&desired::self_leaves(&resumed.projection, 2)?, false)?;
    assert_eq!(own.version, 1);
    assert_eq!(
        own.profile,
        Some(InlineNodeProfile {
            ssh: None,
            sudo: None
        })
    );
    assert_eq!(state["live"]["live"][0]["deployment_id"], 2);
    assert_eq!(
        state["ingress"][0]["ingress"]["hostname"],
        "api.example.org"
    );
    let spec = &state["instances"][0]["config"]["deployment"]["spec"];
    let runtime = &spec["workload"]["value"]["container"]["runtime"];
    assert_eq!(
        runtime["env_vars"]["TOKEN"]["value"]["secret"]["secret"]["secret_id"],
        1
    );
    assert!(
        machine["network"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["dns"]["name"] == "api")
    );
    // A standalone ingress deletion needs no deployment supplement.
    let removal = datamodel::operations::Mutation::Delete {
        entity_type: EntityType::Ingress,
        id: 1,
        version: 2,
    };
    let pair = EntityUpdate {
        core: verified_frame(4, 7, vec![(op::ENTITY_WRITES, vec![removal])]),
        entities: EntityFrame {
            block_seq: 4,
            entries: vec![],
        },
    };
    assert!(
        resumed
            .receive(&mut store, Connect::EntityUpdate(Box::new(pair)))?
            .desired
    );
    let withdrawn = desired::build(&resumed.projection, &api, &store, &logs, proxy())?;
    assert_eq!(withdrawn["state"]["ingress"], json!([]));
    assert_eq!(withdrawn["state"]["instances"], state["instances"]);
    let mismatched = EntityUpdate {
        core: verified_frame(5, 8, vec![]),
        entities: EntityFrame {
            block_seq: 6,
            entries: vec![],
        },
    };
    assert!(
        resumed
            .receive(&mut store, Connect::EntityUpdate(Box::new(mismatched)))
            .is_err()
    );
    assert_eq!(store.core_cursor()?, 4);
    Ok(())
}

#[test]
fn pinned_workers_recheck_the_cache_and_reject_unsigned_history_and_downgrades() -> Result<()> {
    use client::payload::SubscriptionMode::{Entities, Projection, Redacted};
    use subscription::Subscription;
    let dir = tempfile::tempdir()?;
    let mut store = store::Store::open(&config(&dir), 2)?;
    store.entities = true;
    store.snapshot(&json!({}))?;
    store.authority = Some(engine::verifier::AuthorityPolicy {
        tenant: [7; 32],
        origin: "https://example.org".into(),
        rp_id: "example.org".into(),
        verify_invites: false,
        allow_external_keys: false,
    });
    assert!(store.stored(proxy())?.is_none());
    for mode in [Redacted, Projection] {
        assert!(Subscription::open(&store, mode, 1).is_err());
    }
    let mut unsigned = core_frame(1);
    unsigned.core_head.write_seq = 0;
    store.save_core(1, [unsigned])?;
    assert!(Subscription::open(&store, Entities, 1).is_err());
    Ok(())
}
