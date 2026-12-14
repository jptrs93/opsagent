use anyhow::{Context, Result, ensure};
use client::{
    http2,
    payload::{NewAdmin, RootProof},
    websocket,
};
use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

const PRIMARY: &str = env!("CARGO_BIN_EXE_opendeploy-primary");

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn self_hosted_root_recovery_and_local_member() -> Result<()> {
    tokio::time::timeout(Duration::from_secs(90), exercise()).await?
}

async fn exercise() -> Result<()> {
    let root = tempfile::tempdir()?;
    let data = root.path().join("data");
    let backup = root.path().join("copy");
    let web = root.path().join("site");
    fs::create_dir(&web)?;
    fs::write(web.join("index.html"), "ui")?;
    fs::write(web.join("test.wasm"), b"wasm")?;
    let mut child = Running(
        Command::new(PRIMARY)
            .args([
                "--http",
                "127.0.0.1:0",
                "--cluster",
                "127.0.0.1:0",
                "--data",
            ])
            .arg(&data)
            .arg("--web")
            .arg(&web)
            .arg("--backup-directory")
            .arg(&backup)
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut lines = BufReader::new(child.0.stdout.take().unwrap()).lines();
    let mut next = |what: &str| -> Result<String> {
        let line = lines.next().context("primary exited")??;
        Ok(line
            .strip_prefix(what)
            .context("unexpected startup output")?
            .into())
    };
    let initial = next("Root key: ")?;
    let cluster = next("Cluster listening on ")?;
    let web = next("Listening on http://")?;
    let url = format!("http://{web}");
    for route in [
        "invite/u_1.key",
        "recover/r_2.key",
        "node-invite/n_1.key",
        "dashboard",
    ] {
        assert_eq!(
            reqwest::get(format!("{url}/{route}")).await?.text().await?,
            "ui"
        );
    }
    assert_eq!(
        reqwest::get(format!("{url}/test.wasm")).await?.headers()["content-type"],
        "application/wasm"
    );
    assert_eq!(
        reqwest::get(format!("{url}/releases/master.key"))
            .await?
            .status(),
        404
    );
    let member = data.join("member");
    let ca = fs::read(member.join("ca.pem"))?;
    let key = fs::read(member.join("key.pem"))?;
    let tls = http2::identity(&ca, &fs::read(member.join("cert.pem"))?, &key)?;
    let (local, pump) = http2::connect(cluster, "primary", tls, |_| {}).await?;
    tokio::spawn(pump);
    let following = local.client.follow_node_state().await?;
    ensure!(following.projection.block_seq > 0);
    let (session, driver) = websocket::connect(&format!("ws://{web}/tunnel"))
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    tokio::spawn(driver);
    session
        .create_root_admin(NewAdmin {
            proof: RootProof {
                root_key: initial.clone(),
            },
            name: "admin".into(),
            password: Some("green tree on a hill".into()),
        })
        .await?;
    let mut stream = session.follow_state().await?;
    assert_eq!(stream.viewer.placement_nodes(1).collect::<Vec<_>>(), [1]);
    let rotated = session.rotate_root_key().await?;
    let seq = session
        .state_snapshot()
        .await?
        .block
        .unwrap()
        .block
        .block_seq
        .0;
    while !stream
        .viewer
        .backup_status
        .as_ref()
        .is_some_and(|b| b.in_sync && b.remote_block_seq >= seq as i64 && b.files > 0)
    {
        ensure!(stream.advance().await?);
    }
    drop(child);
    let machine = data.join("master.key");
    assert_eq!(fs::metadata(&machine)?.permissions().mode() & 0o777, 0o600);
    ensure!(!data.join("first-start.key").exists());
    let history = fs::read_dir(backup.join("physical-v1"))?
        .next()
        .unwrap()?
        .path();
    let data = root.path().join("restored");
    runtime::backup::restore(&history, &data, runtime::backup::Selection::Single)?;
    let machine = data.join("master.key");
    let member = data.join("member");
    let proof = root.path().join("proof");
    let restore = |proof: &Path| {
        Command::new(PRIMARY)
            .args(["--init-only", "--data"])
            .arg(&data)
            .arg("--root-key-file")
            .arg(proof)
            .output()
    };
    fs::write(&proof, initial)?;
    ensure!(!restore(&proof)?.status.success());
    ensure!(!machine.exists());
    fs::write(&proof, format!("{}\n", rotated.root_key))?;
    let result = restore(&proof)?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read(member.join("ca.pem"))?, ca);
    assert_eq!(fs::read(member.join("key.pem"))?, key);
    ensure!(
        Command::new(PRIMARY)
            .args(["--init-only", "--data"])
            .arg(&data)
            .status()?
            .success()
    );
    Ok(())
}
