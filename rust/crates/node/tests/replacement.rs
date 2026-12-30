//! Replace the identity of a leader through the operator's command. Each
//! step inspects the log alone, never the index the primary keeps beside it.
use anyhow::{Context, Result, ensure};
use datamodel::{
    Record,
    control::{BlockReference, SigningKey},
    custody::{Holder, Scope},
    entities::core::*,
    protocols::KeyWorkKind,
};
use engine::Engine;
use std::{
    fs,
    io::{BufRead, BufReader, Lines},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Output, Stdio},
    sync::RwLock,
    time::{Duration, Instant},
};

const NODE: &str = env!("CARGO_BIN_EXE_opendeploy-node");

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Host {
    root: tempfile::TempDir,
    data: PathBuf,
    phrase: PathBuf,
    others: Vec<PathBuf>,
    id: String,
    http: String,
}

// A child takes a copy of every open file until it has started, and a copy
// of the lock file of a log holds the lock. No test starts a process while
// another holds a log open.
static LOGS: RwLock<()> = RwLock::new(());

fn start(command: &mut Command) -> std::io::Result<Child> {
    let _alone = LOGS.write().unwrap();
    command.spawn()
}

fn output(command: &mut Command) -> std::io::Result<Output> {
    start(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?
    .wait_with_output()
}

fn text(output: &Output) -> String {
    [&output.stdout[..], &output.stderr[..]]
        .map(String::from_utf8_lossy)
        .concat()
}

fn head(data: &Path) -> Result<(u64, [u8; 32])> {
    let _held = LOGS.read().unwrap();
    let log = blocklog::Log::open(data, 128 << 20)?;
    let reader = log.reader();
    let id = reader.tenants()[0];
    let seq = reader.head(&id);
    let block = datamodel::block_codec::decode_block(reader.get(id, seq)?.payload())
        .map_err(engine::Error::from)?;
    let head = engine::control::reference(block.block_seq.0, &block.seal);
    Ok((seq, head.core_head_hash))
}

fn supplied(state: &Engine) -> Result<bool> {
    let (work, _) = state.key_work()?;
    Ok(work
        .iter()
        .all(|item| item.kind != KeyWorkKind::NeedsOperator))
}

fn leader_key(state: &Engine) -> SigningKey {
    let position = state.control().unwrap();
    control::leader(&position.state).keys.signing_key.clone()
}

impl Host {
    fn found(trust: &str, suite: &str) -> Result<Self> {
        Self::found_under(trust, suite, 1)
    }

    fn found_under(trust: &str, suite: &str, signers: usize) -> Result<Self> {
        Self::create(trust, suite, signers, true)
    }

    fn create(trust: &str, suite: &str, signers: usize, worker: bool) -> Result<Self> {
        let root = tempfile::tempdir()?;
        let data = root.path().join("data");
        let free = || std::net::TcpListener::bind("127.0.0.1:0");
        let listeners = [free()?, free()?];
        let [http, cluster] = [&listeners[0], &listeners[1]].map(|l| l.local_addr().unwrap());
        drop(listeners);
        // The phrase goes to a file of the holder and is never printed.
        let phrase = root.path().join("phrase");
        let bundle = root.path().join("bundle");
        let others: Vec<_> = (2..=signers)
            .map(|signer| root.path().join(format!("phrase-{signer}")))
            .collect();
        let mut create = Command::new(NODE);
        create
            .args(["root", "create", "--phrase-file"])
            .arg(&phrase);
        create.arg("--bundle").arg(&bundle);
        for other in &others {
            let key = output(
                Command::new(NODE)
                    .args(["root", "key", "--new", "--phrase-file"])
                    .arg(other),
            )?;
            ensure!(key.status.success(), "{}", text(&key));
            create.args(["--signer", String::from_utf8(key.stdout)?.trim()]);
        }
        if signers > 1 {
            create.args(["--threshold", &signers.to_string()]);
        }
        let create = output(&mut create)?;
        ensure!(create.status.success(), "{}", text(&create));
        for other in &others {
            let sign = output(
                Command::new(NODE)
                    .args(["root", "sign-bundle"])
                    .arg(&bundle)
                    .arg("--phrase-file")
                    .arg(other),
            )?;
            ensure!(sign.status.success(), "{}", text(&sign));
        }
        let mut command = Command::new(NODE);
        command.arg("init");
        if !worker {
            command.arg("--no-local-worker");
        }
        let init = output(
            command
                .args(["--http", &http.to_string()])
                .args(["--cluster", &cluster.to_string()])
                .args(["--write-trust", trust, "--custody", suite, "--root-bundle"])
                .arg(&bundle)
                .arg("--data")
                .arg(&data),
        )?;
        ensure!(init.status.success(), "{}", text(&init));
        ensure!(!text(&init).contains("Root phrase"), "init made a phrase");
        let id = {
            let _held = LOGS.read().unwrap();
            let log = blocklog::Log::open(&data, 128 << 20)?;
            hex::encode(log.reader().tenants()[0])
        };
        Ok(Self {
            root,
            data,
            phrase,
            others,
            id,
            http: http.to_string(),
        })
    }

    /// Rebuild the state with every control and seal signature required.
    fn state(&self) -> Result<Engine> {
        let _held = LOGS.read().unwrap();
        let log = blocklog::Log::open(&self.data, 128 << 20)?;
        let reader = log.reader();
        let dir = tempfile::tempdir_in(self.root.path())?;
        let page = matstate::PageSize::new(16384).unwrap();
        let mut engine = Engine::create(dir.path().join("check.mat"), page)?;
        engine.recover_controlled(&reader, reader.tenants()[0])?;
        Ok(engine)
    }

    /// The running node, with the reader that keeps its output open.
    fn start(&self) -> Result<(Running, Lines<BufReader<ChildStdout>>)> {
        let mut child = Running(start(
            Command::new(NODE)
                .args(["run", "--observe-only", "--data"])
                .arg(&self.data)
                .stdout(Stdio::piped()),
        )?);
        let mut lines = BufReader::new(child.0.stdout.take().unwrap()).lines();
        lines
            .find(|l| l.as_ref().is_ok_and(|l| l.starts_with("Following node 1")))
            .context("the node stopped")??;
        Ok((child, lines))
    }

    /// Run the node until its custodian holds the keys of the cluster.
    fn run(&self) -> Result<()> {
        let (mut child, _lines) = self.start()?;
        std::thread::sleep(Duration::from_secs(1));
        ensure!(child.0.try_wait()?.is_none(), "the node stopped");
        Ok(())
    }

    /// Run a command of the root against the running node.
    fn root_as(&self, phrase: Option<&Path>, args: &[&str]) -> Result<Output> {
        let mut command = Command::new(NODE);
        command.arg("root").args(args).arg("--url");
        command.arg(format!("ws://{}/tunnel", self.http));
        command.args(["--trusted-genesis", &self.id]);
        if let Some(phrase) = phrase {
            command.arg("--phrase-file").arg(phrase);
        }
        Ok(output(&mut command)?)
    }

    fn succeeds(&self, phrase: Option<&Path>, args: &[&str]) -> Result<String> {
        let output = self.root_as(phrase, args)?;
        ensure!(output.status.success(), "{}", text(&output));
        Ok(text(&output))
    }

    fn fails(&self, phrase: Option<&Path>, args: &[&str], reason: &str) -> Result<()> {
        let output = self.root_as(phrase, args)?;
        ensure!(!output.status.success(), "accepted: {}", text(&output));
        ensure!(text(&output).contains(reason), "{}", text(&output));
        Ok(())
    }

    fn online(&self, args: &[&str], expected: &str) -> Result<()> {
        let said = self.succeeds(Some(&self.phrase), args)?;
        ensure!(said.contains(expected), "{said}");
        Ok(())
    }

    fn path(&self, name: &str) -> String {
        self.root.path().join(name).to_str().unwrap().into()
    }

    fn no_key_work(&self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.online(&["status"], "Key work: none").is_err() {
            ensure!(Instant::now() < deadline, "no rewrap after a minute");
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(())
    }

    /// The files of the local store that hold a share. The store also holds
    /// the guard key.
    fn shares(&self) -> Result<Vec<PathBuf>> {
        let paths = fs::read_dir(self.data.join("custody"))?.map(|entry| Ok(entry?.path()));
        let mut paths = paths.collect::<Result<Vec<_>>>()?;
        paths.retain(|path| path.file_name().unwrap().len() == 64);
        Ok(paths)
    }

    /// The leader loses the keys of its entitlement. It cannot start without
    /// the leader scope, so it keeps that one. Return its principal.
    fn lose_custody(&self) -> Result<String> {
        let state = self.state()?;
        let own = state
            .records::<CustodialKey>()?
            .into_iter()
            .find(|k| k.scope() == Scope::Leader)
            .unwrap();
        let kept = match state.custody_pair(own.id, Holder::LeaderAndStandbys)? {
            Some(pair) => vec![pair.custodian_point, pair.leader_point],
            None => vec![own.public_key().unwrap()],
        };
        let kept: Vec<_> = kept.iter().map(hex::encode).collect();
        for path in self.shares()? {
            if !kept.iter().any(|name| path.ends_with(name)) {
                fs::remove_file(path)?;
            }
        }
        let control = state.control().unwrap();
        Ok(control::leader(&control.state).id.to_string())
    }

    fn established(&self) -> Result<Engine> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.run()?;
            let state = self.state()?;
            let held = state.reported_material(state.leader_route())?;
            // The ingress scope, the leader scope and the first space.
            let ready = held.is_some_and(|m| m.private_keys.len() + m.custodian_shares.len() == 3);
            if ready && supplied(&state)? {
                return Ok(state);
            }
            ensure!(Instant::now() < deadline, "no custody after a minute");
        }
    }

    fn replace(&self, args: &[&str]) -> Result<Output> {
        self.replace_as(&self.phrase, args)
    }

    fn replace_as(&self, phrase: &Path, args: &[&str]) -> Result<Output> {
        Ok(output(
            Command::new(NODE)
                .args(["root", "replace-leader-identity", "--data"])
                .arg(&self.data)
                .args(["--trusted-genesis", &self.id, "--phrase-file"])
                .arg(phrase)
                .args(args),
        )?)
    }

    fn replaced(&self, args: &[&str]) -> Result<()> {
        let output = self.replace(args)?;
        ensure!(output.status.success(), "{}", text(&output));
        assert!(!self.data.join("replacement").exists());
        Ok(())
    }

    fn refused(&self, args: &[&str], reason: &str) -> Result<()> {
        let before = head(&self.data)?;
        let output = self.replace(args)?;
        ensure!(!output.status.success(), "accepted: {reason}");
        ensure!(text(&output).contains(reason), "{}", text(&output));
        assert_eq!(head(&self.data)?, before);
        Ok(())
    }
}

fn exercise(trust: &str, suite: &str) -> Result<()> {
    let h = Host::found(trust, suite)?;
    let first = h.established()?;
    let pairs = first.records::<CustodianPair>()?;
    assert_eq!(pairs.is_empty(), suite == "standard");
    let machine = fs::read(h.data.join("node.keys"))?;
    let tls = |e: &Engine| -> Result<[u8; 32]> {
        let node = e.latest::<Node>(1)?.unwrap().value.unwrap();
        Ok(node.unredacted.reported.tls_key_fingerprint)
    };

    // The running host holds the leader's key and needs no acknowledgement.
    h.replaced(&[])?;
    let planned = h.state()?;
    assert_ne!(leader_key(&planned), leader_key(&first));
    assert_ne!(tls(&planned)?, tls(&first)?);
    assert_ne!(fs::read(h.data.join("node.keys"))?, machine);
    assert_eq!(planned.records::<CustodianPair>()?, pairs);
    h.established()?;

    // An interruption after the log sync leaves the old files in place.
    let staging = h.data.join("replacement");
    let extended = h.state()?;
    fs::create_dir(&staging)?;
    fs::rename(h.data.join("node.keys"), staging.join("node.keys"))?;
    fs::rename(h.data.join("custody"), staging.join("custody"))?;
    fs::write(h.data.join("node.keys"), &machine)?;
    let mark = |digest: [u8; 32], parent: &BlockReference| {
        fs::write(
            staging.join("intent"),
            [&digest[..], &parent.encoded()].concat(),
        )
    };
    let mut parent = extended.block_reference().unwrap();
    mark(extended.control().unwrap().control_head, &parent)?;
    let init = output(Command::new(NODE).args(["init", "--data"]).arg(&h.data))?;
    ensure!(!init.status.success());
    ensure!(text(&init).contains("interrupted"), "{}", text(&init));
    let before = head(&h.data)?;
    h.replaced(&[])?;
    assert_eq!(head(&h.data)?, before);
    h.established()?;

    // Before the sync nothing was written. The old machine still leads.
    let state = h.state()?;
    fs::create_dir(&staging)?;
    fs::write(staging.join("node.keys"), [1; 32])?;
    parent.block_seq = 1;
    mark([1; 32], &parent)?;
    h.refused(&[], "an interrupted replacement extended block 1")?;
    mark([1; 32], &state.block_reference().unwrap())?;
    let before = head(&h.data)?;
    h.replaced(&[])?;
    assert_eq!(head(&h.data)?.0, before.0 + 1);

    // The key of a retired machine is no proof of the newest history.
    fs::write(h.data.join("node.keys"), &machine)?;
    h.refused(&[], "does not hold the keys of the leader")?;

    // A lost machine leaves the log alone. A head seen elsewhere is
    // checked before anything else.
    fs::remove_file(h.data.join("node.keys"))?;
    fs::remove_dir_all(h.data.join("custody"))?;
    fs::remove_dir_all(h.data.join("member"))?;
    let (seq, hash) = head(&h.data)?;
    let accept = hex::encode(hash);
    let known = |seq: u64, hash: &str| format!("{seq}:{hash}");
    h.refused(
        &["--known-head", &known(seq + 1, &accept)],
        "a later head is known",
    )?;
    h.refused(
        &["--known-head", &known(1, &accept)],
        "conflicts with the known block 1",
    )?;
    h.refused(
        &["--known-head", &known(seq, &accept)],
        "does not hold the keys of the leader",
    )
}

/// The machine of the leader is gone. The root gives another machine the
/// keys of the cluster from its recovery copies.
fn restore_lost(trust: &str, suite: &str) -> Result<()> {
    let h = Host::found(trust, suite)?;
    let first = h.established()?;
    fs::remove_file(h.data.join("node.keys"))?;
    fs::remove_dir_all(h.data.join("custody"))?;
    fs::remove_dir_all(h.data.join("member"))?;
    let (seq, hash) = head(&h.data)?;
    let accept = hex::encode(hash);
    h.refused(&[], &format!("pass --accept-head {accept}"))?;
    let shares = h.state()?.records::<CustodianPair>()?;
    h.replaced(&[
        "--accept-head",
        &accept,
        "--known-head",
        &format!("{seq}:{accept}"),
    ])?;
    let lost = h.state()?;
    // A crash after establishing the keys but before the final rename.
    let staging = h.data.join("replacement");
    fs::create_dir(&staging)?;
    fs::rename(h.data.join("node.keys"), staging.join("node.keys"))?;
    fs::write(staging.join("lost"), [])?;
    fs::write(
        staging.join("intent"),
        [
            &lost.control().unwrap().control_head[..],
            &first.block_reference().unwrap().encoded(),
        ]
        .concat(),
    )?;
    let completed = head(&h.data)?;
    h.replaced(&["--accept-head", &accept])?;
    assert_eq!(completed, head(&h.data)?);
    let fresh = lost.records::<CustodianPair>()?;
    assert_eq!(fresh.len(), shares.len() + usize::from(suite == "tdh2a"));
    assert!(fresh.iter().all(|p| !shares.contains(p)));
    let keys = first.records::<CustodialKey>()?;
    assert!(lost.records::<CustodialKey>()?.starts_with(&keys));
    assert_eq!(
        lost.guard_key()?.version.0,
        first.guard_key()?.version.0 + 1
    );
    assert_eq!(lost.current_key(Scope::Leader)?.epoch.0, 2);
    h.run()?;
    let after = h.state()?;
    assert_eq!(after.records::<CustodialKey>()?.len(), keys.len() * 2);
    assert!(supplied(&after)?);
    Ok(())
}

#[test]
fn a_lost_standard_leader_is_restored_from_the_root() -> Result<()> {
    restore_lost("trusted-leader", "standard")?;
    restore_lost("verified-writes", "standard")
}

#[test]
fn a_lost_threshold_leader_is_restored_from_the_root() -> Result<()> {
    restore_lost("trusted-leader", "tdh2a")?;
    restore_lost("verified-writes", "tdh2a")
}

/// The keys of the only custodian are gone while its machine lives on.
#[test]
fn the_root_restores_the_custody_of_a_running_standard_leader() -> Result<()> {
    restore_custody("standard", 3)
}

#[test]
fn the_root_restores_the_custody_of_a_running_threshold_leader() -> Result<()> {
    restore_custody("tdh2a", 6)
}

fn restore_custody(suite: &str, shares: usize) -> Result<()> {
    let h = Host::found("trusted-leader", suite)?;
    h.established()?;
    h.replaced(&[])?;
    assert_eq!(h.shares()?.len(), shares);
    let leader = h.lose_custody()?;
    let node = h.start()?;
    h.online(
        &["status"],
        "No holder can supply custodial key 1 of ingress. Run",
    )?;
    let restore = ["restore-custody", "--principal", &leader];
    h.online(&restore, "took 2 custodial keys")?;
    h.online(&restore, "already holds every")?;
    assert_eq!(h.shares()?.len(), shares);
    drop(node);
    assert!(supplied(&h.state()?)?);
    h.replaced(&[])?;
    h.established()?;
    Ok(())
}

#[test]
fn a_key_file_restores_standard_custody_after_the_copies_of_the_phrase_are_retired() -> Result<()> {
    restore_custody_by_key_file("standard")
}

#[test]
fn a_key_file_restores_threshold_custody_after_the_copies_of_the_phrase_are_retired() -> Result<()>
{
    restore_custody_by_key_file("tdh2a")
}

fn restore_custody_by_key_file(suite: &str) -> Result<()> {
    let h = Host::found("verified-writes", suite)?;
    h.established()?;
    let shares = h.shares()?.len();
    let file = &h.path("custody-recipient-v2.key");
    let node = h.start()?;
    h.online(
        &["propose", "recipient", "--custody", "--key-out", file],
        "The leader accepted the decision",
    )?;
    h.no_key_work()?;

    // The phrase opens the earlier copies, which prove nothing about the
    // current ones.
    let phrase = Some(h.phrase.as_path());
    let retire = ["retire-recovery-copies", "--custody", "--version", "1"];
    h.fails(phrase, &["check-recovery"], "custodial keys 1, 2, 3")?;
    h.fails(phrase, &retire, "custodial keys 1, 2, 3")?;
    let held = ["--custody-recipient-key", file];
    let checked = "recover every custodial key and every guard key";
    h.online(&[&["check-recovery"], &held[..]].concat(), checked)?;
    let retired = "Deleted 3 recovery copies";
    h.online(&[&retire[..], &held].concat(), retired)?;
    drop(node);
    let leader = h.lose_custody()?;
    let node = h.start()?;
    let restore = ["restore-custody", "--principal", &leader];
    h.fails(phrase, &restore, "opens no recovery copy of key")?;
    let by_file = [&restore[..], &["--custody-recipient-key", file]].concat();
    h.online(&by_file, "took 2 custodial keys")?;
    assert_eq!(h.shares()?.len(), shares);
    drop(node);
    assert!(supplied(&h.state()?)?);
    Ok(())
}

fn new_key(phrase: &str) -> Result<String> {
    let mut command = Command::new(NODE);
    command.args(["root", "key", "--new", "--phrase-file", phrase]);
    let made = output(&mut command)?;
    ensure!(made.status.success(), "{}", text(&made));
    Ok(String::from_utf8(made.stdout)?.trim().into())
}

#[test]
fn the_phrase_of_a_signer_that_left_opens_its_copies_as_a_key_file() -> Result<()> {
    let h = Host::found("verified-writes", "standard")?;
    h.established()?;
    let leader = h.lose_custody()?;
    let node = h.start()?;
    let old = h.phrase.to_str().unwrap();
    let (next, control, file) = (h.path("next"), h.path("control"), h.path("decision"));
    let key = new_key(&next)?;
    h.online(&["status", "--control-out", &control], "Saved the control")?;
    let mut change = vec!["propose", "signers", "--add", &key, "--remove", "1"];
    change.extend(["--out", &file]);
    let proposed = h.succeeds(Some(&h.phrase), &change)?;
    let next = Some(Path::new(&next));
    h.succeeds(next, &["sign", &file, "--control", &control, "--yes"])?;
    h.succeeds(None, &["submit", &file])?;

    h.fails(Some(&h.phrase), &["check-recovery"], "not a signer")?;
    h.fails(next, &["check-recovery"], "custodial keys 1, 2, 3")?;
    let held = ["--custody-recipient-key", old, "--guard-recipient-key", old];
    let checked = h.succeeds(next, &[&["check-recovery"], &held[..]].concat())?;
    ensure!(checked.contains("recover every custodial key and every guard key"));
    let restore = ["restore-custody", "--principal", &leader];
    let taken = h.succeeds(next, &[&restore[..], &held[..2]].concat())?;
    ensure!(taken.contains("took 2 custodial keys"), "{taken}");
    drop(node);
    for step in [
        "root propose recipient --custody",
        "root propose recipient --guard",
    ] {
        ensure!(proposed.contains(step), "{step} is not in\n{proposed}");
    }
    Ok(())
}

#[test]
fn a_signer_signs_a_file_only_after_it_has_seen_the_report() -> Result<()> {
    let h = Host::found_under("verified-writes", "standard", 2)?;
    let _node = h.start()?;
    let file = h.path("decision");
    let trust = ["propose", "trust", "--write-trust", "trusted-leader"];
    h.online(
        &[&trust[..], &["--out", &file]].concat(),
        "Saved the decision",
    )?;
    let unsigned = fs::read_to_string(&file)?;
    let second = Some(h.others[0].as_path());
    h.fails(second, &["sign", &file], "--yes")?;
    assert_eq!(fs::read_to_string(&file)?, unsigned);
    let signed = h.succeeds(second, &["sign", &file, "--yes"])?;
    let change = signed.find("+ Write trust: trusted-leader");
    let done = signed.find("Signed ");
    ensure!(change.is_some() && change < done, "{signed}");
    assert_ne!(fs::read_to_string(&file)?, unsigned);
    h.succeeds(None, &["submit", &file])?;
    Ok(())
}

#[test]
fn two_signers_rewrap_and_retire_through_files_that_can_be_sent_twice() -> Result<()> {
    let h = Host::found_under("verified-writes", "standard", 2)?;
    h.established()?;
    // With no holder of the keys the leader makes no copy by itself.
    h.lose_custody()?;
    let _node = h.start()?;
    let first = Some(h.phrase.as_path());
    let second = Some(h.others[0].as_path());
    let (key, decision) = (h.path("recipient.key"), h.path("decision"));
    let rotate = ["propose", "recipient", "--custody", "--key-out", &key];
    h.succeeds(first, &[&rotate[..], &["--out", &decision]].concat())?;
    h.succeeds(second, &["sign", &decision, "--yes"])?;
    h.succeeds(None, &["submit", &decision])?;

    let send = |file: &str, shown: &str| -> Result<()> {
        let signed = h.succeeds(second, &["sign", file, "--yes"])?;
        ensure!(signed.contains(shown), "{signed}");
        ensure!(!signed.contains("NOT RECOGNISED"), "{signed}");
        let sent = h.succeeds(None, &["submit", file])?;
        ensure!(sent.contains("accepted 1 of 1 writes"), "{sent}");
        let again = h.succeeds(None, &["submit", file])?;
        ensure!(again.contains("accepted 0 of 1 writes"), "{again}");
        Ok(())
    };
    let rewrap = h.path("rewrap");
    h.succeeds(first, &["rewrap-recovery", "--out", &rewrap])?;
    send(
        &rewrap,
        "for recipient 1 version 2, the current custody recipient",
    )?;

    let held = ["--custody-recipient-key", key.as_str()];
    let checked = h.succeeds(first, &[&["check-recovery"], &held[..]].concat())?;
    ensure!(checked.contains("recover every custodial key"), "{checked}");
    let retired = h.path("retire");
    let retire = ["retire-recovery-copies", "--custody", "--version", "1"];
    let retire = [&retire[..], &["--out", &retired]].concat();
    h.fails(
        first,
        &retire,
        "do not open the current copies of custodial keys",
    )?;
    ensure!(!Path::new(&retired).exists());
    h.succeeds(first, &[&retire[..], &held].concat())?;
    send(
        &retired,
        "for recipient 1 version 1, not the current custody recipient",
    )
}

#[test]
fn a_recipient_key_is_saved_only_where_its_decision_can_go_out() -> Result<()> {
    let h = Host::found_under("verified-writes", "standard", 2)?;
    let _node = h.start()?;
    let (key, taken) = (h.path("recipient.key"), h.path("taken"));
    fs::write(&taken, "another file")?;
    let phrase = Some(h.phrase.as_path());
    let rotate = ["propose", "recipient", "--custody", "--key-out", &key];
    h.fails(phrase, &rotate, "Collect them through a file")?;
    ensure!(!Path::new(&key).exists(), "a key that no recipient has");
    h.fails(
        phrase,
        &[&rotate[..], &["--out", &taken]].concat(),
        "exists",
    )?;
    ensure!(!Path::new(&key).exists(), "a key that no recipient has");
    assert_eq!(fs::read_to_string(&taken)?, "another file");
    let file = h.path("decision");
    h.succeeds(phrase, &[&rotate[..], &["--out", &file]].concat())?;
    assert_eq!(fs::read(&key)?.len(), 32);
    assert!(fs::read_to_string(&file)?.starts_with("decision "));
    Ok(())
}

#[test]
fn a_replacement_extends_the_accepted_head_alone() -> Result<()> {
    let h = Host::found("verified-writes", "standard")?;
    h.established()?;
    let (_, newest) = head(&h.data)?;
    let other = hex::encode([3; 32]);
    let accepted = hex::encode(newest);
    h.refused(&["--accept-head", &other], &accepted)?;
    h.replaced(&["--accept-head", &accepted])?;
    h.refused(&["--accept-head", &accepted], &accepted)
}

#[test]
fn a_trusted_standard_leader_is_replaced() -> Result<()> {
    exercise("trusted-leader", "standard")
}

#[test]
fn a_trusted_threshold_leader_is_replaced() -> Result<()> {
    exercise("trusted-leader", "tdh2a")
}

#[test]
fn a_verified_standard_leader_is_replaced() -> Result<()> {
    exercise("verified-writes", "standard")
}

#[test]
fn a_verified_threshold_leader_is_replaced() -> Result<()> {
    exercise("verified-writes", "tdh2a")
}

#[test]
fn a_leader_is_replaced_under_a_root_of_two_signers_over_two_runs() -> Result<()> {
    let h = Host::found_under("verified-writes", "standard", 2)?;
    let first = h.established()?;
    let machine = fs::read(h.data.join("node.keys"))?;
    let staging = h.data.join("replacement");
    let file = h.root.path().join("replacement.decision");
    let submission = ["--submission", file.to_str().unwrap()];

    h.refused(&[], "Pass --submission")?;
    assert!(!staging.join("intent").exists() && !file.exists());

    let before = head(&h.data)?;
    let staged = h.replace(&submission)?;
    ensure!(staged.status.success(), "{}", text(&staged));
    ensure!(
        text(&staged).contains("takes 1 more of the signatures of the root"),
        "{}",
        text(&staged)
    );
    assert_eq!(head(&h.data)?, before, "one signature writes no block");
    assert!(fs::read_to_string(&file)?.starts_with("decision "));
    assert_eq!(fs::read(h.data.join("node.keys"))?, machine);
    assert!(staging.join("intent").exists() && staging.join("node.keys").exists());
    let init = output(Command::new(NODE).args(["init", "--data"]).arg(&h.data))?;
    ensure!(!init.status.success(), "the node started between the runs");
    ensure!(text(&init).contains("interrupted"), "{}", text(&init));

    h.refused(&submission, "no signature to add")?;
    let stranger = h.root.path().join("stranger");
    let made = output(
        Command::new(NODE)
            .args(["root", "key", "--new", "--phrase-file"])
            .arg(&stranger),
    )?;
    ensure!(made.status.success(), "{}", text(&made));
    let refused = h.replace_as(&stranger, &submission)?;
    ensure!(!refused.status.success(), "a stranger signed");
    ensure!(
        text(&refused).contains("not a signer of the root"),
        "{}",
        text(&refused)
    );
    assert_eq!(head(&h.data)?, before);

    let replaced = h.replace_as(&h.others[0], &submission)?;
    ensure!(replaced.status.success(), "{}", text(&replaced));
    assert_eq!(head(&h.data)?.0, before.0 + 1);
    assert!(!staging.exists() && !file.exists());
    assert_ne!(fs::read(h.data.join("node.keys"))?, machine);
    let second = h.state()?;
    assert_ne!(leader_key(&second), leader_key(&first));
    assert_eq!(
        second.control().unwrap().control_seq,
        first.control().unwrap().control_seq + 1
    );
    h.established()?;
    Ok(())
}

#[test]
fn a_standalone_leader_restores_without_worker_enrolment() -> Result<()> {
    for suite in ["standard", "tdh2a"] {
        let h = Host::create("verified-writes", suite, 1, false)?;
        fs::remove_file(h.data.join("node.keys"))?;
        fs::remove_dir_all(h.data.join("custody"))?;
        let hash = hex::encode(head(&h.data)?.1);
        h.replaced(&["--accept-head", &hash])?;
        let restored = h.state()?;
        assert!(engine::hosting::standalone(restored.leader_route()));
        assert!(restored.records::<Node>()?.is_empty());
        assert_eq!(restored.guard_key()?.version.0, 2);
        assert_eq!(restored.current_key(Scope::Leader)?.epoch.0, 2);
        h.check_redacted()?;
    }
    Ok(())
}

impl Host {
    fn check_redacted(&self) -> Result<()> {
        let _held = LOGS.read().unwrap();
        let log = blocklog::Log::open(&self.data, 128 << 20)?;
        let reader = log.reader();
        let id = reader.tenants()[0];
        let mut verifier =
            engine::verifier::CoreVerifier::authenticated(engine::verifier::AuthorityPolicy {
                tenant: id,
                rp_id: String::new(),
                origin: String::new(),
            });
        for seq in 1..=reader.head(&id) {
            let block = datamodel::block_codec::decode_block(reader.get(id, seq)?.payload())
                .map_err(engine::Error::from)?;
            verifier.apply(&datamodel::wire::CoreStreamFrame::from_block(&block))?;
        }
        Ok(())
    }
}

#[test]
fn a_threshold_restore_can_start_locked_and_unlock_in_separate_runs() -> Result<()> {
    for suite in ["standard", "tdh2a"] {
        let h = Host::found_under("verified-writes", suite, 2)?;
        let old = h.established()?;
        fs::remove_file(h.data.join("node.keys"))?;
        fs::remove_dir_all(h.data.join("custody"))?;
        fs::remove_dir_all(h.data.join("member"))?;
        let hash = hex::encode(head(&h.data)?.1);
        let file = h.path("lost.decision");
        let staged = h.replace(&["--submission", &file, "--accept-head", &hash])?;
        ensure!(staged.status.success(), "{}", text(&staged));
        // The final signer has no recovery key. The first signer's keys
        // have never been staged on disk with the incoming machine keys.
        let result = h.replace_as(&h.others[0], &["--submission", &file])?;
        ensure!(result.status.success(), "{}", text(&result));
        ensure!(text(&result).contains("Still unavailable locally"));
        h.run()?;
        let locked = h.state()?;
        let leader = locked.leader_route();
        assert_eq!(locked.reported_material(leader)?.unwrap().guard_keys, [2]);
        assert!(!supplied(&locked)?);
        let unlock = |arg: &str| -> std::io::Result<Output> {
            output(
                Command::new(NODE)
                    .args(["root", "unlock-leader", "--data"])
                    .arg(&h.data)
                    .args(["--trusted-genesis", &h.id, arg])
                    .arg(&h.phrase),
            )
        };
        let first = unlock("--guard-recipient-key")?;
        ensure!(first.status.success(), "{}", text(&first));
        let partial = h.state()?;
        assert_eq!(
            partial.reported_material(leader)?.unwrap().guard_keys,
            [1, 2]
        );
        assert!(!supplied(&partial)?);
        let second = unlock("--custody-recipient-key")?;
        ensure!(second.status.success(), "{}", text(&second));
        let ready = h.state()?;
        assert!(supplied(&ready)?);
        assert_eq!(leader_key(&locked), leader_key(&ready));
        assert_ne!(leader_key(&old), leader_key(&ready));
        let before = head(&h.data)?;
        let repeat = unlock("--phrase-file")?;
        ensure!(repeat.status.success(), "{}", text(&repeat));
        assert_eq!(before, head(&h.data)?);
        h.check_redacted()?;
    }
    Ok(())
}
