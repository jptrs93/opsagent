//! Control the remote worker through the native Rust client.
#[path = "../support/loadgen.rs"]
mod loadgen;
#[expect(dead_code, reason = "the remote test does not exercise secret writes")]
#[path = "../support/operator.rs"]
mod operator;
use client::{payload as p, websocket};
use datamodel::{
    entities::{core::*, reported::RunningStatus},
    operation_id::client::ENTITY_WRITES,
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
use zeroize::Zeroizing;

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
    // Reuse the disposable test key across the separate remote commands.
    let secret = Zeroizing::new(env::var("OPD_REMOTE_SECRET")?);
    let entropy = Zeroizing::new(hex::decode(secret.as_bytes())?);
    let phrase = Zeroizing::new(
        bip39::Mnemonic::from_entropy(&entropy)
            .map_err(|_| "invalid test key")?
            .to_string(),
    );
    let name = "Remote administrator";
    let command = env::args().nth(1).unwrap();
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    };
    if command == "invite" {
        let mut root = Zeroizing::new(String::new());
        std::io::stdin().read_line(&mut root)?;
        operator::admit(&client, name, &phrase, root.trim()).await?;
    }
    let client = operator::Operator::login(client, name, &phrase).await?;
    if command == "invite" {
        client.appoint_space_admin(SpaceNumber(1), now()).await?;
        let invite = NodeInvite::from(datamodel::entities::core::LogicalNodeInvite {
            id: 0,
            label: Some(Label("remote".into())),
            uses: 0,
            max_uses: Some(PositiveU32(1)),
            expires_at: None,
            status: datamodel::entities::core::NodeInviteStatus::Active,
        });
        let receipt = client
            .entity_writes(client.session.write(
                ENTITY_WRITES,
                now(),
                [Mutation::Create(invite.into())],
            ))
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
        println!(
            "https://127.0.0.1:18008/node-invite/#{}",
            client.node_invite(id).await?
        );
        println!("{}", hex::encode(client.session.cluster));
        return Ok(());
    }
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
            .entity_writes(client.session.write(
                ENTITY_WRITES,
                now(),
                [Mutation::Update {
                    entity: stopped.into(),
                    version: deployment + 1,
                }],
            ))
            .await?;
        client
            .entity_writes(client.session.write(
                ENTITY_WRITES,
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
            .entity_writes(client.session.write(
                ENTITY_WRITES,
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
        let workload =
            loadgen::deployment(&client, 2, now(), &std::env::var("OPD_LOADGEN_SHA256")?).await?;
        client
            .entity_writes(client.session.write(
                ENTITY_WRITES,
                now(),
                [Mutation::Create(workload.into())],
            ))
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
