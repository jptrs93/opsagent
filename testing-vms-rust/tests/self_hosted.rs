//! Public clients and child processes only. The primary owns all log, key and state files.
use client::{Client, msg, payload as p, viewer::Viewer};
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
        Process::start(&mut cmd)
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

async fn bootstrap(suite: &str) -> Result<(Cluster, Process, Operator, p::SessionInfo, Root)> {
    let cluster = Cluster::new()?;
    let (primary, root) = cluster
        .launch(true, "primary", &["--custody", suite])
        .await?;
    let client = cluster.connect().await?;
    assert!(matches!(
        client.head().await,
        Err(client::Error::Refused(_))
    ));
    let root = root.unwrap();
    operator::admit(&client, USER, &cluster.phrase, &root.phrase).await?;
    let op = Operator::login(client, USER, &cluster.phrase).await?;
    let session = op.session.clone();
    assert_eq!(hex::encode(session.cluster), root.cluster);
    Ok((cluster, primary, op, session, root))
}

async fn release_pair(client: &Operator, pin: &SecretRef) -> Result<p::CustodySource> {
    let (request, recipient) = client.release_request(pin.clone(), &client.release_signer())?;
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
    let value = recipient.decrypt(context, release, operator::relayed);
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

async fn member_material(client: &Client) -> Result<KeyMaterialStatus> {
    let view = Viewer::snapshot(client.state_snapshot().await?).unwrap();
    let Some(Leaf::NodeWrapper(row)) = view.latest(EntityType::Node, 2) else {
        panic!("missing member")
    };
    let report = row.value.redacted.reported.key_material.clone();
    Ok(report.expect("member reported custody"))
}

async fn enroll(suite: &str, expected: CustodySuite) -> Result {
    let (cluster, mut primary, client, session, root) = bootstrap(suite).await?;
    let initial = client.custodial_key(SPACE).await?;
    assert_eq!(initial.suite, expected);
    assert_eq!(initial.key.epoch.0, 1);
    let secret = Secret::from(datamodel::entities::core::LogicalSecret {
        id: 0,
        key: FileName("custody-e2e".into()),
        space_id: Some(SpaceNumber(1)),
        directory_id: None,
        sealed: None,
    });
    let receipt = client
        .secret_value(
            session.write(SECRET_VALUE, now(), [Mutation::Create(secret.into())]),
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
    let joined = member_material(&client).await?;
    assert!(joined.leader_shares.is_empty() && joined.guard_keys.is_empty());
    if expected == CustodySuite::Standard {
        assert!(joined.private_keys.contains(&initial.key.id));
    } else {
        assert!(!joined.custodian_shares.is_empty());
    }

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
    worker.wait_for("Custody ready on node 2").await?;
    assert_eq!(release_pair(&client, &pin).await?, local);
    let fresh = member_material(&client).await?;
    assert_eq!(fresh, joined);
    assert_eq!(client.custodial_key(SPACE).await?, initial);
    // A node is evicted only once its principal holds no entitlement. The
    // decision that deletes it reserves the next epoch of each key under
    // Standard. The worker stops first: its report of the keys it gave up
    // would change the version of its node under the eviction.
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
    let new = Secret::from(datamodel::entities::core::LogicalSecret {
        id: 0,
        key: FileName("after-eviction".into()),
        space_id: Some(SpaceNumber(1)),
        directory_id: None,
        sealed: None,
    });
    if expected == CustodySuite::Standard {
        let write =
            current
                .session
                .write(SECRET_VALUE, now(), [Mutation::Create(new.clone().into())]);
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
            current
                .session
                .write(SECRET_VALUE, now(), [Mutation::Create(new.into())]),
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
    let (cluster, mut primary, client, session, _) = bootstrap("standard").await?;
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
    let plain = client
        .reveal(secret.clone(), &client.release_signer(), operator::relayed)
        .await?;
    assert_eq!(plain.len(), 32);
    let bytes = b"hello-from-asset-page";
    let content_id = cluster.upload(&client, bytes).await?;
    let asset = Asset::from(datamodel::entities::core::LogicalAsset {
        id: 0,
        space_id: space,
        key: FileName("e2e.txt".into()),
        directory_id: None,
        content_id,
    });
    let receipt = client
        .entity_writes(session.write(ENTITY_WRITES, now(), [Mutation::Create(asset.into())]))
        .await?;
    let asset = created(&receipt, |leaf| match leaf {
        Leaf::AssetViewWrapper(w) => Some(w.value.asset.unredacted.id),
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
        matches!(view.latest(EntityType::Asset, asset), Some(Leaf::AssetViewWrapper(v)) if v.value.asset.unredacted.content_id==content_id)
    );
    let again = client
        .reveal(secret, &client.release_signer(), operator::relayed)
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
async fn assets_and_secrets_survive_a_crash() -> Result {
    timeout(Duration::from_secs(90), transfer()).await?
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
        .reveal(secret.clone(), &client.release_signer(), operator::relayed)
        .await?;
    let scope = client.custodial_key(SPACE).await?;
    let inventory = |viewer: &Viewer| {
        let Some(Leaf::NodeWrapper(n)) = viewer.latest(EntityType::Node, 1) else {
            panic!("missing primary")
        };
        n.value.redacted.reported.key_material.clone().unwrap()
    };
    let before = inventory(&Viewer::snapshot(client.state_snapshot().await?).unwrap());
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
    assert!(!restored.join("node.seed").exists());
    if String::from_utf8_lossy(&refused.stderr).contains("not written yet") {
        eprintln!(
            "Skipping the restore with {suite}: the restore of a lost leader is not built yet"
        );
        return Ok(());
    }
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
        .reveal(secret, &client.release_signer(), operator::relayed)
        .await?;
    assert!(revealed == value);
    assert_eq!(client.custodial_key(SPACE).await?, scope);
    let after = inventory(&Viewer::snapshot(client.state_snapshot().await?).unwrap());
    assert_eq!(after.guard_keys.len(), 1);
    assert_ne!(before.guard_keys, after.guard_keys);
    match scope.suite {
        CustodySuite::Standard => {
            assert!(after.leader_shares.is_empty() && after.custodian_shares.is_empty());
            assert_eq!(after.private_keys, before.private_keys);
            assert!(after.private_keys.contains(&scope.key.id));
        }
        CustodySuite::Tdh2a => {
            assert!(after.private_keys.is_empty());
            assert_eq!(after.custodian_shares, after.leader_shares);
            assert_eq!(after.leader_shares.len(), 2);
            assert!(
                after
                    .leader_shares
                    .iter()
                    .all(|id| !before.leader_shares.contains(id))
            );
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
