use anyhow::{Context, Result, ensure};
use client::{msg::KeyLogin, payload as p, websocket};
use datamodel::control::{
    CustodyEntitlementSelectors as Selector, CustodyScopeIdKind, VerificationLevel, WriteTrust,
};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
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
    // The phrase goes to a file of the holder and is never printed.
    let words = root.path().join("phrase");
    let bundle = root.path().join("bundle");
    let create = Command::new(PRIMARY)
        .args(["root", "create", "--phrase-file"])
        .arg(&words)
        .arg("--bundle")
        .arg(&bundle)
        .output()?;
    ensure!(
        create.status.success(),
        "{}",
        String::from_utf8_lossy(&create.stderr)
    );
    ensure!(!String::from_utf8(create.stdout)?.contains("Root phrase"));
    let init = Command::new(PRIMARY)
        .args([
            "init",
            "--write-trust",
            "trusted-leader",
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
        .arg("--root-bundle")
        .arg(&bundle)
        .output()?;
    ensure!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let cluster = String::from_utf8(init.stdout)?
        .trim()
        .strip_prefix("Cluster ID: ")
        .context("missing cluster ID")?
        .to_owned();
    let genesis = verify_genesis(&data, true, WriteTrust::TrustedLeader, (1, 1))?;
    assert_eq!(hex::encode(genesis), cluster, "the printed cluster ID");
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
    ensure!(next("control checkpoint ")?.starts_with("1:"));
    next("Cluster listening on ")?;
    let web = next("Listening on http://")?;
    let url = format!("http://{web}");
    for route in [
        "invite/u_1.key",
        "recover/r_2.key",
        "node-invite/",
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
        reqwest::get(format!("{url}/releases/node.keys"))
            .await?
            .status(),
        404
    );
    let member = data.join("member");
    assert!(!member.join("ca.pem").exists());
    let seed = fs::read(data.join("node.keys"))?;
    next("Worker identity ")?;
    next("Following node 1 at block ")?;
    let (session, driver) = websocket::connect(&format!("ws://{web}/tunnel"))
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    tokio::spawn(driver);
    use datamodel::{authority, entities::core::*};
    use ring::signature::KeyPair;
    let ctx = session
        .auth_methods()
        .await?
        .admin
        .context("root context")?;
    ensure!(hex::encode(ctx.tenant) == cluster);
    let phrase = client::root::Phrase::parse(&fs::read_to_string(&words)?).context("phrase")?;
    let operator = client::root::Operator {
        client: session.clone(),
        cluster: ctx.tenant,
        checkpoint: None,
        keys: client::root::RootKeys::of(&phrase),
    };
    let position = operator.inventory().await?.position;
    assert_eq!((position.control_seq, position.control_head), (1, genesis));
    let signing = admin_key::phrase::generate().context("generate signing phrase")?;
    let login_key =
        admin_key::phrase::derive(&signing, &ctx.tenant).context("derive signing key")?;
    let public = login_key.public_key().as_ref();
    let material = UserKeyMaterial::ExternalSigningKey(ExternalSigningKey {
        public_key: public.try_into()?,
    });
    operator.admit_admin("admin", &[1; 32], &material).await?;
    let mut login = session.key_login()?;
    let KeyLogin::Challenge(challenge) = login.next().await? else {
        anyhow::bail!("missing login challenge")
    };
    ensure!(challenge.tenant == ctx.tenant);
    login.send(KeyLogin::Proof(p::KeyAssertion {
        username: "admin".into(),
        public_key: public.to_vec(),
        signature: login_key
            .sign(&authority::login_digest(&challenge, "admin", public))
            .as_ref()
            .to_vec(),
    }))?;
    ensure!(matches!(login.next().await?, KeyLogin::Authenticated(_)));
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
    // Cluster administration can inspect the worker. Placement requires a
    // separate grant in the global space.
    assert!(
        stream
            .viewer
            .latest(datamodel::operations::EntityType::Node, 1)
            .is_some()
    );
    assert!(stream.viewer.placement_nodes(1).next().is_none());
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
    let machine = data.join("node.keys");
    assert_eq!(fs::metadata(&machine)?.permissions().mode() & 0o777, 0o600);
    ensure!(!data.join("founding").exists());
    let history = fs::read_dir(backup.join("physical-v1"))?
        .next()
        .unwrap()?
        .path();
    let replace = |data: &Path, phrase: &Path| {
        Command::new(PRIMARY)
            .args(["root", "replace-leader-identity", "--data"])
            .arg(data)
            .args(["--trusted-genesis", &cluster, "--phrase-file"])
            .arg(phrase)
            .output()
    };
    // A restored backup requires explicit acceptance of its head.
    let restored = root.path().join("restored");
    runtime::backup::restore(&history, &restored, runtime::backup::Selection::Single)?;
    let lost = replace(&restored, &words)?;
    ensure!(!lost.status.success());
    ensure!(String::from_utf8_lossy(&lost.stderr).contains("pass --accept-head"));
    ensure!(!restored.join("node.keys").exists());
    let other = root.path().join("other");
    let made = Command::new(PRIMARY)
        .args(["root", "create", "--phrase-file"])
        .arg(&other)
        .arg("--bundle")
        .arg(root.path().join("other-bundle"))
        .status()?;
    ensure!(made.success());
    ensure!(!replace(&data, &other)?.status.success());
    assert_eq!(fs::read(&machine)?, seed);
    let result = replace(&data, &words)?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for _ in 0..2 {
        ensure!(
            Command::new(PRIMARY)
                .args(["init", "--data"])
                .arg(&data)
                .status()?
                .success()
        );
    }
    assert!(!member.join("ca.pem").exists());
    assert_ne!(fs::read(&machine)?, seed);
    Ok(())
}

fn replayed(data: &Path, name: &str) -> Result<([u8; 32], engine::Engine)> {
    let log = blocklog::Log::open(data, 128 << 20)?;
    let reader = log.reader();
    let tenants = reader.tenants();
    assert_eq!(tenants.len(), 1);
    let id = tenants[0];
    let page = matstate::PageSize::new(16384).unwrap();
    let mut engine = engine::Engine::create(data.join(name), page)?;
    engine.recover_controlled(&reader, id)?;
    Ok((id, engine))
}

fn verify_genesis(
    data: &Path,
    worker: bool,
    mode: WriteTrust,
    root: (usize, u64),
) -> Result<[u8; 32]> {
    use datamodel::entities::core::*;
    // Rebuild from the log alone. No installer-written materialization can
    // hide a missing record or a second transaction after genesis.
    let (id, engine) = replayed(data, "verify.mat")?;
    assert_eq!(engine.head().unwrap().block_seq.0, 1);
    let position = engine.control().unwrap();
    let state = &position.state;
    assert_eq!(
        (
            position.cluster_id,
            position.control_seq,
            position.control_head
        ),
        (id, 1, id)
    );
    let leader = control::leader(state);
    assert_eq!(engine::hosting::standalone(engine.leader_route()), !worker);
    assert_eq!(control::leadership_epoch(state), 1);
    let policy = &state.verification.value;
    assert_eq!(policy.write_trust, mode);
    assert_eq!(policy.worker_minimum, VerificationLevel::Projection);
    let local = application::pki::Secondary::of(&application::local::machine_keys(data)?).unwrap();
    assert_eq!(leader.keys.tls_key_fingerprint, Some(local.fingerprint));
    assert_eq!(
        engine.head().unwrap().seal.signature.is_empty(),
        mode == WriteTrust::TrustedLeader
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
    if worker {
        let node = engine.latest::<Node>(1)?.unwrap().value.unwrap();
        assert_eq!(
            node.unredacted.signing_key.public_key.0,
            leader.keys.signing_key.public_key
        );
        assert_eq!(engine.bound_node(leader.id), Some(1));
        assert_eq!(node.unredacted.worker(), worker);
    } else {
        assert!(engine.records::<Node>()?.is_empty());
        assert_eq!(engine.bound_node(leader.id), None);
    }
    assert_eq!(
        engine
            .latest::<ClusterGrantTemplate>(1)?
            .unwrap()
            .value
            .unwrap()
            .name
            .0,
        "cluster_admin"
    );
    assert_eq!(
        engine
            .latest::<SpaceGrantTemplate>(1)?
            .unwrap()
            .value
            .unwrap()
            .name
            .0,
        "space_admin"
    );
    assert_eq!(
        engine
            .latest::<ClusterGrant>(1)?
            .unwrap()
            .value
            .unwrap()
            .builtin,
        ClusterGrantBuiltin::UserVisibility
    );
    assert!(
        engine
            .latest::<NodeAccessPolicy>(1)?
            .unwrap()
            .value
            .is_some()
    );
    assert!(engine.latest::<DomainAllocation>(1)?.is_none());
    assert!(engine.latest::<SystemConfig>(1)?.unwrap().value.is_some());
    assert!(engine.latest::<Space>(0)?.is_none());
    assert_eq!(
        engine.latest::<Space>(1)?.unwrap().value.unwrap().name.0,
        "global"
    );
    let signing = &state.root_signing.value;
    assert_eq!((signing.signers.len(), signing.threshold), root);
    assert_eq!(leader.id as usize, root.0 + 1);
    assert_eq!(state.principals.len(), root.0 + 1);
    assert!(state.grants.is_empty() && state.standby_assignments.is_empty());
    let guard = engine.guard_key()?;
    assert_eq!((guard.id, guard.version.0), (1, 1));
    assert!(guard.commitment.is_some());
    let guards = engine.records::<GuardKeyRecovery>()?;
    assert_eq!(guards.len(), 1);
    assert_eq!(
        (
            guards[0].unredacted.guard_key_id,
            &guards[0].unredacted.recipient
        ),
        (1, &WrappingKeyRef::from(control::guard_recipient(state)))
    );
    use datamodel::custody::Scope;
    let epochs = engine.records::<CustodialKey>()?;
    assert_eq!(
        epochs.iter().map(|k| k.scope()).collect::<Vec<_>>(),
        [Scope::Ingress, Scope::Leader, Scope::Space(SpaceNumber(1))]
    );
    // The leader minted its own scope in the founding block.
    assert!(
        epochs
            .iter()
            .all(|k| k.epoch.0 == 1 && k.public_key().is_some() == (k.scope() == Scope::Leader))
    );
    let copies = engine.records::<CustodialKeyRecovery>()?;
    assert_eq!(copies.len(), 1);
    assert_eq!(
        (copies[0].unredacted.key_id, &copies[0].unredacted.recipient),
        (
            epochs[1].id,
            &WrappingKeyRef::from(control::custody_recipient(state))
        )
    );
    let entitlement = &control::entitlement(state, leader.id).unwrap().value;
    let covers = |scope: Scope| control::covers(&entitlement.selectors, &scope.into());
    assert!(covers(Scope::Ingress) && covers(Scope::Space(SpaceNumber(1))));
    assert!(!covers(Scope::Leader));
    assert_eq!(state.custody_entitlements.len(), 1);
    let status = engine.reported_material(engine.leader_route())?.unwrap();
    assert_eq!(status.guard_keys, [1]);
    assert_eq!(status.private_keys, [epochs[1].id]);
    assert!(engine.records::<CustodianPair>()?.is_empty());
    engine.close()?;
    Ok(id)
}

// The leader takes a burst of credential attempts from one address and then
// one each second, so an attempt that it had no room for is made again.
fn output(command: &mut Command) -> Result<(bool, String)> {
    let command = command.stdin(Stdio::null());
    let command = command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let mut child = Running(command.spawn()?);
        let status = loop {
            if let Some(status) = child.0.try_wait()? {
                break status;
            }
            ensure!(Instant::now() < deadline, "the command did not end");
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut text = String::new();
        child.0.stdout.take().unwrap().read_to_string(&mut text)?;
        child.0.stderr.take().unwrap().read_to_string(&mut text)?;
        if status.success() || !text.contains("operation refused (Busy)") {
            return Ok((status.success(), text));
        }
        ensure!(Instant::now() < deadline, "the leader stays busy: {text}");
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn succeed(command: &mut Command) -> Result<String> {
    let (success, text) = output(command)?;
    ensure!(success, "{text}");
    Ok(text)
}

fn refuse(command: &mut Command, reason: &str) -> Result<()> {
    let (success, text) = output(command)?;
    ensure!(!success, "accepted: {reason}");
    ensure!(text.contains(reason), "{text}");
    Ok(())
}

#[test]
fn two_signers_grant_an_entitlement_with_sign_and_submit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let data = dir.join("data");
    let phrases = [1, 2, 3].map(|signer| dir.join(format!("phrase-{signer}")));
    let bundle = dir.join("bundle");
    let new_key = |phrase: &Path| -> Result<String> {
        let mut command = Command::new(PRIMARY);
        command.args(["root", "key", "--new", "--phrase-file"]);
        Ok(succeed(command.arg(phrase))?.trim().to_owned())
    };
    let mut create = Command::new(PRIMARY);
    create.args(["root", "create", "--threshold", "2", "--phrase-file"]);
    create.arg(&phrases[0]).arg("--bundle").arg(&bundle);
    for phrase in &phrases[1..] {
        create.args(["--signer", &new_key(phrase)?]);
    }
    let created = succeed(&mut create)?;
    ensure!(created.contains("signature of signer 1 of 3"), "{created}");
    let sign_bundle = |phrase: &Path| {
        let mut command = Command::new(PRIMARY);
        command.args(["root", "sign-bundle"]).arg(&bundle);
        succeed(command.arg("--phrase-file").arg(phrase))
    };
    let free = || std::net::TcpListener::bind("127.0.0.1:0");
    let listeners = [free()?, free()?];
    let [http, members] = [&listeners[0], &listeners[1]].map(|l| l.local_addr().unwrap());
    drop(listeners);
    let init = || {
        let mut command = Command::new(PRIMARY);
        command.args(["init", "--http", &http.to_string()]);
        command.args(["--cluster", &members.to_string(), "--data"]);
        command.arg(&data).arg("--root-bundle").arg(&bundle);
        command
    };
    sign_bundle(&phrases[2])?;
    refuse(&mut init(), "founds no cluster")?;
    ensure!(!data.join("node.keys").exists());
    let signed = sign_bundle(&phrases[1])?;
    ensure!(signed.contains("as signer 2. It has 3 of 3"), "{signed}");
    let founded = succeed(&mut init())?;
    let cluster = founded.trim().strip_prefix("Cluster ID: ");
    let cluster = cluster.context("missing cluster ID")?.to_owned();
    let genesis = verify_genesis(&data, true, WriteTrust::VerifiedWrites, (3, 2))?;
    assert_eq!(hex::encode(genesis), cluster, "the printed cluster ID");

    let mut child = Running(
        Command::new(PRIMARY)
            .args(["run", "--observe-only", "--data"])
            .arg(&data)
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let mut lines = BufReader::new(child.0.stdout.take().unwrap()).lines();
    let mut line = |start: &str| -> Result<String> {
        let found = lines.find(|l| l.as_ref().is_ok_and(|l| l.starts_with(start)));
        let found = found.context("the node stopped")??;
        Ok(found.strip_prefix(start).unwrap().to_owned())
    };
    let founding = line("control checkpoint ")?;
    ensure!(founding.starts_with("1:"), "{founding}");
    line("Following node 1")?;
    let url = format!("ws://{http}/tunnel");
    let at = |command: &[&str], phrase: Option<&Path>| {
        let mut command_line = Command::new(PRIMARY);
        command_line.arg("root").args(command);
        command_line.args(["--url", &url, "--trusted-genesis", &cluster]);
        if let Some(phrase) = phrase {
            command_line.arg("--phrase-file").arg(phrase);
        }
        command_line
    };
    let [first, second, third] = phrases.each_ref().map(|phrase| Some(phrase.as_path()));
    let key = new_key(&dir.join("custodian"))?;
    let file = dir.join("entitlement.decision");
    let entitle = |phrase| {
        let mut command = at(&["propose", "entitlement"], phrase);
        command.args(["--key", &key, "--ingress"]);
        command
    };

    let pinned = |pin: &str| {
        let mut command = at(&["status"], third);
        command.args(["--trusted-checkpoint", pin]);
        command
    };
    let status = succeed(&mut pinned(&founding))?;
    let checked = "leads to the control state verified from genesis";
    ensure!(status.contains(checked), "{status}");
    ensure!(status.contains("Control sequence: 1\n"), "{status}");
    let (taken, _) = output(&mut pinned(&format!("1:{}", "00".repeat(32))))?;
    ensure!(!taken, "a checkpoint that the leader does not hold");

    refuse(&mut entitle(first), "Collect them through a file")?;
    let proposed = succeed(entitle(first).arg("--out").arg(&file))?;
    let lacking = "Takes 1 more signature of the root, of signers 2, 3";
    ensure!(proposed.contains(lacking), "{proposed}");
    refuse(entitle(first).arg("--out").arg(&file), "File exists")?;
    assert!(fs::read_to_string(&file)?.starts_with("decision "));

    let status = succeed(at(&["status"], second).arg(&file))?;
    for line in [
        "Control sequence: 1\n",
        "Root: 2 of 3 signers, principals 1, 2, 3\n",
        "Leader: principal 4, leadership epoch 1\n",
        "Entitlement 1: principal 4 for all spaces, ingress\n",
        "Decision 2 of the control sequence\n",
        &format!("+ Principal 5: ed25519 {key}\n"),
        "+ Entitlement 2: principal 5 for ingress\n",
        "Signed by: signer 1 of the root\n",
        lacking,
    ] {
        ensure!(status.contains(line), "{line:?} is not in\n{status}");
    }
    ensure!(!status.contains("authorise"), "{status}");
    let (sent, _) = output(at(&["submit"], None).arg(&file))?;
    ensure!(
        !sent,
        "the leader took a decision with one signature of two"
    );

    let signed = succeed(at(&["sign", "--yes"], second).arg(&file))?;
    ensure!(signed.contains("authorise the decision"), "{signed}");
    refuse(
        at(&["sign", "--yes"], second).arg(&file),
        "no signature to add",
    )?;
    let sent = succeed(at(&["submit"], None).arg(&file))?;
    ensure!(sent.contains("The leader accepted the decision"), "{sent}");

    let decided = line("control checkpoint ")?;
    ensure!(decided.starts_with("2:"), "{decided}");
    let status = succeed(&mut pinned(&decided))?;
    for line in [
        checked,
        "Control sequence: 2\n",
        "Entitlement 2: principal 5 for ingress\n",
    ] {
        ensure!(status.contains(line), "{line:?} is not in\n{status}");
    }
    let (current, _) = output(at(&["status"], third).arg(&file))?;
    ensure!(
        !current,
        "the file is of the control head before the decision"
    );
    drop(child);
    let (_, engine) = replayed(&data, "decided.mat")?;
    let position = engine.control().unwrap();
    assert_eq!(position.control_seq, 2);
    let entitlement = &control::entitlement(&position.state, 5).unwrap().value;
    let [Selector::ExactScope(exact)] = entitlement.selectors.as_slice() else {
        panic!("one selector");
    };
    assert!(matches!(
        exact.scope.kind,
        CustodyScopeIdKind::IngressScope(_)
    ));
    assert_eq!(
        control::principal(&position.state, 5)
            .unwrap()
            .keys
            .signing_key
            .public_key,
        hex::decode(&key)?
    );
    engine.close()?;
    Ok(())
}

#[test]
fn a_leader_rotates_its_own_transport_and_resumes_as_a_member() -> Result<()> {
    let data = tempfile::tempdir()?;
    let path = data.path();
    let free = || std::net::TcpListener::bind("127.0.0.1:0");
    let sockets = [free()?, free()?];
    let [web, member] = sockets
        .each_ref()
        .map(|s| s.local_addr().unwrap().to_string());
    drop(sockets);
    let init = succeed(
        Command::new(PRIMARY)
            .args(["init", "--http", &web, "--cluster", &member, "--data"])
            .arg(path),
    )?;
    let cluster = init
        .lines()
        .find_map(|line| line.strip_prefix("Cluster ID: "))
        .context("missing cluster ID")?;
    let start = || -> Result<Running> {
        let mut child = Running(
            Command::new(PRIMARY)
                .args(["run", "--observe-only", "--data"])
                .arg(path)
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let mut lines = BufReader::new(child.0.stdout.as_mut().unwrap()).lines();
        ensure!(
            lines.any(|s| s.is_ok_and(|line| line.starts_with("Following node 1"))),
            "leader did not start"
        );
        Ok(child)
    };
    let leader = start()?;
    let seed = path.join("node.keys");
    let next = path.join("node.keys.next");
    let pin = succeed(
        Command::new(PRIMARY)
            .args(["root", "prepare-transport", "--data"])
            .arg(path)
            .arg("--out")
            .arg(&next),
    )?;
    assert_eq!(fs::metadata(&next)?.permissions().mode() & 0o777, 0o600);
    let control = path.join("control");
    let phrase = path.join("root-phrase");
    fs::write(
        &phrase,
        init.lines()
            .find_map(|s| s.strip_prefix("Root phrase: "))
            .context("missing phrase")?,
    )?;
    let export = || {
        succeed(
            Command::new(PRIMARY)
                .args([
                    "root",
                    "status",
                    "--url",
                    &format!("ws://{web}/tunnel"),
                    "--trusted-genesis",
                    cluster,
                    "--phrase-file",
                ])
                .arg(&phrase)
                .arg("--control-out")
                .arg(&control),
        )
    };
    export()?;
    let advertise = |route: &str| {
        succeed(
            Command::new(PRIMARY)
                .args([
                    "root",
                    "advertise",
                    "--trusted-genesis",
                    cluster,
                    "--cluster-addr",
                    &member,
                    "--control",
                    control.to_str().unwrap(),
                    "--member",
                    route,
                    "--data",
                ])
                .arg(path),
        )
    };
    assert!(advertise(&member)?.contains("route version 1"));
    let submitted = succeed(
        Command::new(PRIMARY)
            .args([
                "root",
                "propose",
                "transport",
                "--url",
                &format!("ws://{web}/tunnel"),
                "--trusted-genesis",
                cluster,
                "--principal",
                "2",
                "--fingerprint",
                pin.trim(),
                "--node-data",
            ])
            .arg(path),
    )?;
    ensure!(submitted.contains("accepted the decision"), "{submitted}");
    drop(leader);
    fs::rename(next, seed)?;
    let restarted = start()?;
    fs::remove_file(&control)?;
    export()?;
    let route = member.replace("127.0.0.1", "localhost");
    assert!(advertise(&route)?.contains("route version 2"));
    drop(restarted);
    let (_, engine) = replayed(path, "rotated.mat")?;
    assert_eq!(engine.control().unwrap().control_seq, 2);
    assert_eq!(engine.publication(2)?.unwrap().version, 2);
    assert_eq!(engine.connectivity()?.member[0].address, route);
    assert_eq!(
        hex::encode(engine.leader_transport_key().unwrap()),
        pin.trim()
    );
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
    verify_genesis(dir.path(), false, WriteTrust::VerifiedWrites, (1, 1))?;
    assert!(!dir.path().join("member/node.id").exists());
    assert!(!dir.path().join("member/cert.pem").exists());
    let empty = tempfile::tempdir()?;
    fs::copy(dir.path().join("run.json"), empty.path().join("run.json"))?;
    let missing = Command::new(PRIMARY)
        .args(["run", "--data"])
        .arg(empty.path())
        .output()?;
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("primary log is empty"));
    assert!(!empty.path().join("node.keys").exists());
    Ok(())
}

/// Neither a restart nor a first start that stopped after its genesis
/// replaces the machine. The second prints the cluster ID it owes.
#[test]
fn an_interrupted_installation_continues_on_the_same_machine() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path();
    let init = || {
        Command::new(PRIMARY)
            .args(["init", "--no-local-worker", "--data"])
            .arg(data)
            .output()
    };
    let first = init()?;
    let printed = String::from_utf8(first.stdout)?;
    let mut lines = printed.lines();
    // An installation without a bundle file shows the phrase it made, once.
    let phrase = lines.next().and_then(|l| l.strip_prefix("Root phrase: "));
    ensure!(phrase.is_some_and(|p| p.split(' ').count() == 24));
    let id = lines.last().context("cluster ID")?;
    ensure!(id.starts_with("Cluster ID: "));
    let machine = fs::read(data.join("node.keys"))?;
    let again = init()?;
    ensure!(again.status.success() && again.stdout.is_empty());
    fs::write(data.join("founding"), b"")?;
    let resumed = init()?;
    ensure!(resumed.status.success());
    assert_eq!(String::from_utf8(resumed.stdout)?.trim(), id);
    assert!(!data.join("founding").exists());
    assert_eq!(fs::read(data.join("node.keys"))?, machine);
    fs::remove_file(data.join("node.keys"))?;
    let lost = init()?;
    ensure!(!lost.status.success());
    assert!(String::from_utf8_lossy(&lost.stderr).contains("replace-leader-identity"));
    Ok(())
}

#[tokio::test]
async fn installed_standby_follows_and_takes_over_only_after_retirement() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let a = dir.join("a");
    let b = dir.join("b");
    let words = dir.join("words");
    let bundle = dir.join("bundle");
    let free = || std::net::TcpListener::bind("127.0.0.1:0");
    let listeners = [free()?, free()?];
    let [http, cluster] = listeners.each_ref().map(|l| l.local_addr().unwrap());
    drop(listeners);
    let url = format!("ws://localhost:{}/tunnel", http.port());
    succeed(
        Command::new(PRIMARY)
            .args(["root", "create", "--phrase-file"])
            .arg(&words)
            .arg("--bundle")
            .arg(&bundle),
    )?;
    succeed(
        Command::new(PRIMARY)
            .args([
                "init",
                "--http",
                &http.to_string(),
                "--cluster",
                &cluster.to_string(),
                "--root-bundle",
            ])
            .arg(&bundle)
            .arg("--data")
            .arg(&a),
    )?;
    let (id, engine) = replayed(&a, "initial.mat")?;
    drop(engine);
    let prepare = || {
        succeed(
            Command::new(PRIMARY)
                .args(["root", "prepare-participant", "--data"])
                .arg(&b),
        )
    };
    let prepared = prepare()?;
    assert_eq!(prepare()?, prepared);
    worker::configure_trust(&b, None, Some(&hex::encode(id)), None, true)
        .map_err(anyhow::Error::from_boxed)?;
    let seed = application::local::machine_keys(&b)?;
    assert!(prepared.contains(&hex::encode(seed.principal_key().public_key)));
    assert!(prepared.contains(&hex::encode(
        application::pki::Secondary::of(&seed).unwrap().fingerprint
    )));
    fs::write(
        b.join("run.json"),
        serde_json::to_vec(&serde_json::json!({
            "feed":"subscribe", "cluster": cluster.to_string(),
            "release_url":format!("http://localhost:{}",http.port()), "recovery_endpoint":url,
        }))?,
    )?;
    let start = |data: &Path| -> Result<Running> {
        let log = fs::File::create(data.join("output"))?;
        Ok(Running(
            Command::new(PRIMARY)
                .args(["run", "--observe-only", "--data"])
                .arg(data)
                .stderr(log.try_clone()?)
                .stdout(log)
                .spawn()?,
        ))
    };
    let wait = |data: &Path, text: &str| -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            let log = fs::read_to_string(data.join("output"))?;
            if log.contains(text) {
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "waiting for {text} in {log}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let old = start(&a)?;
    wait(&a, "Following node 1")?;
    let (client, driver) = websocket::connect(&url).await?;
    tokio::spawn(driver);
    let operator = client::root::Operator {
        client,
        cluster: id,
        checkpoint: None,
        keys: client::root::RootKeys::of(
            &client::root::Phrase::parse(&fs::read_to_string(&words)?).unwrap(),
        ),
    };
    let mut principal = 0;
    operator
        .decide(&[], |proposal, _| {
            principal = proposal.create_participant(datamodel::control::ParticipantKeys::member(
                seed.principal_key(),
                application::pki::Secondary::of(&seed).unwrap().fingerprint,
            ));
            proposal.appoint_standby(principal);
            Ok(())
        })
        .await?;
    worker::configure_principal(&b, principal).map_err(anyhow::Error::from_boxed)?;
    let passive = start(&b)?;
    wait(&b, "Following principal")?;
    wait(&b, "Replica material ready")?;
    let handover = |data: &Path, action: &str| {
        let mut cmd = Command::new(PRIMARY);
        cmd.args(["handover", "--data"]).arg(data).arg(action);
        cmd
    };
    refuse(&mut handover(&b, "position"), "stop the node")?;
    drop(passive);
    let passive = start(&b)?;
    wait(&b, "Replica material ready")?;
    drop(passive);
    drop(old);
    let decision = dir.join("decision");
    let control = dir.join("control");
    let ready = dir.join("ready");
    let retired = dir.join("retired");
    let mut propose = handover(&b, "propose");
    let after = succeed(&mut handover(&b, "position"))?;
    if succeed(&mut handover(&a, "position"))? != after {
        let tail = dir.join("tail");
        succeed(
            handover(&a, "export")
                .args(["--after", after.trim(), "--out"])
                .arg(&tail),
        )?;
        propose.arg("--tail").arg(tail);
    }
    succeed(
        propose
            .arg("--out")
            .arg(&decision)
            .arg("--control-out")
            .arg(&control),
    )?;
    let check = || {
        let mut cmd = handover(&b, "check");
        cmd.arg("--decision")
            .arg(&decision)
            .arg("--out")
            .arg(&ready);
        cmd
    };
    refuse(&mut check(), "missing signatures")?;
    succeed(
        Command::new(PRIMARY)
            .args([
                "root",
                "sign",
                "--yes",
                "--url",
                &url,
                "--trusted-genesis",
                &hex::encode(id),
                "--control",
            ])
            .arg(&control)
            .arg("--phrase-file")
            .arg(&words)
            .arg(&decision),
    )?;
    succeed(&mut check())?;
    let promote = |file: &Path| {
        let mut cmd = handover(&b, "promote");
        cmd.arg("--decision")
            .arg(&decision)
            .arg("--retired")
            .arg(file);
        cmd
    };
    refuse(&mut promote(&ready), "invalid handover receipt")?;
    let retire = |path: &Path| {
        let mut cmd = handover(&a, "retire");
        cmd.arg("--decision")
            .arg(&decision)
            .arg("--ready")
            .arg(&ready)
            .args(["--cluster-addr", &cluster.to_string(), "--out"])
            .arg(path);
        cmd
    };
    succeed(&mut retire(&retired))?;
    let retry = dir.join("retry");
    succeed(&mut retire(&retry))?;
    assert_eq!(fs::read(retry)?, fs::read(&retired)?);
    succeed(&mut promote(&retired))?;
    // A signed new epoch alone cannot start a writer from a replica.
    let permit = b.join("member/promoted");
    fs::rename(&permit, dir.join("permit"))?;
    refuse(
        Command::new(PRIMARY).args(["init", "--data"]).arg(&b),
        "missing local handover admission",
    )?;
    fs::rename(dir.join("permit"), permit)?;
    let _former = start(&a)?;
    wait(&a, "Worker identity")?;
    assert!(std::net::TcpListener::bind(http).is_ok());
    let _new = start(&b)?;
    wait(&b, "Cluster listening on")?;
    assert!(!b.join("member/node.id").exists());
    wait(&a, "Replica material ready")?;
    let (client, driver) = websocket::connect(&url).await?;
    tokio::spawn(driver);
    let operator = client::root::Operator { client, ..operator };
    let position = operator.inventory().await?.position;
    assert_eq!(
        control::leader(&position.state).keys.signing_key,
        seed.principal_key()
    );
    assert_eq!(control::leadership_epoch(&position.state), 2);
    // The former writer has a containers capability and an independent
    // entitlement. Removing its standby appointment keeps both.
    let old = control::standbys(&position.state).next().unwrap().id;
    operator
        .decide(&[], |proposal, _| proposal.remove_standby(old))
        .await?;
    wait(&a, "via Entities")?;
    assert!(!a.join("custody").exists());
    operator
        .decide(&[], |proposal, _| {
            proposal.appoint_standby(old);
            Ok(())
        })
        .await?;
    let deadline = Instant::now() + Duration::from_secs(25);
    while fs::read_to_string(a.join("output"))?
        .matches("Replica material ready on node 1")
        .count()
        < 2
    {
        ensure!(
            Instant::now() < deadline,
            "reappointed worker: {}",
            fs::read_to_string(a.join("output"))?
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // Restore the promoted leader from history alone. The replacement
    // must recover the local admission and route before the supervisor runs.
    drop(_former);
    drop(_new);
    let (_, accepted) = replayed(&b, "accepted.mat")?;
    let head = accepted.block_reference().unwrap();
    drop(accepted);
    let permit = fs::read(b.join("member/promoted"))?;
    fs::remove_dir_all(b.join("member"))?;
    fs::remove_dir_all(b.join("custody"))?;
    fs::remove_file(b.join("node.keys"))?;
    fs::remove_file(b.join("principal.id"))?;
    succeed(
        Command::new(PRIMARY)
            .args(["root", "replace-leader-identity", "--data"])
            .arg(&b)
            .args([
                "--trusted-genesis",
                &hex::encode(id),
                "--accept-head",
                &hex::encode(head.core_head_hash),
            ])
            .arg("--phrase-file")
            .arg(&words),
    )?;
    assert_eq!(fs::read(b.join("member/promoted"))?, permit);
    let _restored = start(&b)?;
    wait(&b, "Cluster listening on")?;
    let (client, driver) = websocket::connect(&url).await?;
    tokio::spawn(driver);
    let operator = client::root::Operator { client, ..operator };
    let position = operator.inventory().await?.position;
    assert_eq!(control::leader(&position.state).id, principal);
    assert_eq!(control::leadership_epoch(&position.state), 3);
    Ok(())
}
