//! Public clients and child processes only. The primary owns all log, key and state files.
use client::{Client, msg, payload as p, viewer::Viewer};
use datamodel::{
    entities::core::*,
    operations::{EntityType, Mutation},
    wire::{BlockFrame, CoreStateLeafValue as Leaf},
};
use std::{
    env, fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    time::timeout,
};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const USER: &str = "E2E Operator";
const PASSWORD: &str = "e2e-operator-password";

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

struct Cluster {
    dir: tempfile::TempDir,
    web: String,
    cluster: String,
    http: reqwest::Client,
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
            http: reqwest::Client::builder().no_proxy().build()?,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.web)
    }

    async fn start(&self, first: bool) -> Result<(Process, Option<p::RootProof>)> {
        self.launch(first, "primary", &[]).await
    }

    async fn launch(
        &self,
        first: bool,
        path: &str,
        args: &[&str],
    ) -> Result<(Process, Option<p::RootProof>)> {
        let data = self.dir.path().join(path);
        let mut key = None;
        if first || !args.is_empty() {
            let init = bin("opendeploy-node")
                .arg("init")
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
                key = Some(p::RootProof {
                    root_key: String::from_utf8(init.stdout)?
                        .trim()
                        .strip_prefix("Root key: ")
                        .ok_or("missing root")?
                        .into(),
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
        Ok((primary, key))
    }

    async fn connect(&self) -> Result<Client> {
        let (client, driver) = client::websocket::connect(&format!("ws://{}/tunnel", self.web))
            .await
            .map_err(|e| format!("opening web tunnel: {e:?}"))?;
        tokio::spawn(driver);
        Ok(client)
    }

    fn worker(&self, data: &Path, invite: Option<&str>) -> Result<Process> {
        let mut cmd = bin("opendeploy-node");
        cmd.args(["worker", "--observe-only", "--data-dir"])
            .arg(data)
            .args(["--cluster-addr", &self.cluster])
            .env("OPENDEPLOY_UNDERLAY_ADDRESS", "127.0.0.1")
            .env_remove("OPENDEPLOY_NODE_INVITE");
        if let Some(link) = invite {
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

fn password(password: &str) -> p::PasswordCredentials {
    p::PasswordCredentials {
        username: USER.into(),
        password: password.into(),
    }
}

async fn bootstrap(suite: &str) -> Result<(Cluster, Process, Client, p::SessionInfo)> {
    let cluster = Cluster::new()?;
    let (primary, root) = cluster
        .launch(true, "primary", &["--custody", suite])
        .await?;
    let client = cluster.connect().await?;
    assert!(matches!(
        client.head().await,
        Err(client::Error::Refused(_))
    ));
    let login = client
        .create_root_admin(p::NewAdmin {
            proof: root.unwrap(),
            name: USER.into(),
            password: Some(PASSWORD.into()),
        })
        .await?;
    Ok((cluster, primary, client, login.session))
}

async fn release_pair(client: &Client, pin: &SecretRef) -> Result<p::CustodySource> {
    let context = client.prepare_reveal(pin.clone()).await?;
    let recipient = custody::Recipient::new().unwrap();
    let reply = client
        .reveal_secret_wire(recipient.request(context.clone()))
        .await?;
    let p::ReleasedValueContent::CustodialRelease(release) = reply.content else {
        panic!("unprotected space secret")
    };
    let pair = release.custodian.source;
    if let Some(primary) = &release.primary {
        assert_eq!(primary.source, pair)
    }
    assert_eq!(
        release.primary.is_none(),
        release.parts.custody.suite == CustodySuite::Standard
    );
    assert!(recipient.decrypt(context, *release).unwrap() == b"test-worker-custody");
    Ok(pair)
}

async fn enroll(suite: &str, expected: CustodySuite) -> Result {
    let (cluster, mut primary, client, session) = bootstrap(suite).await?;
    let initial = client.custodial_key(1).await?;
    assert_eq!(initial.suite, expected);
    assert_eq!(initial.key.epoch.0, 1);
    let secret = Secret::from(datamodel::entities::core::LogicalSecret {
        id: 0,
        key: FileName("custody-e2e".into()),
        space_id: Some(SpaceNumber(1)),
        directory_id: None,
        sealed: None,
        value: Some(NonEmptyBytes(b"test-worker-custody".to_vec())),
    });
    let receipt = client
        .secret_value(session.write(now(), [Mutation::Create(secret.into())]))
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
        link_key: "t".repeat(32),
        uses: 0,
        max_uses: Some(PositiveU32(1)),
        revoked_at: None,
        expires_at: None,
    });
    let receipt = client
        .entity_writes(session.write(now(), [Mutation::Create(invite.clone().into())]))
        .await?;
    let id = created(&receipt, |leaf| match leaf {
        Leaf::NodeInviteWrapper(w) => Some(w.value.unredacted.id),
        _ => None,
    });
    let fingerprint = hex::encode(client.cluster_ca_fingerprint().await?);
    let link = cluster.url(&format!(
        "/node-invite/n_{id}.{}?ca=sha256:{fingerprint}",
        invite.redacted.link_key
    ));
    let member = cluster.dir.path().join("worker");
    let mut worker = cluster.worker(&member, Some(&link))?;
    let identity = worker.wait_for("Worker identity ").await?;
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
    assert_eq!(node.unredacted.reported.identifier, identity);
    node.unredacted.operator.name = Label("worker-1".into());
    node.unredacted.operator.enrolled_time = Some(now());
    node.unredacted.status = NodeLifecycleStatus::MemberActive;
    client
        .entity_writes(session.write(
            now(),
            [Mutation::Update {
                entity: node.into(),
                version: 2,
            }],
        ))
        .await?;
    worker.wait_for("Custody ready on node 2").await?;
    let remote = release_pair(&client, &pin).await?;
    assert_ne!(remote, local);
    let view = stream.stop().await?;
    let Some(Leaf::NodeInviteWrapper(row)) = view.latest(EntityType::NodeInvite, id) else {
        panic!("invite missing")
    };
    assert_eq!(row.value.unredacted.uses, 1);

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
    assert!(matches!(
        client.password_login(password("wrong")).await,
        Err(client::Error::Refused(_))
    ));
    let current = client.password_login(password(PASSWORD)).await?;
    assert_eq!(current.session.principal_id, session.principal_id);
    let view = Viewer::snapshot(client.state_snapshot().await?).unwrap();
    assert!(
        matches!(view.latest(EntityType::Node, 2), Some(Leaf::NodeWrapper(v)) if v.value.unredacted.reported.identifier==identity)
    );
    let mut worker = cluster.worker(&member, None)?;
    worker.wait_for("Custody ready on node 2").await?;
    let fresh = release_pair(&client, &pin).await?;
    assert_eq!(fresh, remote);
    assert_ne!(fresh, local);

    // Test loss of the temporary worker's local wrapping key. Its identity
    // survives, but the old sealed material cannot be reused.
    worker.child.kill().await?;
    fs::remove_file(member.join("member/custody.key"))?;
    let mut worker = cluster.worker(&member, None)?;
    worker.wait_for("Custody ready on node 2").await?;
    let repaired = release_pair(&client, &pin).await?;
    assert_ne!(repaired, local);
    assert_eq!(repaired == fresh, expected == CustodySuite::Standard);
    assert_eq!(client.custodial_key(1).await?, initial);
    let view = Viewer::snapshot(client.state_snapshot().await?).unwrap();
    let Some(Leaf::NodeWrapper(row)) = view.latest(EntityType::Node, 2) else {
        panic!("missing member")
    };
    let mut node = row.value.clone();
    let report = node
        .redacted
        .reported
        .key_material
        .take()
        .expect("member reported custody");
    assert!(report.primary_shares.is_empty() && report.machine_slots.is_empty());
    match repaired {
        p::CustodySource::CustodyAssignmentId(_) => {
            assert!(report.private_keys.contains(&initial.key.id))
        }
        p::CustodySource::CustodianPairId(id) => assert!(report.custodian_shares.contains(&id)),
    }
    // An operator can edit a node from a projection with its inventory omitted.
    node.unredacted.status = NodeLifecycleStatus::MemberEvicted;
    client
        .entity_writes(current.session.write(
            now(),
            [Mutation::Update {
                entity: node.into(),
                version: row.metadata.authorship.version.0 + 1,
            }],
        ))
        .await?;
    let next = client.custodial_key(1).await?;
    if expected == CustodySuite::Standard {
        assert_eq!(next.key.epoch.0, 2);
        assert_ne!(next.key.public_key(), initial.key.public_key());
    } else {
        assert_eq!(next, initial);
    }
    let after = release_pair(&client, &pin).await?;
    assert_ne!(after, repaired);
    let new = Secret::from(datamodel::entities::core::LogicalSecret {
        id: 0,
        key: FileName("after-eviction".into()),
        space_id: Some(SpaceNumber(1)),
        directory_id: None,
        sealed: None,
        value: Some(NonEmptyBytes(b"test-worker-custody".to_vec())),
    });
    if expected == CustodySuite::Standard {
        let mut stale = new.clone();
        let raw = stale.redacted.value.take().unwrap();
        let write = current
            .session
            .write(now(), [Mutation::Create(stale.into())]);
        let origin = write
            .custody_origin(datamodel::operation_id::client::SECRET_VALUE)
            .unwrap();
        let parts = custody::encrypt(initial, origin, &raw.0).unwrap();
        assert!(
            client
                .secret_value_wire(p::SecretWrite {
                    write,
                    parts: Some(parts)
                })
                .await
                .is_err()
        );
    }
    let receipt = client
        .secret_value(current.session.write(now(), [Mutation::Create(new.into())]))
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
        client.password_login(password(PASSWORD)).await?;
        assert_eq!(client.custodial_key(1).await?, next);
        release_pair(&client, &pin).await?;
        release_pair(&client, &new_pin).await?;
    }
    Ok(())
}

async fn transfer() -> Result {
    let (cluster, mut primary, client, session) = bootstrap("standard").await?;
    eprintln!("Checking private values and one-use asset transfers.");
    let space = Space {
        id: SpaceNumber(0),
        name: Label("persistent".into()),
    };
    let receipt = client
        .entity_writes(session.write(now(), [Mutation::Create(space.into())]))
        .await?;
    let space = created(&receipt, |leaf| match leaf {
        Leaf::SpaceWrapper(w) => Some(w.value.id),
        _ => None,
    });
    let receipt = client
        .generate_secret(
            &session,
            now(),
            p::GeneratePassword {
                key: "e2e-private".into(),
                space: p::GeneratePasswordSpace::NamedSpace(p::NamedSpace { id: space.0 }),
                directory_id: None,
                length: 32,
                include_symbols: false,
            },
        )
        .await?;
    let secret = created(&receipt, |leaf| match leaf {
        Leaf::SecretWrapper(w) => {
            assert!(w.value.redacted.sealed.is_none() && w.value.redacted.value.is_none());
            Some(SecretRef {
                secret_id: w.value.unredacted.id,
                version: PositiveU32(1),
            })
        }
        _ => None,
    });
    let plain = client.reveal_secret(secret.clone()).await?;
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
        .entity_writes(session.write(now(), [Mutation::Create(asset.into())]))
        .await?;
    let asset = created(&receipt, |leaf| match leaf {
        Leaf::AssetViewWrapper(w) => Some(w.value.asset.unredacted.id),
        _ => None,
    });
    cluster.download(&client, asset, bytes).await?;
    primary.child.kill().await?;
    let (_primary, _) = cluster.start(false).await?;
    let client = cluster.connect().await?;
    assert!(matches!(
        client.password_login(password("wrong")).await,
        Err(client::Error::Refused(_))
    ));
    let current = client.password_login(password(PASSWORD)).await?;
    assert_eq!(current.session.principal_id, session.principal_id);
    let view = Viewer::snapshot(client.state_snapshot().await?).unwrap();
    assert!(
        matches!(view.latest(EntityType::Asset, asset), Some(Leaf::AssetViewWrapper(v)) if v.value.asset.unredacted.content_id==content_id)
    );
    assert!(client.reveal_secret(secret).await? == plain);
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
    let (mut primary, key) = cluster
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
    let key = key.unwrap();
    let proof = dir.join("proof");
    fs::write(&proof, &key.root_key)?;
    let client = cluster.connect().await?;
    let session = client
        .create_root_admin(p::NewAdmin {
            proof: key,
            name: USER.into(),
            password: Some(PASSWORD.into()),
        })
        .await?
        .session;
    let frame = client
        .generate_secret(
            &session,
            now(),
            p::GeneratePassword {
                key: "restore me".into(),
                space: p::GeneratePasswordSpace::NamedSpace(p::NamedSpace { id: 1 }),
                directory_id: None,
                length: 32,
                include_symbols: false,
            },
        )
        .await?;
    let secret = created(&frame, |leaf| match leaf {
        Leaf::SecretWrapper(w) => Some(SecretRef {
            secret_id: w.value.unredacted.id,
            version: PositiveU32(1),
        }),
        _ => None,
    });
    let value = client.reveal_secret(secret.clone()).await?;
    let scope = client.custodial_key(1).await?;
    let inventory = |viewer: &Viewer| {
        let Some(Leaf::NodeWrapper(n)) = viewer.latest(EntityType::Node, 1) else {
            panic!("missing primary")
        };
        n.value.redacted.reported.key_material.clone().unwrap()
    };
    let before = inventory(&Viewer::snapshot(client.state_snapshot().await?).unwrap());
    let rotated = client.rotate_root_key().await?;
    fs::write(&proof, &rotated.root_key)?;
    assert_eq!(client.custodial_key(1).await?, scope);
    assert_eq!(
        inventory(&Viewer::snapshot(client.state_snapshot().await?).unwrap()),
        before
    );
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
    let status = bin("opendeploy-node")
        .arg("restore")
        .stdout(Stdio::inherit())
        .arg(history)
        .arg(&restored)
        .arg("--single")
        .status()
        .await?;
    assert!(status.success());
    assert!(!restored.join("master.key").exists());
    let (_primary, _) = cluster
        .launch(
            false,
            "restored",
            &["--root-key-file", proof.to_str().unwrap()],
        )
        .await?;
    let client = cluster.connect().await?;
    client.password_login(password(PASSWORD)).await?;
    assert!(client.reveal_secret(secret).await? == value);
    assert_eq!(client.custodial_key(1).await?, scope);
    let after = inventory(&Viewer::snapshot(client.state_snapshot().await?).unwrap());
    assert_eq!(after.machine_slots.len(), 2);
    assert_ne!(before.machine_slots, after.machine_slots);
    match scope.suite {
        CustodySuite::Standard => {
            assert!(after.primary_shares.is_empty() && after.custodian_shares.is_empty());
            assert_eq!(after.private_keys, before.private_keys);
            assert!(after.private_keys.contains(&scope.key.id));
        }
        CustodySuite::Tdh2a => {
            assert!(after.private_keys.is_empty());
            assert_eq!(after.custodian_shares, after.primary_shares);
            assert_eq!(after.primary_shares.len(), 2);
            assert!(
                after
                    .primary_shares
                    .iter()
                    .all(|id| !before.primary_shares.contains(id))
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
