//! Check a real deployment through the public tunnel of the systemd VM.
#[expect(
    dead_code,
    reason = "the workload test does not invite nodes or reveal secrets"
)]
#[path = "../support/operator.rs"]
mod operator;
use client::{Client, msg, payload as p, viewer::Following};
use datamodel::{
    Record,
    authority::{ProofScheme, WriteProof},
    entities::{core::*, reported::RunningStatus},
    operation_id::client::{ENTITY_WRITES, SECRET_VALUE},
    operations::{EntityType, Mutation},
    wire::{CoreStateLeafValue as Leaf, ReportedStateLeafValue as Report},
};
use operator::Operator;
use ring::signature::Ed25519KeyPair;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

/// What the probe in the container prints: the bearer of its session and
/// the seed of the key that signs the writes of that session.
struct Instance {
    token: p::Credential,
    key: Ed25519KeyPair,
}

impl Instance {
    fn parse(line: &str) -> Result<Self> {
        let (token, seed) = line.trim().split_once(' ').ok_or("missing session key")?;
        Ok(Self {
            token: p::Credential {
                secret: token.as_bytes().to_vec(),
            },
            key: Ed25519KeyPair::from_seed_unchecked(&hex::decode(seed)?)
                .map_err(|_| "invalid session key")?,
        })
    }

    fn create(&self, session: &p::SessionInfo, space: &str) -> Result<p::ProposedWrite> {
        let space = Space {
            id: SpaceNumber(0),
            name: Label(space.into()),
        };
        let mut write = session.write(ENTITY_WRITES, now(), [Mutation::Create(space.into())]);
        let mut proof = WriteProof {
            key_id: session.session_id,
            scheme: ProofScheme::Ed25519,
            signature: vec![],
        };
        let event = write.signing_event(None).map_err(|_| "invalid proposal")?;
        let digest = proof
            .challenge(&session.cluster, &event, None)
            .map_err(|_| "invalid proposal")?;
        proof.signature = self.key.sign(&digest).as_ref().to_vec();
        write.signature = Some(NonEmptyBytes(proof.encoded()));
        Ok(write)
    }
}

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result {
    tokio::time::timeout(Duration::from_secs(95), deploy()).await?
}

async fn deploy() -> Result {
    let port = std::env::var("OPD_TUNNEL_PORT")?;
    let client = connect(&port).await?;
    let name = "Systemd operator".to_string();
    let phrase = include_str!("../testdata/systemd-operator.txt").trim();
    let mut secret = Zeroizing::new(String::new());
    std::io::stdin().read_line(&mut secret)?;
    let mode = std::env::args().nth(1).unwrap_or_default();
    let setup = mode == "setup";
    if setup {
        operator::admit(&client, &name, phrase, secret.trim()).await?;
    }
    let client = Operator::login(client, &name, phrase).await?;
    if setup {
        let account = ServiceAccount {
            id: 0,
            name: Label("session-test".into()),
        };
        let receipt = client
            .entity_writes(client.session.write(
                ENTITY_WRITES,
                now(),
                [Mutation::Create(account.into())],
            ))
            .await?;
        let id = receipt
            .core
            .unwrap()
            .changes
            .into_iter()
            .find_map(|c| match c.leaf?.value {
                Leaf::ServiceAccountWrapper(w) => Some(w.value.id),
                _ => None,
            })
            .ok_or("service account missing")?;
        let mut deployment = workload();
        deployment
            .unredacted
            .spec
            .as_container_mut()
            .service_account = Some(id);
        client
            .entity_writes(client.session.write(
                ENTITY_WRITES,
                now(),
                [Mutation::Create(deployment.into())],
            ))
            .await?;
    }
    let mut stream = client.follow_state().await?;
    let mut deployment = stream
        .viewer
        .deployments_in_space(1)
        .find(|x| x.unredacted.name.0 == "loadgen")
        .ok_or("missing loadgen")?
        .clone();
    let id = deployment.unredacted.id;
    let initial = running(&mut stream, id).await?;
    query(&client, id).await?;
    match mode.as_str() {
        "setup" => {
            let Some(Leaf::NodeWrapper(node)) = stream.viewer.latest(EntityType::Node, 1) else {
                return Err("missing local node".into());
            };
            let address = match &node.value.unredacted.reported.underlay_address {
                NodeReportedUnderlayAddress::IPv4Address(ip) => std::net::IpAddr::from(ip.octets),
                NodeReportedUnderlayAddress::IPv6Address(ip) => std::net::IpAddr::from(ip.octets),
            };
            assert_eq!(
                address,
                std::env::args()
                    .nth(2)
                    .ok_or("missing underlay address")?
                    .parse::<std::net::IpAddr>()?
            );
            println!("Local worker reported updated underlay address {address}");
            return Ok(());
        }
        "upgrade" => {
            let target = std::env::args().nth(2).ok_or("missing release")?;
            return upgrade(&client, &client.session, &mut stream, target).await;
        }
        "proxy" => {
            let target = std::env::args().nth(2).ok_or("missing release")?;
            return proxy(&client, &client.session, &mut stream, target).await;
        }
        "recreate" | "post-upgrade" => (),
        _ => return Err("expected setup, recreate, upgrade, proxy or post-upgrade".into()),
    }
    let probe = Instance::parse(&secret)?;
    let account = deployment
        .unredacted
        .spec
        .as_container()
        .service_account
        .ok_or("unassigned service account")?;
    if mode == "post-upgrade" {
        loop {
            if let Some(Leaf::NodeWrapper(node)) = stream.viewer.latest(EntityType::Node, 1)
                && let Some(actual) = &node.value.unredacted.reported.release
                && let Some(want) = &node.value.unredacted.release
                && actual.version.0 == want.version.0
            {
                assert_eq!(actual.sha256, want.agent_sha256);
                // The cluster stated the release after the install on the
                // machine, so the node no longer keeps an external install.
                assert_eq!(actual.external_time, None);
                // The release moved alone: the proxy stays on its own.
                let proxy = node
                    .value
                    .unredacted
                    .proxy()
                    .ok_or("node states no proxy")?;
                assert_ne!(proxy.version, want.version);
                let (version, proxy) =
                    (node.metadata.authorship.version.0, proxy.version.0.clone());
                proxy_runs(&mut stream, version, &proxy).await?;
                break;
            }
            if !stream.advance().await? {
                return Err("node did not report the desired version".into());
            }
        }
        let instance = connect(&port).await?;
        let session = instance.resume_session(probe.token.clone()).await?;
        assert_eq!(session.kind, p::SessionKind::Instance);
        assert_eq!(session.principal_id, account);
        instance
            .entity_writes(probe.create(&session, "after-upgrade")?)
            .await?;
        println!("The upgraded worker issued a fresh session to the running container");
        return Ok(());
    }
    service_access(&client, &client.session, account, &port, &probe).await?;
    let (version, _) = stream.viewer.edit_base(EntityType::Deployment, id).unwrap();
    deployment.unredacted.scheduling.running = false;
    println!("Stopping the deployment");
    client
        .entity_writes(client.session.write(
            ENTITY_WRITES,
            now(),
            [Mutation::Update {
                entity: deployment.clone().into(),
                version: version + 1,
            }],
        ))
        .await?;
    while stream
        .viewer
        .instances_for_deployment(id)
        .any(|i| i.state != InstanceTarget::Finalized)
    {
        assert!(stream.advance().await?);
    }
    let instance = connect(&port).await?;
    assert!(matches!(
        instance.resume_session(probe.token).await,
        Err(client::Error::Refused(_))
    ));
    println!("Finalization invalidated the session");
    println!("Recreating with pinned secret, plain value and asset");
    deployment.unredacted.scheduling.running = true;
    deployment.unredacted.dependencies = inputs(&client, &client.session, &port).await?;
    let env = &mut deployment
        .redacted
        .spec
        .as_container_mut()
        .container
        .runtime
        .env_vars;
    env.extend([
        (
            EnvKey("LOADGEN_MEM_MIB".into()),
            ContainerRuntimeEnvVars::SecretEnv(SecretEnv { secret_index: 0 }),
        ),
        (
            EnvKey("LOADGEN_CPU_PERCENT".into()),
            ContainerRuntimeEnvVars::PlainValueEnv(PlainValueEnv {
                plain_value_index: 0,
            }),
        ),
        (
            EnvKey("CONFIG_PATH".into()),
            ContainerRuntimeEnvVars::AssetEnv(AssetEnv { asset_index: 0 }),
        ),
    ]);
    client
        .entity_writes(client.session.write(
            ENTITY_WRITES,
            now(),
            [Mutation::Update {
                entity: deployment.into(),
                version: version + 2,
            }],
        ))
        .await?;
    let next = running(&mut stream, id).await?;
    assert_ne!(initial, next);
    Ok(())
}

async fn connect(port: &str) -> Result<Client> {
    let (client, driver) = client::websocket::connect(&format!("ws://127.0.0.1:{port}/tunnel"))
        .await
        .map_err(|e| format!("opening web tunnel: {e:?}"))?;
    tokio::spawn(driver);
    Ok(client)
}

async fn service_access(
    admin: &Operator,
    session: &p::SessionInfo,
    account: u64,
    port: &str,
    probe: &Instance,
) -> Result {
    let instance = connect(port).await?;
    let service = instance.resume_session(probe.token.clone()).await?;
    assert_eq!(service.kind, p::SessionKind::Instance);
    assert_eq!(service.principal_id, account);
    let _view = instance.state_snapshot().await?;
    let denied = instance
        .entity_writes(probe.create(&service, "from-service")?)
        .await;
    assert!(
        matches!(
            denied,
            Err(client::Error::Rejected(datamodel::wire::OperationError {
                rejection: datamodel::wire::OperationErrorRejection::AccessRejection(_)
            }))
        ),
        "expected access refusal, got {denied:?}"
    );
    let grant = AuthzGrant {
        id: 0,
        name: None,
        disabled: false,
        builtin: AuthzGrantBuiltin::None,
        users: AuthzGrantUsers::AuthzExactServiceAccounts(AuthzExactServiceAccounts {
            service_accounts: vec![account],
        }),
        grant: AuthzGrantGrant::AuthzRules(AuthzRules {
            rules: vec![AuthzRule {
                effect: AuthzRuleEffect::AuthzAllow(AuthzAllow {
                    delegation_allowed: false,
                }),
                kind: AuthzRuleKind::AuthzSpaceRule(AuthzSpaceRule {
                    permissions: vec![AuthzSpacePermission::Manage],
                }),
            }],
        }),
    };
    admin
        .entity_writes(session.write(ENTITY_WRITES, now(), [Mutation::Create(grant.into())]))
        .await?;
    instance
        .entity_writes(probe.create(&service, "from-service")?)
        .await?;
    println!("The instance created a space only after the grant");
    Ok(())
}

async fn upgrade(
    client: &Operator,
    session: &p::SessionInfo,
    stream: &mut Following,
    target: String,
) -> Result {
    let release = client
        .releases(target.clone())
        .await?
        .into_iter()
        .find(|item| item.version.id == target)
        .ok_or("release not listed")?;
    let Some((version, Leaf::NodeWrapper(node))) = stream.viewer.edit_base(EntityType::Node, 1)
    else {
        return Err("primary node missing".into());
    };
    let mut node = node.value.clone();
    let architecture = node.unredacted.reported.architecture;
    let pair = release
        .binaries
        .iter()
        .find(|b| Some(b.architecture) == architecture)
        .ok_or("missing release pair for node")?;
    // The proxy stays on the release that runs, which the node took from
    // its own reconciler while it stated no proxy.
    let running = node
        .unredacted
        .reported
        .release
        .clone()
        .ok_or("no running release")?
        .version;
    let held = client
        .releases(running.0.clone())
        .await?
        .into_iter()
        .find(|item| item.version.id == running.0)
        .ok_or("running release not listed")?;
    let proxy = held
        .binaries
        .iter()
        .find(|b| Some(b.architecture) == architecture)
        .ok_or("missing running release for node")?;
    node.unredacted.release = Some(NodeRelease {
        version: NonEmptyString(target.clone()),
        agent_sha256: pair.sha256,
        reconciler_sha256: pair.reconciler_sha256,
        time: now(),
    });
    node.unredacted
        .capabilities
        .containers
        .as_mut()
        .ok_or("node runs no containers")?
        .proxy = Some(ProxyRelease {
        version: NonEmptyString(running.0),
        sha256: proxy.reconciler_sha256,
    });
    println!("Asking the node to upgrade its release to {target}");
    client
        .entity_writes(session.write(
            ENTITY_WRITES,
            now(),
            [Mutation::Update {
                entity: node.into(),
                version: version + 1,
            }],
        ))
        .await?;
    // Activating this release also restarts the primary. Check the reported
    // version over a fresh connection in post-upgrade.
    Ok(())
}

async fn proxy(
    client: &Operator,
    session: &p::SessionInfo,
    stream: &mut Following,
    target: String,
) -> Result {
    let release = client
        .releases(target.clone())
        .await?
        .into_iter()
        .find(|item| item.version.id == target)
        .ok_or("release not listed")?;
    let Some((version, Leaf::NodeWrapper(node))) = stream.viewer.edit_base(EntityType::Node, 1)
    else {
        return Err("primary node missing".into());
    };
    let mut node = node.value.clone();
    let pair = release
        .binaries
        .iter()
        .find(|b| Some(b.architecture) == node.unredacted.reported.architecture)
        .ok_or("missing release for node")?;
    node.unredacted
        .capabilities
        .containers
        .as_mut()
        .ok_or("node runs no containers")?
        .proxy = Some(ProxyRelease {
        version: NonEmptyString(target.clone()),
        sha256: pair.reconciler_sha256,
    });
    println!("Asking the node to run the proxy of {target}");
    client
        .entity_writes(session.write(
            ENTITY_WRITES,
            now(),
            [Mutation::Update {
                entity: node.into(),
                version: version + 1,
            }],
        ))
        .await?;
    proxy_runs(stream, version + 1, &target).await?;
    println!("The node runs the proxy of {target} and kept its agent");
    Ok(())
}

// The node states an outcome of this version of its entity with no failure
// and the proxy of the release.
async fn proxy_runs(stream: &mut Following, node_version: u32, release: &str) -> Result {
    loop {
        let stated = stream.viewer.reported_leaves(&[]).any(|(_, leaf)| {
            matches!(leaf, Report::NodeReportedStatus(s)
                if s.unredacted.node_id == 1
                    && s.unredacted.node_version.0 == node_version
                    && s.redacted.failures == Default::default()
                    && s.redacted.proxy.as_ref().is_some_and(|p| p.version.0 == release))
        });
        if stated {
            return Ok(());
        }
        if !stream.advance().await? {
            return Err("node did not state the proxy release".into());
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

async fn inputs(
    client: &Operator,
    session: &p::SessionInfo,
    port: &str,
) -> Result<DeploymentDependencies> {
    let secret = Secret::from(datamodel::entities::core::LogicalSecret {
        id: 0,
        space_id: Some(SpaceNumber(1)),
        key: FileName("memory".into()),
        directory_id: None,
        sealed: None,
    });
    let receipt = client
        .secret_value(
            session.write(SECRET_VALUE, now(), [Mutation::Create(secret.into())]),
            Zeroizing::new(b"8".to_vec()),
        )
        .await?;
    let secret_id = receipt
        .core
        .unwrap()
        .changes
        .into_iter()
        .find_map(|c| match c.leaf?.value {
            Leaf::SecretWrapper(w) => Some(w.value.unredacted.id),
            _ => None,
        })
        .unwrap();
    let bytes = b"this file came via the worker";
    let mut upload = client.upload_asset(bytes.len() as u64)?;
    let msg::UploadAsset::Ready(ticket) = upload.next().await? else {
        return Err("no upload ticket".into());
    };
    reqwest::Client::builder()
        .no_proxy()
        .build()?
        .put(format!("http://127.0.0.1:{port}/transfer"))
        .bearer_auth(ticket.token)
        .body(bytes.as_slice())
        .send()
        .await?
        .error_for_status()?;
    let msg::UploadAsset::Stored(saved) = upload.next().await? else {
        return Err("no asset content".into());
    };
    let asset = Asset::from(datamodel::entities::core::LogicalAsset {
        id: 0,
        space_id: SpaceNumber(1),
        key: FileName("config.txt".into()),
        directory_id: None,
        content_id: saved.content_id,
    });
    let plain = PlainValue::from(datamodel::entities::core::LogicalPlainValue {
        id: 0,
        space_id: SpaceNumber(1),
        key: FileName("cpu".into()),
        directory_id: None,
        value: "7".into(),
    });
    let receipt = client
        .entity_writes(session.write(
            ENTITY_WRITES,
            now(),
            [
                Mutation::Create(asset.into()),
                Mutation::Create(plain.into()),
            ],
        ))
        .await?;
    let mut asset_id = None;
    let mut plain_value_id = None;
    for leaf in receipt
        .core
        .unwrap()
        .changes
        .into_iter()
        .filter_map(|c| c.leaf)
    {
        match leaf.value {
            Leaf::AssetViewWrapper(w) => asset_id = Some(w.value.asset.unredacted.id),
            Leaf::PlainValueWrapper(w) => plain_value_id = Some(w.value.unredacted.id),
            _ => (),
        }
    }
    let version = PositiveU32(1);
    Ok(DeploymentDependencies {
        secrets: vec![SecretRef { secret_id, version }],
        plain_values: vec![PlainValueRef {
            plain_value_id: plain_value_id.unwrap(),
            version,
        }],
        assets: vec![AssetRef {
            asset_id: asset_id.unwrap(),
            version,
        }],
        ..Default::default()
    })
}

async fn running(stream: &mut Following, deployment: u64) -> Result<u64> {
    let mut previous = None;
    loop {
        for (_, leaf) in stream.viewer.reported_leaves(&[]) {
            if let Report::InstanceStatus(status) = leaf {
                if !stream.viewer.instances_for_deployment(deployment).any(|i| {
                    i.id == status.unredacted.instance_id && i.state == InstanceTarget::RunServing
                }) || previous.as_ref() == Some(status)
                {
                    continue;
                }
                println!("Loadgen {status:?}");
                if let Some(runner) = &status.unredacted.runner {
                    assert_ne!(runner.status, RunningStatus::Crashed);
                    if runner.status == RunningStatus::Running {
                        assert!(
                            status
                                .redacted
                                .runner
                                .as_ref()
                                .unwrap()
                                .running_pid
                                .is_some()
                        );
                        return Ok(status.unredacted.instance_id);
                    }
                }
                previous = Some(status.clone());
            }
        }
        assert!(stream.advance().await?);
    }
}

async fn query(client: &client::Client, deployment: u64) -> Result {
    let scope = p::WorkloadFilter {
        deployment_id: Some(deployment),
        node_id: None,
        version: None,
        instance_id: None,
        run: None,
        component: None,
    };
    loop {
        let logs = client
            .deployment_logs(p::LogQuery {
                scope: scope.clone(),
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
        let metrics = client
            .metrics(p::MetricsQuery {
                scope: p::MetricsQueryScope::WorkloadFilter(scope.clone()),
                mode: p::MetricsQueryMode::Latest(p::MetricsQueryLatest {}),
                fields: vec![],
            })
            .await?;
        let p::MetricResultsData::Latest(latest) = metrics.data else {
            panic!("not latest metrics")
        };
        println!(
            "{} log lines, {} samples. Warnings {:?} {:?}",
            logs.records.len(),
            latest.samples.len(),
            logs.warnings,
            metrics.warnings
        );
        if logs.records.iter().any(|x| x.message.contains("loadgen"))
            && latest.samples.iter().any(|x| {
                x.source
                    .instance
                    .as_ref()
                    .is_some_and(|i| i.deployment.deployment_id == deployment)
            })
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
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
                nodes: vec![1],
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
