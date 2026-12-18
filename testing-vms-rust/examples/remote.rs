//! Control the remote worker through the native Rust client.
use client::{payload as p, websocket};
use datamodel::{
    entities::{core::*, reported::RunningStatus},
    operations::{EntityType, Mutation},
    wire::{CoreStateLeafValue as Leaf, ReportedStateLeafValue as Report},
};
use std::{
    env, fs,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::net::TcpStream;
use tokio_rustls::rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use tokio_tungstenite::{Connector, client_async_tls_with_config};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result {
    tokio::time::timeout(Duration::from_secs(105), test()).await?
}

async fn test() -> Result {
    let web = env::var("OPD_REMOTE_WEB")?;
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(&fs::read(env::var("OPD_REMOTE_WEB_CA")?)?) {
        roots.add(cert?)?;
    }
    #[expect(deprecated, reason = "the test uses the client's ring provider")]
    let config = ClientConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let (socket, _) = client_async_tls_with_config(
        format!("wss://{web}/tunnel"),
        TcpStream::connect(&web).await?,
        None,
        Some(Connector::Rustls(Arc::new(config))),
    )
    .await?;
    let (client, driver) = websocket::attach(socket);
    tokio::spawn(driver);
    let password = env::var("OPD_REMOTE_SECRET")?;
    let name = "Remote administrator".to_owned();
    let command = env::args().nth(1).unwrap();
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    };
    if command == "invite" {
        let mut root = String::new();
        std::io::stdin().read_line(&mut root)?;
        let login = client
            .create_root_admin(p::NewAdmin {
                proof: p::RootProof {
                    root_key: root.trim().into(),
                },
                name,
                password: Some(password),
            })
            .await?;
        let key = env::var("OPD_REMOTE_INVITE")?;
        let invite = NodeInvite::from(datamodel::entities::core::LogicalNodeInvite {
            id: 0,
            label: Some(Label("remote".into())),
            link_key: key.clone(),
            uses: 0,
            max_uses: Some(PositiveU32(1)),
            expires_at: None,
            revoked_at: None,
        });
        let receipt = client
            .entity_writes(
                login
                    .session
                    .write(now(), [Mutation::Create(invite.into())]),
            )
            .await?;
        let id = receipt
            .core
            .unwrap()
            .changes
            .into_iter()
            .find_map(|c| match c.leaf?.value {
                Leaf::NodeInviteWrapper(w) => Some(w.value.unredacted.id),
                _ => None,
            })
            .ok_or("missing invite")?;
        let ca = hex::encode(client.cluster_ca_fingerprint().await?);
        println!("https://127.0.0.1:18008/node-invite/n_{id}.{key}?ca=sha256:{ca}");
        return Ok(());
    }
    let login = client
        .password_login(p::PasswordCredentials {
            username: name,
            password,
        })
        .await?;
    let mut live = client.follow_state().await?;
    assert!(
        !live.viewer.placement_nodes(1).any(|id| id == 1),
        "primary-only node offered as a workload target"
    );
    if command == "evict" {
        let Some((version, Leaf::NodeWrapper(node))) = live.viewer.edit_base(EntityType::Node, 2)
        else {
            return Err("missing remote node".into());
        };
        let mut node = node.value.clone();
        node.unredacted.status = NodeLifecycleStatus::MemberEvicted;
        // The dedicated placement holds a reference to this worker. Stop
        // the deployment, then retire it and evict its node in one
        // committed write: the stopped worker never reports the stop.
        let Some((deployment, Leaf::OptionalDeploymentWrapper(stopped))) =
            live.viewer.edit_base(EntityType::Deployment, 2)
        else {
            return Err("missing remote deployment".into());
        };
        let mut stopped = stopped.value.clone().ok_or("missing remote deployment")?;
        stopped.unredacted.scheduling.running = false;
        client
            .entity_writes(login.session.write(
                now(),
                [Mutation::Update {
                    entity: stopped.into(),
                    version: deployment + 1,
                }],
            ))
            .await?;
        client
            .entity_writes(login.session.write(
                now(),
                [
                    Mutation::Delete {
                        entity_type: EntityType::Deployment,
                        id: 2,
                        version: deployment + 2,
                    },
                    Mutation::Update {
                        entity: node.into(),
                        version: version + 1,
                    },
                ],
            ))
            .await?;
        eprintln!("Evicted node 2 while the worker was stopped");
        return Ok(());
    }
    if command == "approve" {
        let mut requested = loop {
            if let Some(Leaf::NodeWrapper(n)) = live.viewer.latest(EntityType::Node, 2) {
                break n.value.clone();
            }
            assert!(live.advance().await?);
        };
        assert_eq!(
            requested.unredacted.status,
            NodeLifecycleStatus::EnrollmentRequested
        );
        requested.unredacted.operator.name = Label("remote".into());
        requested.unredacted.operator.enrolled_time = Some(now());
        requested.unredacted.status = NodeLifecycleStatus::MemberActive;
        client
            .entity_writes(login.session.write(
                now(),
                [Mutation::Update {
                    entity: requested.into(),
                    version: 2,
                }],
            ))
            .await?;
        eprintln!("Approved the worker over the public web tunnel");
    }
    while !live.viewer.reported_leaves(&[]).any(
        |(_, leaf)| matches!(leaf,Report::NodeObservedStatus(s) if s.unredacted.node_id==2&&s.unredacted.is_connected),
    ) {
        assert!(live.advance().await?);
    }
    if command == "approve" {
        client
            .entity_writes(
                login
                    .session
                    .write(now(), [Mutation::Create(workload().into())]),
            )
            .await?;
    }
    loop {
        let instance = live
            .viewer
            .instances_for_deployment(2)
            .find(|i| i.node_id == 2 && i.state == InstanceTarget::RunServing);
        if let Some(i)=instance && live.viewer.reported_leaves(&[]).any(|(_,leaf)|matches!(leaf,Report::InstanceStatus(s) if s.unredacted.instance_id==i.id&&s.unredacted.runner.as_ref().is_some_and(|r|r.status==RunningStatus::Running))){
            eprintln!("Remote node 2 connected and running instance {}",i.id);
            break;
        }
        assert!(live.advance().await?);
    }
    if command == "verify" {
        loop {
            let logs = client
                .deployment_logs(p::LogQuery {
                    scope: p::WorkloadFilter {
                        deployment_id: Some(2),
                        node_id: Some(2),
                        version: None,
                        instance_id: None,
                        run: None,
                        component: None,
                    },
                    time: p::TimeRange {
                        start: None,
                        end: None,
                    },
                    filters: vec![],
                    limit: 100,
                    histogram_buckets: 10,
                    include_raw: true,
                    newest_first: true,
                    accept_compression: Some(p::Compression::Gzip),
                })
                .await?;
            if logs.records.iter().any(|r| r.message.contains("loadgen")) {
                println!("Received {} remote log records", logs.records.len());
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    Ok(())
}
fn workload() -> Deployment {
    Deployment::from(datamodel::entities::core::LogicalDeployment {
        id: 0,
        name: DeploymentName("loadgen".into()),
        space_id: SpaceNumber(1),
        volume_id: None,
        scheduling: Scheduling {
            running: true,
            placement: SchedulingPlacement::DedicatedNodesScheduling(DedicatedNodesScheduling {
                nodes: vec![2],
            }),
            restart_generation: 0,
        },
        spec: DeploymentSpec::ContainerSpec(ContainerSpec {
            uses_host_mounts: false,
            service_account: None,
            networking: NetworkingConfig {
                mode: NetworkingMode::Host,
                port_forwarding: vec![],
            },
            upgrade_strategy: ContainerSpecUpgradeStrategy::Recreate(Recreate {}),
            container: Container {
                source: ContainerSource::RemoteImage(RemoteImage {
                    image: NonEmptyString("127.0.0.1:5000/loadgen".into()),
                    version: Some(NonEmptyString("1".into())),
                }),
                runtime: ContainerRuntime {
                    user: None,
                    env_vars: [("LOADGEN_PORT", "18080"), ("LOADGEN_CPU_PERCENT", "5")]
                        .into_iter()
                        .map(|(key, value)| {
                            (
                                EnvKey(key.into()),
                                ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
                                    value: value.into(),
                                }),
                            )
                        })
                        .collect(),
                    override_command: vec![],
                    override_working_dir: None,
                    default_volume: ContainerRuntimeDefaultVolume::AtPath(AtPath {
                        container_path: ContainerPath("/data".into()),
                    }),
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
