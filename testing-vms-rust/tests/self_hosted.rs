//! Public clients and child processes only. The primary owns all log, key and state files.
use client::{Client, files, msg, payload as p, viewer::Viewer};
use datamodel::{
    control::{AllSpaces, CustodyEntitlementSelectors, ExactScope, SignatureScheme, SigningKey},
    custody::Scope,
    entities::core::*,
    operation_id::client::{ENTITY_WRITES, SECRET_VALUE},
    operations::{EntityType, Mutation},
    wire::{BlockFrame, CoreStateLeafValue as Leaf},
};
use std::{
    env, fs,
    io::Write,
    net::TcpListener,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    time::timeout,
};
use zeroize::Zeroizing;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const USER: &str = "E2E Operator";
const SPACE: Scope = Scope::Space(SpaceNumber(1));
const VALUE: &[u8] = b"test-worker-custody";
#[path = "../support/loadgen.rs"]
mod loadgen;
#[path = "../support/operator.rs"]
mod operator;
use operator::Operator;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn bin(name: &str) -> Command {
    let dir = env::var_os("OPD_BIN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../rust/target/debug"));
    let mut cmd = Command::new(dir.join(name));
    cmd.kill_on_drop(true).stdout(Stdio::piped());
    cmd
}

struct Process {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Process {
    fn start(cmd: &mut Command) -> Result<Self> {
        let mut child = cmd.spawn()?;
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Ok(Self { child, lines })
    }

    async fn wait_for(&mut self, prefix: &str) -> Result<String> {
        while let Some(line) = self.lines.next_line().await? {
            if let Some(s) = line.strip_prefix(prefix) {
                return Ok(s.trim().to_string());
            }
        }
        Err(format!(
            "process ended before {prefix} ({})",
            self.child.wait().await?
        )
        .into())
    }
}

struct Root {
    phrase: Zeroizing<String>,
    cluster: String,
}

struct Cluster {
    dir: tempfile::TempDir,
    web: String,
    cluster: String,
    http: reqwest::Client,
    phrase: Zeroizing<String>,
}

impl Cluster {
    fn new() -> Result<Self> {
        let web = TcpListener::bind("127.0.0.1:0")?;
        let cluster = TcpListener::bind("127.0.0.1:0")?;
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("web"))?;
        fs::write(dir.path().join("web/index.html"), "E2E primary")?;
        Ok(Self {
            dir,
            web: web.local_addr()?.to_string(),
            cluster: cluster.local_addr()?.to_string(),
            phrase: admin_key::phrase::generate().ok_or("cannot generate operator phrase")?,
            http: reqwest::Client::builder().no_proxy().build()?,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.web)
    }

    async fn start(&self, first: bool) -> Result<(Process, Option<Root>)> {
        self.launch(first, "primary", &[]).await
    }

    async fn launch(
        &self,
        first: bool,
        path: &str,
        args: &[&str],
    ) -> Result<(Process, Option<Root>)> {
        let data = self.dir.path().join(path);
        let mut root = None;
        if first || !args.is_empty() {
            let init = bin("opendeploy-node")
                .arg("init")
                .args(["--write-trust", "trusted-leader"])
                .args(args)
                .arg("--data")
                .arg(&data)
                .arg("--web")
                .arg(self.dir.path().join("web"))
                .args(["--http", &self.web, "--cluster", &self.cluster])
                .output()
                .await?;
            assert!(
                init.status.success(),
                "{}",
                String::from_utf8_lossy(&init.stderr)
            );
            if first {
                // The output holds the phrase, so no error may carry it.
                let printed = Zeroizing::new(init.stdout);
                let printed =
                    std::str::from_utf8(&printed).map_err(|_| "unreadable installer output")?;
                let line = |name: &str| printed.lines().find_map(|l| l.strip_prefix(name));
                root = Some(Root {
                    phrase: Zeroizing::new(
                        line("Root phrase: ").ok_or("missing root phrase")?.into(),
                    ),
                    cluster: line("Cluster ID: ").ok_or("missing cluster ID")?.into(),
                });
            }
        }
        let mut primary = Process::start(
            bin("opendeploy-node")
                .args(["run", "--observe-only", "--data"])
                .arg(data),
        )?;
        primary.wait_for("Listening on ").await?;
        self.http
            .get(self.url("/health"))
            .send()
            .await?
            .error_for_status()?;
        Ok((primary, root))
    }

    async fn connect(&self) -> Result<Client> {
        let (client, driver) = client::websocket::connect(&format!("ws://{}/tunnel", self.web))
            .await
            .map_err(|e| format!("opening web tunnel: {e:?}"))?;
        tokio::spawn(driver);
        Ok(client)
    }

    fn worker(&self, data: &Path, invite: Option<(&str, [u8; 32])>) -> Result<Process> {
        Process::start(&mut self.worker_command(data, invite))
    }

    fn worker_command(&self, data: &Path, invite: Option<(&str, [u8; 32])>) -> Command {
        let mut cmd = bin("opendeploy-node");
        cmd.args(["worker", "--observe-only", "--data-dir"])
            .arg(data)
            .args(["--cluster-addr", &self.cluster])
            .env("OPENDEPLOY_UNDERLAY_ADDRESS", "127.0.0.1")
            .env_remove("OPENDEPLOY_NODE_INVITE");
        if let Some((link, genesis)) = invite {
            cmd.arg("--trusted-genesis").arg(hex::encode(genesis));
            cmd.env("OPENDEPLOY_NODE_INVITE", link);
        }
        cmd
    }

    async fn upload(&self, client: &Client, bytes: &[u8]) -> Result<u64> {
        let mut transfer = client.upload_asset(bytes.len() as u64)?;
        let msg::UploadAsset::Ready(ticket) = transfer.next().await? else {
            panic!("no upload ticket")
        };
        let put = || {
            self.http
                .put(self.url("/transfer"))
                .bearer_auth(&ticket.token)
        };
        let r = put().body(bytes.to_vec()).send().await?;
        assert_eq!(r.status(), 204);
        let msg::UploadAsset::Stored(saved) = transfer.next().await? else {
            panic!("upload refused")
        };
        assert_eq!(saved.size_bytes, bytes.len() as u64);
        assert_eq!(put().body(bytes.to_vec()).send().await?.status(), 403);
        Ok(saved.content_id)
    }

    async fn download(&self, client: &Client, id: u64, expected: &[u8]) -> Result {
        let mut transfer = client.download_asset(AssetRef {
            asset_id: id,
            version: PositiveU32(1),
        })?;
        let msg::DownloadAsset::Ready(ticket) = transfer.next().await? else {
            panic!("no download ticket")
        };
        let response = self
            .http
            .get(self.url("/transfer"))
            .bearer_auth(&ticket.token)
            .send()
            .await?
            .error_for_status()?;
        assert_eq!(response.bytes().await?.as_ref(), expected);
        assert!(matches!(
            transfer.next().await?,
            msg::DownloadAsset::Finished(_)
        ));
        Ok(())
    }
}

fn created<T>(frame: &BlockFrame, extract: impl Fn(&Leaf) -> Option<T>) -> T {
    frame
        .core
        .as_ref()
        .unwrap()
        .changes
        .iter()
        .find_map(|change| extract(&change.leaf.as_ref()?.value))
        .expect("missing entity in receipt")
}

async fn check_wrong_key(client: &Client) -> Result {
    let other = admin_key::phrase::generate().ok_or("cannot generate test phrase")?;
    let Err(error) = operator::authenticate(client, USER, &other).await else {
        return Err("accepted a different key".into());
    };
    assert!(matches!(
        error.downcast_ref::<client::Error>(),
        Some(client::Error::Refused(_))
    ));
    Ok(())
}

async fn bootstrap(args: &[&str]) -> Result<(Cluster, Process, Operator, p::SessionInfo, Root)> {
    let cluster = Cluster::new()?;
    let (primary, root) = cluster.launch(true, "primary", args).await?;
    let client = cluster.connect().await?;
    assert!(matches!(
        client.head().await,
        Err(client::Error::Refused(_))
    ));
    let root = root.unwrap();
    operator::admit(&client, USER, &cluster.phrase, &root.phrase).await?;
    let op = Operator::login(client, USER, &cluster.phrase).await?;
    op.appoint_space_admin(SpaceNumber(1), now()).await?;
    let session = op.session.clone();
    assert_eq!(hex::encode(session.cluster), root.cluster);
    Ok((cluster, primary, op, session, root))
}

async fn release_pair(client: &Operator, pin: &SecretRef) -> Result<p::CustodySource> {
    let signer = client.release_signer();
    let control = client.verified_control(signer.cluster).await?;
    let (request, recipient) =
        client.release_request(pin.clone(), &signer, control.control_head)?;
    let context = request.context.clone();
    let reply = client.reveal_secret_wire(request).await?;
    let release = reply.content;
    let pair = release.custodian.source;
    if let Some(leader) = &release.leader {
        assert_eq!(leader.source, pair)
    }
    assert_eq!(
        release.leader.is_none(),
        release.parts.custody.suite == CustodySuite::Standard
    );
    let value = recipient.decrypt(context, release, |key, contribution, digest| {
        auth::custodian::signed_for_scope(&control.state, key, contribution, digest)
    });
    assert!(value.unwrap() == VALUE);
    Ok(pair)
}

/// The key of the space once the leader holds its newest epoch. The read
/// is unavailable while that epoch is pending.
async fn established(client: &Client) -> Result<p::CustodyKeyContext> {
    loop {
        match client.custodial_key(SPACE).await {
            Err(client::Error::Refused(e)) if e.reason == p::Reason::Unavailable => {
                tokio::time::sleep(Duration::from_millis(100)).await
            }
            key => return Ok(key?),
        }
    }
}

// After the holder confirms readiness, check for outstanding acquisition work.
async fn await_custody(client: &Client, principal: u32) -> Result {
    loop {
        let status = client.control_status().await?;
        assert!(
            status
                .state
                .custody_entitlements
                .iter()
                .any(|e| e.value.principal_id == principal)
        );
        if !status.work.iter().any(|work| {
            work.principal_id == Some(principal) && work.kind == p::KeyWorkKind::Acquire
        }) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn delegated_projection_fails_over_and_obeys_revocation() -> Result {
    timeout(Duration::from_secs(90), distribution()).await?
}

async fn distribution() -> Result {
    use datamodel::Record;
    let (cluster, _primary, client, session, root) = bootstrap(&[]).await?;
    let tunnel = cluster.connect().await?;
    let signer = operator::root_signer(&tunnel, session.cluster, &root.phrase)?;
    let mut participants = vec![];
    for name in ["first", "second"] {
        let data = cluster.dir.path().join(name);
        let prepared = bin("opendeploy-node")
            .args(["root", "prepare-participant", "--data"])
            .arg(&data)
            .output()
            .await?;
        assert!(prepared.status.success());
        let keys: serde_json::Value = serde_json::from_slice(&prepared.stdout)?;
        let key = SigningKey {
            scheme: SignatureScheme::Ed25519,
            public_key: hex::decode(keys["key"].as_str().unwrap())?,
        };
        let pin = hex::decode(keys["fingerprint"].as_str().unwrap())?
            .try_into()
            .unwrap();
        participants.push((data, datamodel::control::ParticipantKeys::member(key, pin)));
    }
    let mut ids = vec![];
    signer
        .decide(&[], |proposal, _| {
            for (_, keys) in &participants {
                let id = proposal.create_participant(keys.clone());
                proposal.appoint_distributor(id);
                ids.push(id);
            }
            proposal.verification.leader_projections = false;
            Ok(())
        })
        .await?;
    let bootstrap = tunnel
        .read_control(p::ControlQuery {
            after: None,
            checkpoint: None,
        })
        .await?;
    let export = cluster.dir.path().join("control.txt");
    fs::write(
        &export,
        format!("control {}", hex::encode(bootstrap.control.encoded())),
    )?;
    let mut servers = std::collections::BTreeMap::new();
    for (id, (data, _)) in ids.iter().zip(&participants) {
        let addr = TcpListener::bind("127.0.0.1:0")?.local_addr()?.to_string();
        let advertised = bin("opendeploy-node")
            .args(["root", "advertise", "--data"])
            .arg(data)
            .args([
                "--cluster-addr",
                &cluster.cluster,
                "--trusted-genesis",
                &root.cluster,
                "--member",
                &addr,
                "--control",
            ])
            .arg(&export)
            .output()
            .await?;
        assert!(
            advertised.status.success(),
            "{}",
            String::from_utf8_lossy(&advertised.stderr)
        );
        let mut server = Process::start(
            bin("opendeploy-node")
                .args(["worker", "--data-dir"])
                .arg(data)
                .args([
                    "--principal",
                    &id.to_string(),
                    "--cluster-addr",
                    &cluster.cluster,
                    "--trusted-genesis",
                    &root.cluster,
                    "--distributor-listen",
                    &addr,
                    "--control",
                ])
                .arg(&export)
                .env_remove("OPENDEPLOY_NODE_INVITE"),
        )?;
        server
            .wait_for("Serving verified worker projections on ")
            .await?;
        servers.insert(*id, server);
    }
    let mut stream = client.follow_state().await?;
    let invite = NodeInvite::from(datamodel::entities::core::LogicalNodeInvite {
        id: 0,
        label: Some(Label("E2E workers".into())),
        uses: 0,
        max_uses: Some(PositiveU32(1)),
        status: datamodel::entities::core::NodeInviteStatus::Active,
        expires_at: None,
    });
    let receipt = client
        .entity_writes(session.write(ENTITY_WRITES, now(), [Mutation::Create(invite.into())]))
        .await?;
    let id = created(&receipt, |leaf| match leaf {
        Leaf::NodeInviteWrapper(w) => Some(w.value.unredacted.id),
        _ => None,
    });
    let link = format!(
        "http://localhost:{}/node-invite/#{}",
        cluster.web.split_once(':').unwrap().1,
        client.node_invite(id).await?
    );
    let member = cluster.dir.path().join("worker");
    let mut worker = Process::start(
        cluster
            .worker_command(&member, Some((&link, session.cluster)))
            .stderr(Stdio::piped()),
    )?;
    let identity = worker.wait_for("Worker identity ").await?;
    let fingerprint = identity.split(' ').next().unwrap();
    let mut node = loop {
        assert!(stream.advance().await?);
        // The first primary is node one, so this first enrollment is node two.
        if let Some(Leaf::NodeWrapper(w)) = stream.viewer.latest(EntityType::Node, 2) {
            break w.value.clone();
        }
    };
    assert_eq!(
        node.unredacted.status,
        NodeLifecycleStatus::EnrollmentRequested
    );
    assert_eq!(node.unredacted.signing_key.fingerprint(), fingerprint);
    node.unredacted.operator.name = Label("worker-1".into());
    node.unredacted.operator.enrolled_time = Some(now());
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    client
        .entity_writes(session.write(
            ENTITY_WRITES,
            now(),
            [Mutation::Update {
                entity: node.into(),
                version: 2,
            }],
        ))
        .await?;
    let first = worker
        .wait_for("Receiving projections from distributor ")
        .await?
        .parse::<u32>()?;
    let live = worker.wait_for("Following node 2 at block ").await?;
    assert!(live.ends_with("via Projection"));
    servers.get_mut(&first).unwrap().child.kill().await?;
    let second = worker
        .wait_for("Receiving projections from distributor ")
        .await?
        .parse::<u32>()?;
    assert_ne!(first, second);
    worker.wait_for("Following node 2 at block ").await?;
    signer
        .decide(&[], |proposal, _| {
            proposal.remove_distributor(second)?;
            proposal.remove_distributor(first)?;
            Ok(())
        })
        .await?;
    let mut errors = BufReader::new(worker.child.stderr.take().unwrap()).lines();
    loop {
        let line = errors
            .next_line()
            .await?
            .ok_or("worker stopped after revocation")?;
        if line.contains("no authorised projection endpoint available") {
            break;
        }
    }
    signer
        .decide(&[], |proposal, _| {
            proposal.verification.leader_projections = true;
            Ok(())
        })
        .await?;
    let direct = worker.wait_for("Following node 2 at block ").await?;
    assert!(direct.ends_with("via Projection"));
    Ok(())
}

#[tokio::test]
async fn standalone_custodian_follows_and_restarts_without_enrolment() -> Result {
    timeout(Duration::from_secs(90), standalone()).await?
}

async fn standalone() -> Result {
    let (cluster, _primary, client, session, root) =
        bootstrap(&["--custody", "standard", "--no-local-worker"]).await?;
    let data = cluster.dir.path().join("custodian");
    let prepared = bin("opendeploy-node")
        .args(["root", "prepare-participant", "--data"])
        .arg(&data)
        .output()
        .await?;
    assert!(prepared.status.success());
    let keys: serde_json::Value = serde_json::from_slice(&prepared.stdout)?;
    let signing_key = SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: hex::decode(keys["key"].as_str().unwrap())?,
    };
    let pin = hex::decode(keys["fingerprint"].as_str().unwrap())?
        .try_into()
        .unwrap();
    let tunnel = cluster.connect().await?;
    let signer = operator::root_signer(&tunnel, session.cluster, &root.phrase)?;
    let mut principal = 0;
    signer
        .decide(&[], |proposal, _| {
            principal = proposal.create_participant(datamodel::control::ParticipantKeys::member(
                signing_key,
                pin,
            ));
            proposal.set_entitlement(
                principal,
                vec![CustodyEntitlementSelectors::AllSpaces(AllSpaces {})],
            );
            Ok(())
        })
        .await?;
    // This participant has only a direct member address. Supply the signed
    // bootstrap once, then restart solely from its persisted control history.
    use datamodel::Record;
    let bootstrap = tunnel
        .read_control(p::ControlQuery {
            after: None,
            checkpoint: None,
        })
        .await?;
    assert!(!bootstrap.more);
    let export = cluster.dir.path().join("control.txt");
    fs::write(
        &export,
        format!("control {}", hex::encode(bootstrap.control.encoded())),
    )?;
    let mut pin = None;
    for pass in 0..2 {
        let mut cmd = bin("opendeploy-node");
        cmd.args(["worker", "--data-dir"])
            .arg(&data)
            .args([
                "--cluster-addr",
                &cluster.cluster,
                "--trusted-genesis",
                &root.cluster,
                "--principal",
                &principal.to_string(),
            ])
            .env_remove("OPENDEPLOY_NODE_INVITE");
        if pass == 0 {
            cmd.arg("--control").arg(&export);
        }
        let mut worker = Process::start(&mut cmd)?;
        let position = worker
            .wait_for(&format!("Following principal {principal} at block "))
            .await?;
        assert!(position.ends_with("via Core"), "{position}");
        worker
            .wait_for(&format!("Custody ready on principal {principal}"))
            .await?;
        await_custody(&client, principal).await?;
        if pin.is_none() {
            // Leave this principal as the only holder for the next space epoch.
            let status = client.control_status().await?;
            let leader = status.state.leader_assignment.value.principal_id;
            signer
                .decide(&[], |proposal, _| {
                    proposal.set_entitlement(
                        leader,
                        vec![CustodyEntitlementSelectors::ExactScope(ExactScope {
                            scope: Scope::Ingress.into(),
                        })],
                    );
                    Ok(())
                })
                .await?;
            let epoch = established(&client).await?;
            assert_eq!(epoch.key.epoch.0, 2);
            let secret =
                files::create_secret(Some(SpaceNumber(1)), FileName("standalone".into()), None);
            let receipt = client
                .secret_value(
                    session.write(SECRET_VALUE, now(), secret),
                    Zeroizing::new(VALUE.to_vec()),
                )
                .await?;
            pin = Some(created(&receipt, |leaf| match leaf {
                Leaf::SecretWrapper(w) => Some(SecretRef {
                    secret_id: w.value.unredacted.id,
                    version: PositiveU32(1),
                }),
                _ => None,
            }));
        }
        let source = release_pair(&client, pin.as_ref().unwrap()).await?;
        let status = client.control_status().await?;
        let entitlement = status
            .state
            .custody_entitlements
            .iter()
            .find(|e| e.value.principal_id == principal)
            .unwrap();
        assert_eq!(
            source.holder,
            p::CustodySourceHolder::CustodyEntitlementId(entitlement.value.id)
        );
        worker.child.kill().await?;
    }
    let view = Viewer::snapshot(client.state_snapshot().await?).unwrap();
    assert!(view.latest(EntityType::Node, 1).is_none());
    Ok(())
}

async fn enroll(suite: &str, expected: CustodySuite) -> Result {
    let (cluster, mut primary, client, session, root) = bootstrap(&["--custody", suite]).await?;
    let initial = client.custodial_key(SPACE).await?;
    assert_eq!(initial.suite, expected);
    assert_eq!(initial.key.epoch.0, 1);
    let secret = files::create_secret(Some(SpaceNumber(1)), FileName("custody-e2e".into()), None);
    let receipt = client
        .secret_value(
            session.write(SECRET_VALUE, now(), secret),
            Zeroizing::new(VALUE.to_vec()),
        )
        .await?;
    let pin = created(&receipt, |leaf| match leaf {
        Leaf::SecretWrapper(w) => Some(SecretRef {
            secret_id: w.value.unredacted.id,
            version: PositiveU32(1),
        }),
        _ => None,
    });
    let local = release_pair(&client, &pin).await?;
    let mut stream = client.follow_state().await?;
    eprintln!("Admin created. Checking live state and worker enrollment.");
    let invite = NodeInvite::from(datamodel::entities::core::LogicalNodeInvite {
        id: 0,
        label: Some(Label("E2E workers".into())),
        uses: 0,
        max_uses: Some(PositiveU32(1)),
        status: datamodel::entities::core::NodeInviteStatus::Active,
        expires_at: None,
    });
    let receipt = client
        .entity_writes(session.write(ENTITY_WRITES, now(), [Mutation::Create(invite.into())]))
        .await?;
    let id = created(&receipt, |leaf| match leaf {
        Leaf::NodeInviteWrapper(w) => Some(w.value.unredacted.id),
        _ => None,
    });
    let link = format!(
        "http://localhost:{}/node-invite/#{}",
        cluster.web.split_once(':').unwrap().1,
        client.node_invite(id).await?
    );
    let member = cluster.dir.path().join("worker");
    let mut worker = cluster.worker(&member, Some((&link, session.cluster)))?;
    let identity = worker.wait_for("Worker identity ").await?;
    let fingerprint = identity.split(' ').next().unwrap();
    let mut node = loop {
        assert!(stream.advance().await?);
        // The first primary is node one, so this first enrollment is node two.
        if let Some(Leaf::NodeWrapper(w)) = stream.viewer.latest(EntityType::Node, 2) {
            break w.value.clone();
        }
    };
    assert_eq!(
        node.unredacted.status,
        NodeLifecycleStatus::EnrollmentRequested
    );
    assert_eq!(node.unredacted.signing_key.fingerprint(), fingerprint);
    let key = SigningKey {
        scheme: SignatureScheme::Ed25519,
        public_key: node.unredacted.signing_key.public_key.0.clone(),
    };
    node.unredacted.operator.name = Label("worker-1".into());
    node.unredacted.operator.enrolled_time = Some(now());
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    client
        .entity_writes(session.write(
            ENTITY_WRITES,
            now(),
            [Mutation::Update {
                entity: node.into(),
                version: 2,
            }],
        ))
        .await?;
    // A member holds no custodial key until a decision of the root makes
    // its key a principal with an entitlement.
    let tunnel = cluster.connect().await?;
    let holder = operator::root_signer(&tunnel, session.cluster, &root.phrase)?;
    let mut principal = 0;
    holder
        .decide(&[], |proposal, _| {
            principal = proposal.create_principal(key);
            proposal.set_entitlement(
                principal,
                vec![
                    CustodyEntitlementSelectors::AllSpaces(AllSpaces {}),
                    CustodyEntitlementSelectors::ExactScope(ExactScope {
                        scope: Scope::Ingress.into(),
                    }),
                ],
            );
            Ok(())
        })
        .await?;
    worker.wait_for("Custody ready on node 2").await?;
    assert_eq!(release_pair(&client, &pin).await?, local);
    let view = stream.stop().await?;
    let Some(Leaf::NodeInviteWrapper(row)) = view.latest(EntityType::NodeInvite, id) else {
        panic!("invite missing")
    };
    assert_eq!(row.value.unredacted.uses, 1);
    await_custody(&client, principal).await?;

    eprintln!("Restarting both processes with their existing data.");
    worker.child.kill().await?;
    primary.child.kill().await?;
    let different = if expected == CustodySuite::Standard {
        "tdh2a"
    } else {
        "standard"
    };
    let change = bin("opendeploy-node")
        .args(["init", "--custody", different, "--data"])
        .arg(cluster.dir.path().join("primary"))
        .output()
        .await?;
    assert!(!change.status.success());
    assert!(String::from_utf8_lossy(&change.stderr).contains("custody suite is fixed"));
    let (mut primary, _) = cluster.start(false).await?;
    let client = cluster.connect().await?;
    check_wrong_key(&client).await?;
    let client = Operator::login(client, USER, &cluster.phrase).await?;
    let current = &client;
    assert_eq!(current.session.principal_id, session.principal_id);
    let view = Viewer::snapshot(client.state_snapshot().await?).unwrap();
    assert!(
        matches!(view.latest(EntityType::Node, 2), Some(Leaf::NodeWrapper(v)) if v.value.unredacted.signing_key.fingerprint()==fingerprint)
    );
    let mut worker = cluster.worker(&member, None)?;
    let position = worker.wait_for("Following node 2 at block ").await?;
    assert!(position.ends_with("via Entities"), "{position}");
    worker.wait_for("Custody ready on node 2").await?;
    assert_eq!(release_pair(&client, &pin).await?, local);
    await_custody(&client, principal).await?;
    assert_eq!(client.custodial_key(SPACE).await?, initial);
    // A node is evicted only once its principal holds no entitlement. The
    // decision that deletes it reserves the next epoch of each key under
    // Standard. Inventory updates leave the version of the worker unchanged.
    worker.child.kill().await?;
    let tunnel = cluster.connect().await?;
    let holder = operator::root_signer(&tunnel, session.cluster, &root.phrase)?;
    holder
        .decide(&[], |proposal, _| {
            proposal.set_entitlement(principal, vec![]);
            Ok(())
        })
        .await?;
    let view = Viewer::snapshot(client.state_snapshot().await?).unwrap();
    let Some(Leaf::NodeWrapper(row)) = view.latest(EntityType::Node, 2) else {
        panic!("missing member")
    };
    let mut node = row.value.clone();
    node.unredacted.status = NodeLifecycleStatus::MemberEvicted;
    client
        .entity_writes(current.session.write(
            ENTITY_WRITES,
            now(),
            [Mutation::Update {
                entity: node.into(),
                version: row.metadata.authorship.version.0 + 1,
            }],
        ))
        .await?;
    let next = established(&client).await?;
    if expected == CustodySuite::Standard {
        assert_eq!(next.key.epoch.0, 2);
        assert_ne!(next.key.public_key(), initial.key.public_key());
    } else {
        assert_eq!(next, initial);
    }
    assert_eq!(release_pair(&client, &pin).await?, local);
    let new = files::create_secret(
        Some(SpaceNumber(1)),
        FileName("after-eviction".into()),
        None,
    );
    if expected == CustodySuite::Standard {
        let write = current.session.write(SECRET_VALUE, now(), new.clone());
        let origin = write.custody_origin().unwrap();
        let parts = custody::encrypt(initial, origin, VALUE).unwrap();
        assert!(
            client
                .secret_value_wire(p::SecretWrite { write, parts })
                .await
                .is_err()
        );
    }
    let receipt = client
        .secret_value(
            current.session.write(SECRET_VALUE, now(), new),
            Zeroizing::new(VALUE.to_vec()),
        )
        .await?;
    let new_pin = created(&receipt, |leaf| match leaf {
        Leaf::SecretWrapper(w) => Some(SecretRef {
            secret_id: w.value.unredacted.id,
            version: PositiveU32(1),
        }),
        _ => None,
    });
    release_pair(&client, &new_pin).await?;
    if expected == CustodySuite::Standard {
        primary.child.kill().await?;
        let (_primary, _) = cluster.start(false).await?;
        let client = cluster.connect().await?;
        let client = Operator::login(client, USER, &cluster.phrase).await?;
        assert_eq!(client.custodial_key(SPACE).await?, next);
        release_pair(&client, &pin).await?;
        release_pair(&client, &new_pin).await?;
    }
    Ok(())
}

async fn transfer() -> Result {
    let (cluster, mut primary, client, session, _) = bootstrap(&["--custody", "standard"]).await?;
    eprintln!("Checking private values and one-use asset transfers.");
    let space = Space {
        id: SpaceNumber(0),
        name: Label("persistent".into()),
    };
    let receipt = client
        .entity_writes(session.write(ENTITY_WRITES, now(), [Mutation::Create(space.into())]))
        .await?;
    let space = created(&receipt, |leaf| match leaf {
        Leaf::SpaceWrapper(w) => Some(w.value.id),
        _ => None,
    });
    client.appoint_space_admin(space, now()).await?;
    let (write, generated) = Client::generated_value(
        &session,
        now(),
        p::GeneratePassword {
            key: "e2e-private".into(),
            space: p::GeneratePasswordSpace::NamedSpace(p::NamedSpace { id: space.0 }),
            directory_id: None,
            length: 32,
            include_symbols: false,
        },
    )?;
    let receipt = client.secret_value(write, generated).await?;
    let secret = created(&receipt, |leaf| match leaf {
        Leaf::SecretWrapper(w) => {
            assert!(w.value.redacted.sealed.is_none());
            Some(SecretRef {
                secret_id: w.value.unredacted.id,
                version: PositiveU32(1),
            })
        }
        _ => None,
    });
    let mut placement = created(&receipt, |leaf| match leaf {
        Leaf::SecretPlacementWrapper(w) => Some(w.value.clone()),
        _ => None,
    });
    assert_eq!(placement.unredacted.secret_id, secret.secret_id);
    placement.redacted.key = FileName("e2e-renamed".into());
    client
        .entity_writes(session.write(
            ENTITY_WRITES,
            now(),
            [Mutation::Update {
                entity: placement.into(),
                version: 2,
            }],
        ))
        .await?;
    let plain = client
        .reveal(
            secret.clone(),
            &client.release_signer(),
            auth::custodian::signed_for_scope,
        )
        .await?;
    assert_eq!(plain.len(), 32);
    let bytes = b"hello-from-asset-page";
    let content_id = cluster.upload(&client, bytes).await?;
    let asset = files::create_asset(space, FileName("e2e.txt".into()), None, content_id);
    let receipt = client
        .entity_writes(session.write(ENTITY_WRITES, now(), asset))
        .await?;
    let asset = created(&receipt, |leaf| match leaf {
        Leaf::AssetViewWrapper(w) => Some(w.value.asset.id),
        _ => None,
    });
    cluster.download(&client, asset, bytes).await?;
    primary.child.kill().await?;
    let (_primary, _) = cluster.start(false).await?;
    let client = cluster.connect().await?;
    check_wrong_key(&client).await?;
    let client = Operator::login(client, USER, &cluster.phrase).await?;
    let current = &client;
    assert_eq!(current.session.principal_id, session.principal_id);
    let view = Viewer::snapshot(client.state_snapshot().await?).unwrap();
    assert!(
        matches!(view.latest(EntityType::Asset, asset), Some(Leaf::AssetViewWrapper(v)) if v.value.asset.content_id==content_id)
    );
    assert!(matches!(
        view.latest(EntityType::AssetPlacement, asset),
        Some(Leaf::AssetPlacementWrapper(v)) if v.value.redacted.key.0 == "e2e.txt"
    ));
    assert!(
        view.vault_entry(Some(space.0), None, "e2e-private")
            .is_none()
    );
    assert!(matches!(
        view.vault_entry(Some(space.0), None, "e2e-renamed"),
        Some(Leaf::SecretWrapper(v)) if v.value.unredacted.id == secret.secret_id
            && v.metadata.authorship.version.0 == 1
    ));
    let again = client
        .reveal(
            secret.clone(),
            &client.release_signer(),
            auth::custodian::signed_for_scope,
        )
        .await?;
    assert!(again == plain);
    cluster.download(&client, asset, bytes).await?;
    client.logout().await?;
    assert!(matches!(
        client.head().await,
        Err(client::Error::Refused(_))
    ));
    Ok(())
}

#[tokio::test]
async fn standard_custody() -> Result {
    timeout(
        Duration::from_secs(90),
        enroll("standard", CustodySuite::Standard),
    )
    .await?
}
#[tokio::test]
async fn tdh2a_custody() -> Result {
    timeout(
        Duration::from_secs(90),
        enroll("tdh2a", CustodySuite::Tdh2a),
    )
    .await?
}

#[tokio::test]
async fn operator_pins_the_source_and_account_for_a_host_network_deployment() -> Result {
    let (_cluster, _leader, client, session, _) = bootstrap(&["--custody", "standard"]).await?;
    let local = SpaceServiceAccount {
        id: 0,
        space_id: SpaceNumber(1),
        name: Label("runner".into()),
    };
    let shared = ClusterServiceAccount {
        id: 0,
        name: Label("runner".into()),
    };
    let receipt = client
        .entity_writes(session.write(
            ENTITY_WRITES,
            now(),
            [
                Mutation::Create(local.into()),
                Mutation::Create(shared.into()),
            ],
        ))
        .await?;
    let local_id = created(&receipt, |leaf| match leaf {
        Leaf::SpaceServiceAccountWrapper(w) => Some(w.value.id),
        _ => None,
    });
    let shared_id = created(&receipt, |leaf| match leaf {
        Leaf::ClusterServiceAccountWrapper(w) => Some(w.value.id),
        _ => None,
    });
    assert_eq!(local_id, shared_id);
    // The native fixture records the two pins. The VM tests exercise image
    // transfer and execution against a running registry.
    let template = loadgen::deployment(&client, 1, now(), &hex::encode([7; 32])).await?;
    for (name, account) in [
        ("loadgen-local", ServiceAccountRef::space(local_id)),
        ("loadgen-shared", ServiceAccountRef::cluster(shared_id)),
    ] {
        let mut deployment = template.clone();
        deployment.unredacted.name = DeploymentName(name.into());
        deployment.unredacted.scheduling.running = false;
        deployment
            .unredacted
            .spec
            .as_container_mut()
            .service_account = Some(account.clone());
        let receipt = client
            .entity_writes(session.write(
                ENTITY_WRITES,
                now(),
                [Mutation::Create(deployment.into())],
            ))
            .await?;
        let spec = created(&receipt, |leaf| match leaf {
            Leaf::OptionalDeploymentWrapper(w) => {
                Some(w.value.as_ref()?.unredacted.spec.as_container().clone())
            }
            _ => None,
        });
        assert_eq!(spec.service_account, Some(account));
        assert_eq!(spec.artifact_sha256, Some([7; 32]));
        assert_eq!(spec.source_ref.version, PositiveU32(1));
    }
    Ok(())
}

#[tokio::test]
async fn assets_and_secrets_survive_a_crash() -> Result {
    timeout(Duration::from_secs(90), transfer()).await?
}

async fn release_source(client: &Operator, token: &SecretRef) -> Result<p::CustodySource> {
    let signer = client.release_signer();
    let head = client.verified_control(signer.cluster).await?.control_head;
    let (request, _) = client.release_request(token.clone(), &signer, head)?;
    Ok(client
        .reveal_secret_wire(request)
        .await?
        .content
        .custodian
        .source)
}

async fn restore(suite: &str) -> Result {
    let cluster = Cluster::new()?;
    let dir = cluster.dir.path();
    let backup = dir.join("backup");
    let (mut primary, root) = cluster
        .launch(
            true,
            "original",
            &[
                "--custody",
                suite,
                "--backup-directory",
                backup.to_str().unwrap(),
            ],
        )
        .await?;
    let root = root.unwrap();
    let words = dir.join("phrase");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&words)?
        .write_all(root.phrase.as_bytes())?;
    let client = cluster.connect().await?;
    operator::admit(&client, USER, &cluster.phrase, &root.phrase).await?;
    let client = Operator::login(client, USER, &cluster.phrase).await?;
    client.appoint_space_admin(SpaceNumber(1), now()).await?;
    let session = client.session.clone();
    let genesis = root.cluster;
    assert_eq!(hex::encode(session.cluster), genesis);
    let (write, generated) = Client::generated_value(
        &session,
        now(),
        p::GeneratePassword {
            key: "restore me".into(),
            space: p::GeneratePasswordSpace::NamedSpace(p::NamedSpace { id: 1 }),
            directory_id: None,
            length: 32,
            include_symbols: false,
        },
    )?;
    let frame = client.secret_value(write, generated).await?;
    let secret = created(&frame, |leaf| match leaf {
        Leaf::SecretWrapper(w) => Some(SecretRef {
            secret_id: w.value.unredacted.id,
            version: PositiveU32(1),
        }),
        _ => None,
    });
    let value = client
        .reveal(
            secret.clone(),
            &client.release_signer(),
            auth::custodian::signed_for_scope,
        )
        .await?;
    let scope = client.custodial_key(SPACE).await?;
    let before_source = release_source(&client, &secret).await?;
    let before = client.control_status().await?.coverage;
    let target = client.head().await?.seq.unwrap();
    let mut updates = client.follow_state().await?;
    loop {
        if let Some(status) = &updates.viewer.backup_status {
            assert!(status.error.is_empty(), "{}", status.error);
            if status.in_sync && status.remote_block_seq >= target as i64 {
                break;
            }
        }
        assert!(updates.advance().await?);
    }
    primary.child.kill().await?;
    let mut histories = fs::read_dir(backup.join("physical-v1"))?;
    let history = histories.next().unwrap()?.path();
    assert!(histories.next().is_none());
    let restored = dir.join("restored");
    let replace = || {
        let mut cmd = bin("opendeploy-node");
        cmd.args(["root", "replace-leader-identity", "--data"])
            .arg(&restored)
            .args(["--trusted-genesis", &genesis, "--phrase-file"])
            .arg(&words);
        cmd
    };
    let refused = replace().arg("--backup").arg(history).output().await?;
    assert!(!refused.status.success());
    assert!(!restored.join("node.keys").exists());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("pass --accept-head"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    let output = String::from_utf8(refused.stdout)?;
    let (_, head) = output
        .split_once("core head ")
        .ok_or("no head of the backup")?;
    let status = replace()
        .args(["--accept-head", head.lines().next().unwrap()])
        .stdout(Stdio::inherit())
        .status()
        .await?;
    assert!(status.success());
    let (_primary, _) = cluster
        .launch(false, "restored", &["--custody", suite])
        .await?;
    let client = cluster.connect().await?;
    let client = Operator::login(client, USER, &cluster.phrase).await?;
    let revealed = client
        .reveal(
            secret.clone(),
            &client.release_signer(),
            auth::custodian::signed_for_scope,
        )
        .await?;
    assert!(revealed == value);
    let current = client.custodial_key(SPACE).await?;
    assert_eq!(current.key.epoch.0, scope.key.epoch.0 + 1);
    assert_ne!(current.key.id, scope.key.id);
    let after = client.control_status().await?.coverage;
    assert!(after.guard_keys.iter().any(|guard| {
        guard.current
            && !before
                .guard_keys
                .iter()
                .any(|old| old.guard_key_id == guard.guard_key_id)
    }));
    let restored_source = release_source(&client, &secret).await?;
    match scope.suite {
        CustodySuite::Standard => assert_eq!(restored_source, before_source),
        CustodySuite::Tdh2a => {
            assert!(matches!(
                restored_source.holder,
                p::CustodySourceHolder::CustodianPairId(_)
            ));
            assert_ne!(restored_source, before_source);
        }
    }
    assert!(client.head().await?.seq.unwrap() >= target);
    Ok(())
}

#[tokio::test]
async fn backup_restores_admin_and_encrypted_secret() -> Result {
    timeout(Duration::from_secs(90), restore("standard")).await?
}

#[tokio::test]
async fn recovery_reestablishes_tdh2a_pairs() -> Result {
    timeout(Duration::from_secs(90), restore("tdh2a")).await?
}
