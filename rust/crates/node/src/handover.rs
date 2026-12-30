//! Offline, planned handover. Root signatures authorise the successor.
//! The two machine receipts bind readiness and retirement to that same
//! control head, including the exact last block of the retiring epoch.
use crate::{DATA, Feed, root, supervisor};
use anyhow::{Context, Result, bail, ensure};
use application::local::persist;
use auth::vault::{self, MachineKeys, verify_control_key};
use client::root::{SignerFile, decision_file};
use datamodel::{
    Record, codec,
    control::{EntityVersion, SigningKey},
    protocols::{BatchFormat, ControlSubmission, ReplayBatch, messages::ClusterSubscribe},
    wire::ControlSequence,
};
use engine::{Committer, Engine, replica::Standby};
use runtime::replication::{Inventory, open_engine, open_log};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(clap::Args)]
pub(super) struct Command {
    #[arg(long, default_value = DATA)]
    data: PathBuf,
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Show the last durable block number on either machine.
    Position,
    /// Save the final blocks of the stopped leader after the standby's position.
    Export {
        #[arg(long)]
        after: u64,
        #[arg(long)]
        out: PathBuf,
    },
    /// On the standby, prepare the decision and control files for root sign.
    Propose {
        #[arg(long)]
        tail: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        control_out: PathBuf,
    },
    /// Verify the signed decision and local material. Save a readiness receipt.
    Check {
        #[arg(long)]
        decision: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Local primary options in JSON, including paths to any TLS files.
        #[arg(long)]
        host: Option<PathBuf>,
    },
    /// Fence the old leader and save its signed retirement receipt.
    Retire {
        #[arg(long)]
        decision: PathBuf,
        #[arg(long)]
        ready: PathBuf,
        /// Cluster listener of the new leader for the old node to follow.
        #[arg(long)]
        cluster_addr: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// After retirement, commit the first block of the new epoch on the standby.
    Promote {
        #[arg(long)]
        decision: PathBuf,
        #[arg(long)]
        retired: PathBuf,
    },
}

const READY: &[u8] = b"OpenDeploy/standby-ready/v1";
const RETIRED: &[u8] = b"OpenDeploy/writer-retired/v1";

fn digest(purpose: &[u8], next: &control::Verified) -> [u8; 32] {
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    digest.update(purpose);
    digest.update(&next.cluster_id);
    digest.update(&next.control_head);
    digest.finish().as_ref().try_into().unwrap()
}

fn receipt(
    out: root::NewFile,
    machine_keys: &MachineKeys,
    purpose: &[u8],
    next: &control::Verified,
) -> Result<()> {
    let signature = machine_keys.signer().sign(&digest(purpose, next));
    out.write(hex::encode(signature.as_ref()).as_bytes())
}

fn verify(path: &Path, key: &SigningKey, purpose: &[u8], next: &control::Verified) -> Result<()> {
    let signature = hex::decode(fs::read_to_string(path)?.trim())?;
    ensure!(
        verify_control_key(key, &digest(purpose, next), &signature),
        "invalid handover receipt"
    );
    Ok(())
}

fn signed(engine: &Engine, path: &Path) -> Result<(ControlSubmission, control::Verified)> {
    let SignerFile::Decision(submission) = root::signer_file(path)? else {
        bail!("expected a signed decision")
    };
    let previous = engine.control().context("missing control history")?;
    let incoming =
        control::leader_update(&submission.write.changes).context("missing promotion")?;
    ensure!(
        control::standby_assignment(&previous.state, incoming.principal_id).is_some(),
        "successor is not a standby"
    );
    let mut expected = control::Decision::new(&previous.state);
    expected.promote(incoming.principal_id, engine.block_reference().unwrap());
    ensure!(
        submission.nodes.is_empty() && submission.write.changes == expected.finish(),
        "expected only a promotion at this exact block"
    );
    let next = vault::check_submission(previous, &submission)?
        .accepted
        .context("missing signatures for promotion")?;
    Ok((submission, next))
}

fn check_host(
    data: &Path,
    supplied: Option<PathBuf>,
    engine: &Engine,
    machine_keys: &std::sync::Arc<MachineKeys>,
) -> Result<()> {
    let mut options = match (Feed::load(data)?, supplied) {
        (Feed::Host { options }, None) => *options,
        (Feed::Host { .. }, Some(_)) => bail!("edit the local host options in run.json"),
        (Feed::Subscribe { .. }, Some(path)) => serde_json::from_slice(&fs::read(path)?)?,
        (
            Feed::Subscribe {
                underlay_address,
                web_ca,
                ..
            },
            None,
        ) => {
            let path = data.join("host.json");
            if path.try_exists()? {
                serde_json::from_slice(&fs::read(path)?)?
            } else {
                serde_json::from_value(serde_json::json!({
                    "underlay_address": underlay_address.unwrap_or(std::net::Ipv4Addr::LOCALHOST.into()),
                    "web_ca": web_ca,
                }))?
            }
        }
    };
    for path in [
        &options.cert,
        &options.key,
        &options.web_ca,
        &options.releases,
        &options.web,
    ]
    .into_iter()
    .flatten()
    {
        ensure!(
            path.is_absolute() && path.try_exists()?,
            "missing absolute local path {}",
            path.display()
        );
    }
    options.data = data.to_owned();
    primary::check_host(&options, engine, machine_keys.clone())?;
    persist(
        &data.join("host.json"),
        &serde_json::to_vec_pretty(&options)?,
    )?;
    Ok(())
}

pub(super) fn run(Command { data, action }: Command) -> Result<()> {
    let _lock = supervisor::lock(&data)?;
    let (node, machine_keys) = supervisor::identity(&data)?;
    ensure!(
        data.join("writer.lock").try_exists()?,
        "no local replica log"
    );
    let (log, writer) = open_log(&data)?;
    let result = execute(&data, action, node, machine_keys, log);
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("log appender failed"))?;
    result
}

fn execute(
    data: &Path,
    action: Action,
    node: u64,
    machine_keys: MachineKeys,
    log: blocklog::Appender,
) -> Result<()> {
    let [id] = log.reader.tenants()[..] else {
        bail!("expected one local cluster log")
    };
    let head = log.reader.head(&id);
    if matches!(action, Action::Position) {
        println!("{head}");
        return Ok(());
    }
    let mut engine = open_engine(data, id)?;
    if matches!(action, Action::Export { .. } | Action::Retire { .. }) {
        engine.recover_controlled(&log.reader, id)?;
        return outgoing(data, action, node, machine_keys, log, engine, id);
    }
    incoming(data, action, node, machine_keys, log, engine, id)
}

fn outgoing(
    data: &Path,
    action: Action,
    node: u64,
    machine_keys: MachineKeys,
    log: blocklog::Appender,
    engine: Engine,
    id: [u8; 32],
) -> Result<()> {
    let current = engine.control().context("missing local control history")?;
    let leader = control::leader(&current.state);
    let epoch = control::leadership_epoch(&current.state);
    let head = log.reader.head(&id);
    if let Action::Export { after, out } = action {
        ensure!(
            machine_keys.principal_key() == leader.keys.signing_key,
            "export on the retiring leader"
        );
        ensure!(after < head, "no additional blocks at this position");
        let mut data = Vec::new();
        for seq in after + 1..=head {
            codec::put_len_prefixed(&mut data, log.reader.get(id, seq)?.payload());
        }
        let batch = ReplayBatch {
            first: after + 1,
            through: head,
            format: BatchFormat::Plain,
            data,
        };
        return root::save(&out, &batch.encoded());
    }
    if let Action::Retire {
        decision,
        ready,
        cluster_addr,
        out,
    } = action
    {
        ensure!(
            node == engine.leader_route()
                && machine_keys.principal_key() == leader.keys.signing_key,
            "retire on the current leader"
        );
        let (request, next) = signed(&engine, &decision)?;
        verify(
            &ready,
            &control::leader(&next.state).keys.signing_key,
            READY,
            &next,
        )?;
        let out = root::NewFile::create(&out)?;
        let pending = data.join(format!("{}.{}.handover", hex::encode(id), epoch));
        if log.reader.fenced(&id, epoch.into())? {
            // After a crash only the originally checked decision can obtain a receipt.
            ensure!(
                fs::read(pending)? == next.control_head,
                "already retired for another decision"
            );
        } else {
            let mut writer = Committer::<()>::new(log);
            let position = current.clone();
            writer.attach(id, engine, |_, block| {
                engine::control::verify_seal(
                    &position,
                    block.epoch,
                    &engine::control::reference(block.block_seq.0, &block.seal),
                    engine::control::replaces_leader(block),
                    &block.seal.signature,
                )
            })?;
            worker::configure_trust(data, None, Some(&hex::encode(id)), None, true)
                .map_err(anyhow::Error::from_boxed)?;
            persist(&data.join("member/upstream"), cluster_addr.as_bytes())?;
            persist(&pending, &next.control_head)?;
            writer
                .retire(id, request.control_seq.0, &request.write)?
                .close()?;
        }
        return receipt(out, &machine_keys, RETIRED, &next);
    }
    unreachable!()
}

fn incoming(
    data: &Path,
    action: Action,
    node: u64,
    machine_keys: MachineKeys,
    log: blocklog::Appender,
    engine: Engine,
    id: [u8; 32],
) -> Result<()> {
    ensure!(
        worker::standby::cluster(data).map_err(anyhow::Error::from_boxed)? == id,
        "standby log differs from pinned cluster"
    );
    let mut standby = Standby::open(id, node, engine, log)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let machine_keys = std::sync::Arc::new(machine_keys);
    let mut inventory = Inventory::new(machine_keys.clone(), data.join("custody"));
    match action {
        Action::Propose {
            tail,
            out,
            control_out,
        } => {
            if let Some(path) = tail {
                let batch = ReplayBatch::decode(&fs::read(path)?)
                    .map_err(|_| anyhow::anyhow!("invalid final blocks"))?;
                standby.receive(ClusterSubscribe::Replay(batch))?;
            }
            inventory.check_assignment(&standby)?;
            let proposal = standby.proposal()?;
            let engine = standby.engine();
            let previous = engine.control().unwrap();
            let decision = vault::propose(previous, proposal.changes)?;
            let sequence = ControlSequence {
                checkpoint: None,
                first: EntityVersion(1),
                writes: engine.control_sequence(0)?,
            };
            root::save(&control_out, root::control_line(&sequence).as_bytes())?;
            root::save(&out, decision_file(&decision).as_bytes())
        }
        Action::Check {
            decision,
            host,
            out,
        } => {
            let (request, next) = signed(standby.engine(), &decision)?;
            inventory.check_promotion(&mut standby, &request.write, now)?;
            check_host(data, host, standby.engine(), &machine_keys)?;
            receipt(root::NewFile::create(&out)?, &machine_keys, READY, &next)
        }
        Action::Promote { decision, retired } => {
            let (request, next) = signed(standby.engine(), &decision)?;
            let outgoing = control::leader(&standby.engine().control().unwrap().state);
            verify(&retired, &outgoing.keys.signing_key, RETIRED, &next)?;
            check_host(data, None, standby.engine(), &machine_keys)?;
            inventory.check_promotion(&mut standby, &request.write, now)?;
            // The permit has no effect until that epoch is durable.
            persist(&data.join("member/promoted"), &request.write.encoded())?;
            let (engine, _) = inventory.promote(standby, request.write, now)?;
            engine.close()?;
            Ok(())
        }
        _ => unreachable!(),
    }
}
