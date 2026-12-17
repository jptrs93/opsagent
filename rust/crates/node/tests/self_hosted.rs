use anyhow::{Context, Result, ensure};
use client::{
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

const PRIMARY: &str = env!("CARGO_BIN_EXE_opendeploy-node");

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
    let releases = root.path().join("releases");
    fs::create_dir(&releases)?;
    let worker = "opendeploy-node-1.2.3-linux-amd64";
    let child_name = "opendeploy-reconciler-1.2.3-linux-amd64";
    fs::write(releases.join(worker), b"worker")?;
    fs::write(releases.join(format!("{worker}.sha256")), "ac".repeat(32))?;
    let web = root.path().join("site");
    fs::create_dir(&web)?;
    fs::write(web.join("index.html"), "ui")?;
    fs::write(web.join("test.wasm"), b"wasm")?;
    let public = std::net::TcpListener::bind("127.0.0.1:0")?;
    let members = std::net::TcpListener::bind("127.0.0.1:0")?;
    let addresses = [
        public.local_addr()?.to_string(),
        members.local_addr()?.to_string(),
    ];
    drop((public, members));
    let init = Command::new(PRIMARY)
        .args([
            "init",
            "--write-trust",
            "trusted-primary",
            "--http",
            &addresses[0],
            "--cluster",
            &addresses[1],
            "--data",
        ])
        .arg(&data)
        .arg("--web")
        .arg(&web)
        .arg("--releases")
        .arg(&releases)
        .arg("--backup-directory")
        .arg(&backup)
        .output()?;
    ensure!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let initial = String::from_utf8(init.stdout)?
        .trim()
        .strip_prefix("Root key: ")
        .context("missing root key")?
        .to_owned();
    verify_genesis(
        &data,
        true,
        datamodel::entities::core::WriteTrust::TrustedPrimary,
    )?;
    let mut child = Running(
        Command::new(PRIMARY)
            .args(["run", "--observe-only", "--data"])
            .arg(&data)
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
    next("Cluster listening on ")?;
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
    next("Worker identity ")?;
    next("Following node 1 at block ")?;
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
    // The listing also holds what is published, which this check leaves aside.
    ensure!(session.releases("1.2.3".into()).await?.is_empty());
    fs::write(releases.join(child_name), b"child")?;
    fs::write(
        releases.join(format!("{child_name}.sha256")),
        "be".repeat(32),
    )?;
    let catalogue = session.releases("1.2.3".into()).await?;
    assert_eq!(catalogue.len(), 1);
    let pair = &catalogue[0].binaries[0];
    assert_eq!(pair.sha256, [0xac; 32]);
    assert_eq!(pair.reconciler_sha256, [0xbe; 32]);
    assert_eq!(
        reqwest::get(format!("{url}/releases/{child_name}"))
            .await?
            .text()
            .await?,
        "child"
    );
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
            .args(["init", "--data"])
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
            .args(["init", "--data"])
            .arg(&data)
            .status()?
            .success()
    );
    Ok(())
}

fn verify_genesis(
    data: &Path,
    worker: bool,
    mode: datamodel::entities::core::WriteTrust,
) -> Result<()> {
    use datamodel::entities::core::*;
    let log = blocklog::Log::open(data, 128 << 20)?;
    let reader = log.reader();
    let tenants = reader.tenants();
    assert_eq!(tenants.len(), 1);
    let id = tenants[0];
    assert_eq!(reader.head(&id), 1);
    // Rebuild from the log alone. No installer-written materialization can
    // hide a missing record or a second transaction after genesis.
    let mut engine = engine::Engine::create(
        data.join("verify.mat"),
        matstate::PageSize::new(16384).unwrap(),
    )?;
    engine.recover_controlled(&reader, id)?;
    let control = engine.control()?.unwrap().statement;
    assert_eq!(control.leader.node_id, 1);
    assert_eq!(control.policy.write_trust, mode);
    assert_eq!(
        engine.head().unwrap().seal.signature.is_empty(),
        mode == WriteTrust::TrustedPrimary
    );
    assert_eq!(
        engine
            .latest::<datamodel::entities::core::SystemConfig>(1)?
            .unwrap()
            .value
            .unwrap()
            .unredacted
            .settings
            .retention,
        datamodel::entities::core::RetentionPolicy::forever()
    );
    let node = engine.latest::<Node>(1)?.unwrap().value.unwrap();
    assert_eq!(node.unredacted.signing_public_key.0.len(), 32);
    assert_eq!(node.unredacted.worker(), worker);
    assert_eq!(
        engine
            .latest::<AuthzGrantTemplate>(1)?
            .unwrap()
            .value
            .unwrap()
            .name
            .0,
        "cluster_admin"
    );
    assert_eq!(
        engine
            .latest::<AuthzGrantTemplate>(2)?
            .unwrap()
            .value
            .unwrap()
            .name
            .0,
        "space_admin"
    );
    assert_eq!(
        engine
            .latest::<AuthzGrant>(1)?
            .unwrap()
            .value
            .unwrap()
            .builtin,
        AuthzGrantBuiltin::UserVisibility
    );
    assert!(
        engine
            .latest::<NodeAccessPolicy>(1)?
            .unwrap()
            .value
            .is_some()
    );
    assert!(
        engine
            .latest::<SpaceDomainPolicy>(1)?
            .unwrap()
            .value
            .is_some()
    );
    assert!(engine.latest::<SystemConfig>(1)?.unwrap().value.is_some());
    assert!(engine.latest::<Space>(0)?.is_none());
    assert_eq!(
        engine.latest::<Space>(1)?.unwrap().value.unwrap().name.0,
        "global"
    );
    let root = engine.root_records()?.pop().unwrap();
    let copies = engine.recovery_copies(root)?;
    assert_eq!(copies.slots.len(), 2);
    assert!(copies.custody.is_empty());
    let epochs = engine.records::<CustodialKey>()?;
    assert_eq!(epochs.len(), 2);
    assert_eq!(epochs[0].space_id, None);
    assert_eq!(epochs[1].space_id, Some(SpaceNumber(1)));
    assert!(
        epochs
            .iter()
            .all(|k| k.epoch.0 == 1 && k.public_key().is_none())
    );
    assert_eq!(engine.records::<SecretKeyslot>()?.len(), 4);
    let assignment = engine.assignment(1)?.unwrap();
    assert!(assignment.covers(None) && assignment.covers(Some(SpaceNumber(1))));
    let status = node.redacted.reported.key_material.unwrap();
    assert_eq!(status.machine_slots.len(), 2);
    assert!(status.private_keys.is_empty());
    assert!(engine.records::<CustodianPair>()?.is_empty());
    engine.close()?;
    Ok(())
}

#[test]
fn primary_only_has_no_containers_and_run_cannot_create_a_cluster() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let init = Command::new(PRIMARY)
        .args(["init", "--no-local-worker", "--data"])
        .arg(dir.path())
        .output()?;
    ensure!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    verify_genesis(
        dir.path(),
        false,
        datamodel::entities::core::WriteTrust::VerifiedWrites,
    )?;
    // The agent of a node with no capability is a member of the feed too.
    assert!(dir.path().join("member/key.pem").exists());
    let empty = tempfile::tempdir()?;
    fs::copy(dir.path().join("run.json"), empty.path().join("run.json"))?;
    let missing = Command::new(PRIMARY)
        .args(["run", "--data"])
        .arg(empty.path())
        .output()?;
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("primary log is empty"));
    assert!(!empty.path().join("master.key").exists());
    Ok(())
}
