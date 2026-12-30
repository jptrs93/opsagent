//! Replace the leader’s machine keys offline. Stage the new identity before
//! committing the root decision. A planned change carries the store forward.
//! After a loss, establish fresh keys and recover available historical keys.
mod unlock;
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
    Credential,
    vault::{self, MachineKeys, NodeKeys, Phrase, RootKeys},
};
use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
pub use unlock::unlock_leader;

const STAGING: &str = "replacement";
/// The control head of the intended decision, then the block it extends.
const MARKER: &str = "intent";
const LOST: &str = "lost";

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
    pub principal_id: u32,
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
    check_known(request, log, id, &head)?;
    if let Some((successor, parent)) = &staged {
        if current.control_head == *successor {
            return complete(request, log, engine);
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
    let (node_keys, mut submission, fresh, lost) = match (file, staged) {
        (Some(path), Some((successor, _))) => {
            let (node_keys, submission) = resume(&engine, &current, &staging, path, &successor)?;
            (
                node_keys,
                submission,
                false,
                staging.join(LOST).try_exists()?,
            )
        }
        (Some(path), None) => bail!(
            "{} holds a decision and no replacement is staged for it. Remove the file to start \
             again",
            path.display()
        ),
        (None, _) => {
            let (node_keys, submission, lost) = prepare(request, &engine, &current, &head)?;
            (node_keys, submission, true, lost)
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
        if lost {
            persist(&staging.join(LOST), b"")?;
        }
        persist(
            &staging.join(MachineKeys::FILE),
            &node_keys.machine_keys().file().0,
        )?;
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
        leader: Some(material(&node_keys, lost)?),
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
    complete(request, log, writer.detach(&id))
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
    engine: &Engine,
    current: &Verified,
    head: &BlockReference,
) -> Result<(NodeKeys, ControlSubmission, bool)> {
    let id = current.cluster_id;
    let state = &current.state;
    let leader = control::leader(state).id;
    println!(
        "Cluster {}\nLeader principal {}, epoch {}\nHead block {}, core head {}",
        hex::encode(id),
        leader,
        control::leadership_epoch(state),
        head.block_seq,
        hex::encode(head.core_head_hash)
    );
    let previous = previous(&request.data, engine, state)?;
    let lost = previous.is_none();
    let node_keys = if let Some(previous) = previous {
        adopt(engine, id, state, &previous)?
    } else {
        ensure!(
            request.accept_head.is_some(),
            "this machine does not hold the keys of the leader. Isolate the lost writer, compare this backup with other known heads and pass --accept-head {} to accept this history and possible loss",
            hex::encode(head.core_head_hash)
        );
        ensure!(
            !request.data.join(MachineKeys::FILE).try_exists()?
                && !request.data.join("custody").try_exists()?,
            "restore into a fresh backup directory without machine keys or a custody store"
        );
        NodeKeys::new(
            MachineKeys::generate().context("generating the machine keys")?,
            engine.custody_suite()?,
        )
    };
    let mut decision = control::Decision::new(state);
    decision.replace_keys(
        leader,
        datamodel::control::ParticipantKeys::member(
            node_keys.machine_keys().principal_key(),
            local_member(&node_keys)?.fingerprint,
        ),
    );
    decision.set_leader(leader, head.clone());
    let mut changes = decision.finish();
    let mut input = ControlInput {
        nodes: vec![],
        leader: Some(material(&node_keys, lost)?),
    };
    changes.effects = Some(engine.control_effects(&changes, &mut input)?);
    let submission = vault::propose(current, changes).context("cannot prepare the replacement")?;
    Ok((node_keys, submission, lost))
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

    let node_keys = NodeKeys::new(
        MachineKeys::read(&staging.join(MachineKeys::FILE)).context("damaged staged keys")?,
        engine.custody_suite()?,
    );
    node_keys.attach_store(&staging.join("custody"))?;
    Ok((node_keys, submission))
}

/// The vault of the machine being replaced, where this is that machine.
fn previous(data: &Path, engine: &Engine, state: &ControlState) -> Result<Option<NodeKeys>> {
    let path = data.join(MachineKeys::FILE);
    if !path.try_exists()? {
        return Ok(None);
    }
    let keys = MachineKeys::read(&path)?;
    if keys.principal_key() != control::leader(state).keys.signing_key {
        return Ok(None);
    }
    let node_keys = NodeKeys::new(keys, engine.custody_suite()?);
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
        MachineKeys::generate().context("generating the machine keys")?,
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
    check_workload_keys(engine, id, &node_keys)?;
    Ok(node_keys)
}

fn material(node_keys: &NodeKeys, lost: bool) -> Result<LeaderMaterial> {
    Ok(LeaderMaterial {
        lost,
        tls_key_fingerprint: local_member(node_keys)?.fingerprint,
        wg_public_key: node_keys.machine_keys().wireguard_public_key(),
        pairs: None,
    })
}

fn check_workload_keys(engine: &Engine, tenant: TenantId, node_keys: &NodeKeys) -> Result<()> {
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
            .context("the adopted keys do not open the workload CA")
    };
    open(Slot::WorkloadCaKey)?;
    open(Slot::WorkloadCaCert)?;
    Ok(())
}

fn check_known(
    request: &Replacement,
    log: &Appender,
    id: TenantId,
    head: &BlockReference,
) -> Result<()> {
    for &(seq, hash) in &request.known_heads {
        ensure!(seq > 0, "known heads start at block 1");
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
    let (_, parent) = intent(&staging)?.context("missing replacement marker")?;
    let custody = staging.join("custody");
    if custody.try_exists()? {
        let live = data.join("custody");
        if live.try_exists()? {
            fs::remove_dir_all(&live)?;
        }
        fs::rename(custody, live)?;
    }
    let key_file = staging.join(MachineKeys::FILE);
    if key_file.try_exists()? {
        fs::rename(key_file, data.join(MachineKeys::FILE))?;
    }
    fs::File::open(data)?.sync_all()?;
    let state = &engine.control().expect("a replayed log is founded").state;
    let mut keys = engine.records::<CustodialKey>()?;
    keys.retain(|key| key.public_key().is_some());
    let replaced = Replaced {
        principal_id: control::leader(state).id,
        epoch: control::leadership_epoch(state).into(),
        block: parent.block_seq + 1,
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
    remove(&staging.join(LOST))?;
    remove(&staging.join(MachineKeys::FILE))?;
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

/// A replacement is alone in its block. Only after that decision commits
/// can the new machine establish keys under its own signature.
fn complete(request: &Replacement, log: &Appender, mut engine: Engine) -> Result<Outcome> {
    let staging = request.data.join(STAGING);
    if staging.join(LOST).try_exists()? {
        let staged = |name: &str| -> Result<PathBuf> {
            let path = staging.join(name);
            Ok(if path.try_exists()? {
                path
            } else {
                request.data.join(name)
            })
        };
        let vault = NodeKeys::new(
            MachineKeys::read(&staged(MachineKeys::FILE)?)?,
            engine.custody_suite()?,
        );
        vault.attach_store(&staged("custody")?)?;
        let keys = request
            .phrase_file
            .as_deref()
            .map(phrase)
            .transpose()?
            .map(|p| RootKeys::of(&p));
        let recovery = keys.as_ref().map(|keys| [&keys.guard, &keys.custody]);
        engine = unlock::install(
            log,
            engine,
            &vault,
            recovery.as_ref().map_or(&[], |r| r.as_slice()),
            true,
        )?;
        crate::storage::save_leader_route(&request.data, &engine)?;
        // The root has explicitly admitted this machine on the accepted
        // history, including any earlier transfer between principals.
        if let Some(permit) = crate::storage::last_promotion(&engine)? {
            let dir = request.data.join("member");
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)?;
            persist(&dir.join("promoted"), &permit)?;
        }
    }
    Ok(Outcome::Replaced(finish(&request.data, engine)?))
}
