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

async fn bootstrap() -> Result<(Cluster, Process, Client, p::SessionInfo)> {
    let cluster = Cluster::new()?;
    let (primary, root) = cluster.start(true).await?;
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

async fn enroll() -> Result {
    let (cluster, mut primary, client, session) = bootstrap().await?;
    let mut stream = client.follow_state().await?;
    eprintln!("Admin created. Checking live state and worker enrollment.");
    let invite = NodeInvite {
        id: 0,
        label: "E2E workers".into(),
        link_key: "t".repeat(32),
        uses: 0,
        max_uses: Some(PositiveU32(1)),
        revoked_at: None,
        expires_at: None,
    };
    let receipt = client
        .entity_writes(session.write(now(), [Mutation::Create(invite.clone().into())]))
        .await?;
    let id = created(&receipt, |leaf| match leaf {
        Leaf::NodeInviteWrapper(w) => Some(w.value.id),
        _ => None,
    });
    let fingerprint = hex::encode(client.cluster_ca_fingerprint().await?);
    let link = cluster.url(&format!(
        "/node-invite/n_{id}.{}?ca=sha256:{fingerprint}",
        invite.link_key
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
    assert_eq!(node.status, NodeLifecycleStatus::EnrollmentRequested);
    assert_eq!(node.reported.identifier, identity);
    node.operator.name = Label("worker-1".into());
    node.operator.enrolled_time = Some(now());
    node.status = NodeLifecycleStatus::MemberNormal;
    client
        .entity_writes(session.write(
            now(),
            [Mutation::Update {
                entity: node.into(),
                version: 2,
            }],
        ))
        .await?;
    worker.wait_for("Following node 2 at block ").await?;
    let view = stream.stop().await?;
    let Some(Leaf::NodeInviteWrapper(row)) = view.latest(EntityType::NodeInvite, id) else {
        panic!("invite missing")
    };
    assert_eq!(row.value.uses, 1);

    eprintln!("Restarting both processes with their existing data.");
    worker.child.kill().await?;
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
        matches!(view.latest(EntityType::Node, 2), Some(Leaf::NodeWrapper(v)) if v.value.reported.identifier==identity)
    );
    let mut worker = cluster.worker(&member, None)?;
    worker.wait_for("Following node 2 at block ").await?;
    Ok(())
}

async fn transfer() -> Result {
    let (cluster, mut primary, client, session) = bootstrap().await?;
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
        .generate_secret(p::GeneratePassword {
            key: "e2e-private".into(),
            space: p::GeneratePasswordSpace::NamedSpace(p::NamedSpace { id: space.0 }),
            directory_id: None,
            length: 32,
            include_symbols: false,
        })
        .await?;
    let secret = created(&receipt, |leaf| match leaf {
        Leaf::SecretWrapper(w) => {
            assert!(w.value.sealed.is_none() && w.value.value.is_none());
            Some(SecretRef {
                secret_id: w.value.id,
                version: PositiveU32(1),
            })
        }
        _ => None,
    });
    let plain = client.reveal_secret(secret.clone()).await?;
    assert_eq!(plain.len(), 32);
    let bytes = b"hello-from-asset-page";
    let content_id = cluster.upload(&client, bytes).await?;
    let asset = Asset {
        id: 0,
        space_id: space,
        fs: AssetFs {
            key: FileName("e2e.txt".into()),
            directory_id: None,
        },
        content_id,
    };
    let receipt = client
        .entity_writes(session.write(now(), [Mutation::Create(asset.into())]))
        .await?;
    let asset = created(&receipt, |leaf| match leaf {
        Leaf::AssetViewWrapper(w) => Some(w.value.asset.id),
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
        matches!(view.latest(EntityType::Asset, asset), Some(Leaf::AssetViewWrapper(v)) if v.value.asset.content_id==content_id)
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
async fn enroll_approve_and_reconnect() -> Result {
    timeout(Duration::from_secs(90), enroll()).await?
}

#[tokio::test]
async fn assets_and_secrets_survive_a_crash() -> Result {
    timeout(Duration::from_secs(90), transfer()).await?
}

async fn restore() -> Result {
    let cluster = Cluster::new()?;
    let dir = cluster.dir.path();
    let backup = dir.join("backup");
    let (mut primary, key) = cluster
        .launch(
            true,
            "original",
            &["--backup-directory", backup.to_str().unwrap()],
        )
        .await?;
    let key = key.unwrap();
    let proof = dir.join("proof");
    fs::write(&proof, &key.root_key)?;
    let client = cluster.connect().await?;
    client
        .create_root_admin(p::NewAdmin {
            proof: key,
            name: USER.into(),
            password: Some(PASSWORD.into()),
        })
        .await?;
    let frame = client
        .generate_secret(p::GeneratePassword {
            key: "restore me".into(),
            space: p::GeneratePasswordSpace::NamedSpace(p::NamedSpace { id: 1 }),
            directory_id: None,
            length: 32,
            include_symbols: false,
        })
        .await?;
    let secret = created(&frame, |leaf| match leaf {
        Leaf::SecretWrapper(w) => Some(SecretRef {
            secret_id: w.value.id,
            version: PositiveU32(1),
        }),
        _ => None,
    });
    let value = client.reveal_secret(secret.clone()).await?;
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
    assert!(client.head().await?.seq.unwrap() >= target);
    Ok(())
}

#[tokio::test]
async fn backup_restores_admin_and_encrypted_secret() -> Result {
    timeout(Duration::from_secs(75), restore()).await?
}
