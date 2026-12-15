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
        primary: false,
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
    s.resume(ack(6))?;
    let starting = json!({"instance_id":9,"runner":{"status":4}});
    let running = json!({"instance_id":9,"runner":{"status":2,"running_pid":1}});
    s.record(9, &starting)?;
    s.record(9, &starting)?;
    s.record(9, &running)?;
    assert_eq!(s.pending(9)?, vec![(7, starting), (8, running.clone())]);
    drop(s);
    let mut s = store::Store::open(&cfg, 2)?;
    s.resume(ack(7))?;
    assert_eq!(s.pending(9)?, vec![(8, running.clone())]);
    s.accepted(9, 8)?;
    s.record(9, &running)?;
    assert!(s.pending(9)?.is_empty());
    assert_eq!(s.latest(9)?, Some(running));
    Ok(())
}

fn assigned() -> Assignment {
    let env = ContainerRuntimeEnvVars::SecretEnv(SecretEnv {
        secret: SecretRef {
            secret_id: 25,
            version: PositiveU32(3),
        },
    });
    let container = ContainerSpec {
        source: ContainerSpecSource::RemoteImage(RemoteImage {
            image: NonEmptyString("alpine".into()),
            version: Some(NonEmptyString("3.21".into())),
        }),
        upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
        runtime: ContainerRuntime {
            user: None,
            env_vars: BTreeMap::from([(EnvKey("TOKEN".into()), env)]),
            override_command: vec!["sleep".into(), "30".into()],
            override_working_dir: None,
            default_volume: DefaultVolumeMount {
                container_path: String::new(),
                disabled: true,
            },
            cross_deployment_mounts: vec![],
            host_mounts: vec![],
            asset_mounts: vec![],
            dev_shm_size_kb: None,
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
        config: Deployment {
            id: 12,
            name: NonEmptyString("api".into()),
            space_id: SpaceNumber(1),
            volume_id: None,
            spec: DeploymentSpec {
                workload: DeploymentSpecWorkload::ContainerSpec(container),
                networking: NetworkingConfig {
                    mode: NetworkingMode::Virtual,
                    port_forwarding: vec![],
                    ingress: vec![],
                },
                service_account: Some(77),
            },
            scheduling: Scheduling {
                running: true,
                restart_generation: 2,
                placement: SchedulingPlacement::DedicatedNodesScheduling(
                    DedicatedNodesScheduling { nodes: vec![2] },
                ),
            },
        },
    }
}

// This fixture is consumed by TestRustProjection in the Go child.
#[test]
fn rust_projection_matches_reconciler_fixture() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cfg = config(&dir);
    let s = store::Store::open(&cfg, 2)?;
    let logs = worker_logs::Store::open(&cfg.data, 2)?;
    let peer = |n| PeerNode {
        underlay_address: Some(PeerNodeUnderlayAddress::IPv4Address(IPv4Address {
            octets: [10, 0, 0, n],
        })),
        wg_public_key: openssl::base64::encode_block(&[n; 32]),
        wg_listen_port: Port(51820),
    };
    let node = Node {
        id: 2,
        status: NodeLifecycleStatus::MemberNormal,
        operator: NodeOperator {
            name: Label("worker".into()),
            roles: vec![NodeRole::Secondary],
            enrolled_time: Some(100),
        },
        reported: NodeReported {
            identifier: "worker-key".into(),
            underlay_address: enrollment::underlay(IpAddr::from([10, 0, 0, 2])),
            wg_public_key: peer(2).wg_public_key,
            host_addresses: vec![],
            architecture: Some(CpuArchitecture::Arm64),
            capacity: None,
            agent: None,
        },
        profile: None,
        invite: None,
        software: None,
    };
    let projection = NodeProjection {
        block_seq: 19,
        leaves: BTreeMap::from([
            (
                vec![2],
                ClusterULA {
                    ula_prefix: [0xfd, 1, 2, 3, 4, 5],
                }
                .encoded(),
            ),
            (vec![3, 2, 4, 9], assigned().encode_leaf()),
            (
                vec![3, 2, 5],
                vec![LiveDeployment {
                    deployment_id: 12,
                    volume_id: 42,
                }]
                .encoded(),
            ),
            (
                vec![3, 2, 7],
                SelfNode {
                    peer_node: peer(2),
                    ingress_publish: vec![IngressPublish {
                        address: None,
                        port: Port(443),
                    }],
                }
                .encoded(),
            ),
            (vec![3, 2, 8], NodeEntityLeaf { node, version: 2 }.encoded()),
            (
                vec![4, 4, 1, 1],
                Peer {
                    node_id: 1,
                    peer_node: peer(1),
                }
                .encode_leaf(),
            ),
            (vec![5, 1, 13, 5, 0, 1], vec![]),
            (
                vec![6, 1, 13],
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
    let mut live = desired::build(&projection, &api, &s, &logs)?;
    s.snapshot(&live)?;
    let stored = s.stored()?.unwrap();
    assert_eq!(stored["state"]["stored"], true);
    assert_eq!(stored["state"]["acme"]["live"], false);
    assert_eq!(stored["state"]["live"], serde_json::Value::Null);
    assert_eq!(stored["state"]["instances"], live["state"]["instances"]);
    live["proxy"] = "v1.0.0".into();
    let fixture = include_str!("../../../../backend/cmd/reconciler/testdata/desired.json");
    assert_eq!(live, serde_json::from_str::<serde_json::Value>(fixture)?);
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
    s.evict()?;
    assert_eq!(s.inputs()?, json!([]));
    Ok(())
}
