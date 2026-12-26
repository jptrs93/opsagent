//! Give the leader's node a new seed, offline. The new seed takes every key
//! of the local store and the root signs the exact changes. Everything the
//! node needs is on disk before the block that changes its identity.
use crate::storage::{check_format, local_member, open_log, waiting};
use anyhow::{Context, Result, bail, ensure};
use application::local::persist;
use blocklog::{Appender, TenantId};
use client::root::{SignerFile, decision_file, decision_status, read_file, report, sign_decision};
use control::Verified;
use datamodel::{
    Record,
    control::{BlockReference, ControlState},
    custody::Holder,
    entities::core::*,
    protocols::{ControlSubmission, CustodyKeyContext, KeyWork},
};
use engine::{
    Committer, Engine,
    cluster::Slot,
    control::{ControlInput, LeaderMaterial},
};
use matstate::PageSize;
use runtime::{
    Credential, pki,
    vault::{self, NodeKeys, Phrase, RootKeys, Seed},
};
use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const STAGING: &str = "replacement";
/// The control head of the intended decision, then the block it extends.
const MARKER: &str = "intent";

#[derive(Debug)]
pub struct Replacement {
    /// A stopped data directory. No service may hold its log.
    pub data: PathBuf,
    pub trusted_genesis: TenantId,
    /// The phrase of a signer of the root, in a file.
    pub phrase_file: Option<PathBuf>,
    pub submission: Option<PathBuf>,
    /// The core head digest that the replacement has to extend.
    pub accept_head: Option<[u8; 32]>,
    /// Heads the operator saw elsewhere, as block number and core head digest.
    pub known_heads: Vec<(u64, [u8; 32])>,
}

#[derive(Debug)]
pub struct Replaced {
    pub node: u64,
    pub epoch: u64,
    pub block: u64,
    /// The keys that wait for an operator.
    pub work: Vec<KeyWork>,
    /// The established custodial keys.
    pub keys: Vec<CustodialKey>,
}

#[derive(Debug)]
pub enum Outcome {
    Staged { missing: u64 },
    Replaced(Replaced),
}

pub(super) fn interrupted(data: &Path) -> io::Result<bool> {
    data.join(STAGING).join(MARKER).try_exists()
}

/// Commit at most one replacement. A second run after an interruption
/// finishes the first.
pub fn replace_leader_identity(request: &Replacement) -> Result<Outcome> {
    ensure!(
        request.data.join("writer.lock").try_exists()?,
        "no block log in {}",
        request.data.display()
    );
    let (log, writer) = open_log(&request.data)?;
    let result = run(request, &log);
    drop(log);
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("log appender failed"))?;
    let outcome = result?;
    if let (Outcome::Replaced(_), Some(file)) = (&outcome, &request.submission) {
        remove(file)?;
    }
    Ok(outcome)
}

fn run(request: &Replacement, log: &Appender) -> Result<Outcome> {
    let id = match log.reader.tenants().as_slice() {
        [id] => *id,
        [] => bail!("the log is empty"),
        _ => bail!("a replacement requires one tenant, use restore --tenant"),
    };
    ensure!(
        id == request.trusted_genesis,
        "cluster ID differs from the trusted genesis"
    );
    check_format(log, id)?;
    let staging = request.data.join(STAGING);
    let state = staging.join("state.mat");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&staging)?;
    remove(&state)?;
    // Replay from genesis. The index of the service proves nothing.
    let mut engine = Engine::create(&state, PageSize::new(16384).unwrap())?;
    engine.recover_controlled(&log.reader, id)?;
    let head = engine.block_reference().context("the log is empty")?;
    let current = engine.control().expect("a replayed log is founded").clone();
    let staged = intent(&staging)?;
    if let Some(accepted) = &request.accept_head {
        let extends = staged.as_ref().map_or(&head, |(_, parent)| parent);
        ensure!(
            extends.core_head_hash == *accepted,
            "the replacement extends block {} with core head {}, and the accepted head is {}",
            extends.block_seq,
            hex::encode(extends.core_head_hash),
            hex::encode(accepted)
        );
    }
    if let Some((successor, parent)) = &staged {
        if current.control_head == *successor {
            return Ok(Outcome::Replaced(finish(&request.data, engine)?));
        }
        ensure!(
            head == *parent,
            "an interrupted replacement extended block {}, and the log is now at block {}. \
             Inspect both histories, then remove {}",
            parent.block_seq,
            head.block_seq,
            staging.display()
        );
    }
    let keys = match &request.phrase_file {
        Some(path) => {
            let keys = RootKeys::of(&phrase(path)?);
            ensure!(
                keys.signer(&current.state).is_some(),
                "the phrase is not a signer of the root of this cluster"
            );
            Some(keys)
        }
        None => None,
    };
    let file = match &request.submission {
        Some(path) if path.try_exists()? => Some(path),
        _ => None,
    };
    let (node_keys, mut submission, fresh) = match (file, staged) {
        (Some(path), Some((successor, _))) => {
            let (node_keys, submission) = resume(&engine, &current, &staging, path, &successor)?;
            (node_keys, submission, false)
        }
        (Some(path), None) => bail!(
            "{} holds a decision and no replacement is staged for it. Remove the file to start \
             again",
            path.display()
        ),
        (None, _) => {
            let (node_keys, submission) = prepare(request, log, &engine, &current, &head)?;
            (node_keys, submission, true)
        }
    };
    if let Some(keys) = &keys {
        for line in report::decision_changes(&current, &submission)? {
            println!("{line}");
        }
        sign_decision(&current, &mut submission, &keys.signing)?;
    }
    let status = decision_status(&current, &submission)?;
    let missing = status.outstanding.root + status.outstanding.incoming;
    let pending = if status.authorised {
        None
    } else {
        Some(request.submission.as_ref().with_context(|| {
            format!(
                "the decision takes {missing} more of the signatures of the root. Pass \
                 --submission FILE and run the command once with the phrase of each signer"
            )
        })?)
    };
    if fresh {
        discard(&staging)?;
        persist(&staging.join(Seed::FILE), &node_keys.seed().file().0)?;
        node_keys.attach_store(&staging.join("custody"))?;
        let mut marker = status.candidate.control_head.to_vec();
        marker.extend(head.encoded());
        persist(&staging.join(MARKER), &marker)?;
    }
    if let Some(path) = pending {
        persist(path, decision_file(&submission).as_bytes())?;
        return Ok(Outcome::Staged { missing });
    }

    let ControlSubmission {
        control_seq, write, ..
    } = submission;
    let input = ControlInput {
        nodes: vec![],
        leader: Some(material(&node_keys)?),
        seal: None,
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let now = i64::try_from(now)?;
    let mut writer = Committer::new(log.clone());
    // The replay above authenticated the head.
    writer.attach(id, engine, |_, _| Ok(()))?;
    writer.run(
        id,
        |engine| engine.apply_control(now, control_seq.0, write, input),
        |p| {
            Ok(NonEmptyBytes(
                node_keys
                    .signer()
                    .sign(&p.seal_digest(&id))
                    .as_ref()
                    .to_vec(),
            ))
        },
    )?;
    writer.wait()?.context("no replacement block")?;
    Ok(Outcome::Replaced(finish(
        &request.data,
        writer.detach(&id),
    )?))
}

fn phrase(path: &Path) -> Result<Phrase> {
    let mut words = Credential(fs::read(path)?);
    words.0.truncate(words.0.trim_ascii_end().len());
    std::str::from_utf8(&words.0)
        .ok()
        .and_then(Phrase::parse)
        .with_context(|| format!("{} does not hold a phrase of 24 words", path.display()))
}

fn prepare(
    request: &Replacement,
    log: &Appender,
    engine: &Engine,
    current: &Verified,
    head: &BlockReference,
) -> Result<(NodeKeys, ControlSubmission)> {
    let id = current.cluster_id;
    check_known(request, log, id, head)?;
    let state = &current.state;
    let leader = control::leader(state).id;
    println!(
        "Cluster {}\nLeader node {}, epoch {}\nHead block {}, core head {}",
        hex::encode(id),
        engine.leader_node(),
        control::leadership_epoch(state),
        head.block_seq,
        hex::encode(head.core_head_hash)
    );
    let Some(previous) = previous(&request.data, engine, state)? else {
        bail!(
            "this machine does not hold the seed of the leader. The restore of a lost leader \
             is not written yet"
        );
    };
    let node_keys = adopt(engine, id, state, &previous)?;
    let mut decision = control::Decision::new(state);
    decision.replace_principal_key(leader, node_keys.seed().principal_key());
    decision.set_leader(leader, head.clone());
    let mut changes = decision.finish();
    let mut input = ControlInput {
        nodes: vec![],
        leader: Some(material(&node_keys)?),
        seal: None,
    };
    changes.effects = Some(engine.control_effects(&changes, &mut input)?);
    let submission = vault::propose(current, changes).context("cannot prepare the replacement")?;
    Ok((node_keys, submission))
}

fn resume(
    engine: &Engine,
    current: &Verified,
    staging: &Path,
    file: &Path,
    successor: &[u8; 32],
) -> Result<(NodeKeys, ControlSubmission)> {
    let text = fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let SignerFile::Decision(submission) = read_file(&text)? else {
        bail!("{} holds no decision", file.display());
    };
    ensure!(
        decision_status(current, &submission)?
            .candidate
            .control_head
            == *successor,
        "{} is not the decision of the staged replacement. Remove the file to start again",
        file.display()
    );
    let seed = fs::read(staging.join(Seed::FILE))?;
    let node_keys = NodeKeys::new(
        Seed::from_file(&seed).context("damaged staged seed")?,
        engine.custody_suite()?,
    );
    node_keys.attach_store(&staging.join("custody"))?;
    Ok((node_keys, submission))
}

/// The vault of the machine being replaced, where this is that machine.
fn previous(data: &Path, engine: &Engine, state: &ControlState) -> Result<Option<NodeKeys>> {
    let path = data.join(Seed::FILE);
    if !path.try_exists()? {
        return Ok(None);
    }
    let Some(seed) = Seed::from_file(&fs::read(path)?)
        .filter(|seed| seed.principal_key() == control::leader(state).signing_key)
    else {
        return Ok(None);
    };
    let node_keys = NodeKeys::new(seed, engine.custody_suite()?);
    node_keys.attach_store(&data.join("custody"))?;
    Ok(Some(node_keys))
}

fn adopt(
    engine: &Engine,
    id: TenantId,
    state: &ControlState,
    previous: &NodeKeys,
) -> Result<NodeKeys> {
    let node_keys = NodeKeys::new(
        Seed::generate().context("generating the node seed")?,
        engine.custody_suite()?,
    );
    let entitlement = control::entitlement(state, control::leader(state).id);
    node_keys
        .adopt(
            previous,
            &engine.records::<GuardKey>()?,
            &engine.records::<CustodialKey>()?,
            &engine.records::<CustodianPair>()?,
            entitlement.map(|e| e.value.id),
        )
        .context("a key in the local store of this machine is missing or damaged")?;
    check_ca(engine, id, state, &node_keys)?;
    Ok(node_keys)
}

fn material(node_keys: &NodeKeys) -> Result<LeaderMaterial> {
    Ok(LeaderMaterial {
        tls_key_fingerprint: local_member(node_keys)?.fingerprint,
        wg_public_key: node_keys.seed().wireguard_public_key(),
        pairs: None,
    })
}

/// The new seed must open the CA the workers already pin.
fn check_ca(
    engine: &Engine,
    tenant: TenantId,
    state: &ControlState,
    node_keys: &NodeKeys,
) -> Result<()> {
    let open = |slot| -> Result<Vec<u8>> {
        let (id, sealed) = engine.cluster_secret(slot)?;
        let key = CustodyKeyContext {
            cluster: tenant,
            suite: node_keys.suite,
            key: engine
                .latest::<CustodialKey>(sealed.key_id)?
                .and_then(|k| k.value)
                .context("missing leader scope key")?,
        };
        let pair = engine.custody_pair(sealed.key_id, Holder::LeaderAndStandbys)?;
        runtime::leader::open_with(node_keys, key, pair.as_ref(), id, &sealed)
            .context("the adopted keys do not open the cluster CA")
    };
    open(Slot::CaKey)?;
    ensure!(
        pki::fingerprint(&open(Slot::CaCert)?)
            == Some(state.cluster_identity.value.cluster_ca_fingerprint),
        "cluster CA conflicts with the control state"
    );
    Ok(())
}

fn check_known(
    request: &Replacement,
    log: &Appender,
    id: TenantId,
    head: &BlockReference,
) -> Result<()> {
    for &(seq, hash) in &request.known_heads {
        ensure!(
            seq <= head.block_seq,
            "a later head is known: block {seq}, and this history ends at block {}",
            head.block_seq
        );
        let block = datamodel::block_codec::decode_block(log.reader.get(id, seq)?.payload())
            .map_err(engine::Error::from)?;
        let known = engine::control::reference(block.block_seq.0, &block.seal);
        ensure!(
            known.core_head_hash == hash,
            "this history conflicts with the known block {seq}"
        );
    }
    Ok(())
}

fn intent(staging: &Path) -> Result<Option<([u8; 32], BlockReference)>> {
    let path = staging.join(MARKER);
    if !path.try_exists()? {
        return Ok(None);
    }
    let bytes = fs::read(path)?;
    let (successor, parent) = bytes
        .split_first_chunk::<32>()
        .context("damaged replacement marker")?;
    let parent = BlockReference::decode(parent).map_err(engine::Error::from)?;
    Ok(Some((*successor, parent)))
}

/// Put the staged files in place. Each step can run again.
fn finish(data: &Path, engine: Engine) -> Result<Replaced> {
    let staging = data.join(STAGING);
    let custody = staging.join("custody");
    if custody.try_exists()? {
        let live = data.join("custody");
        if live.try_exists()? {
            fs::remove_dir_all(&live)?;
        }
        fs::rename(custody, live)?;
    }
    let seed = staging.join(Seed::FILE);
    if seed.try_exists()? {
        fs::rename(seed, data.join(Seed::FILE))?;
    }
    fs::File::open(data)?.sync_all()?;
    let state = &engine.control().expect("a replayed log is founded").state;
    let mut keys = engine.records::<CustodialKey>()?;
    keys.retain(|key| key.public_key().is_some());
    let replaced = Replaced {
        node: engine.leader_node(),
        epoch: control::leadership_epoch(state).into(),
        block: engine.head().unwrap().block_seq.0,
        work: waiting(&engine)?,
        keys,
    };
    engine.close()?;
    remove(&staging.join("state.mat"))?;
    remove(&staging.join(MARKER))?;
    fs::remove_dir_all(staging)?;
    fs::File::open(data)?.sync_all()?;
    Ok(replaced)
}

/// Drop what an attempt staged before it committed anything.
fn discard(staging: &Path) -> Result<()> {
    remove(&staging.join(MARKER))?;
    remove(&staging.join(Seed::FILE))?;
    let custody = staging.join("custody");
    if custody.try_exists()? {
        fs::remove_dir_all(custody)?;
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
