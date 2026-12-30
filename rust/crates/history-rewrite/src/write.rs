//! Writes the history in the new form: a block log and the materialised
//! state of each tenant, in a directory the call makes.
use crate::{
    Plan, Result, check,
    plan::{self, CHUNK, Pass},
    steps::STEPS,
};
use blocklog::{Log, Reader};
use datamodel::control::BlockReference;
use engine::Engine;
use std::{
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

/// The rewrite of one tenant, with the last block of its history before
/// and after.
#[derive(Debug)]
pub struct Rewrite {
    pub plan: Plan,
    pub old_head: BlockReference,
    pub new_head: BlockReference,
}

pub(crate) fn page() -> matstate::PageSize {
    matstate::PageSize::new(16384).unwrap()
}

pub(crate) fn state(directory: &Path, tenant: &[u8; 32]) -> PathBuf {
    directory.join(format!("{}.mat", plan::hex(tenant)))
}

/// Read the source log under the same lock as a rewrite.
pub fn dry_run(source: &Path, public_origin: Option<&str>) -> Result<Plan> {
    let log = plan::open(source)?;
    plan::scan(&log.reader(), STEPS, public_origin)
}

/// Rewrites the history at `source` into the new directory `out` and checks
/// the result. Nothing is returned, and nothing is written, when every step
/// is applied already.
pub fn run(source: &Path, out: &Path, public_origin: Option<&str>) -> Result<Option<Rewrite>> {
    if out.try_exists()? {
        return Err(format!("{} exists already", out.display()).into());
    }
    let source_log = plan::open(source)?;
    let old = source_log.reader();
    let plan = plan::scan(&old, STEPS, public_origin)?;
    let refusals = plan.refusals();
    if !refusals.is_empty() {
        return Err(refusals.join("\n").into());
    }
    if plan.source_version == engine::BLOCK_VERSION {
        return Ok(None);
    }
    std::fs::DirBuilder::new().mode(0o700).create(out)?;
    let rewrite = {
        let mut log = Log::open(out, CHUNK)?;
        write(&old, &mut log, out, plan.tenant, public_origin)?
    };
    let new_log = Log::open(out, CHUNK)?;
    check::check(&old, &new_log.reader(), out, &rewrite, STEPS)?;
    let text = format!(
        "history rewritten from {}\n{}  last block before: {}\n  last block after: {}\n",
        source.display(),
        rewrite.plan,
        reference(&rewrite.old_head),
        reference(&rewrite.new_head),
    );
    std::fs::write(out.join("rewrite.txt"), text)?;
    Ok(Some(rewrite))
}

pub(crate) fn reference(block: &BlockReference) -> String {
    format!(
        "block {}, core {}, reported {}",
        block.block_seq,
        plan::hex(&block.core_head_hash),
        plan::hex(&block.reported_head_hash)
    )
}

fn write(
    old: &Reader,
    log: &mut Log,
    out: &Path,
    tenant: [u8; 32],
    public_origin: Option<&str>,
) -> Result<Rewrite> {
    let mut engine = Engine::create(state(out, &tenant), page())?;
    let mut pass = Pass::new(tenant, STEPS, plan::PREVIOUS, public_origin);
    let mut unwritten = vec![];
    for seq in 1..=old.head(&tenant) {
        let block = crate::legacy::read(old, tenant, seq)?;
        let (epoch, time) = (block.epoch, block.time);
        let writes = pass.block(block)?;
        if writes.is_empty() {
            continue;
        }
        let block = engine
            .restate(epoch, time, &writes)
            .map_err(|error| format!("block {seq} does not restate: {error}"))?;
        unwritten.push(engine::record(tenant, &block)?);
        if unwritten.len() == 256 {
            log.append(&unwritten)?;
            unwritten.clear();
        }
    }
    if !unwritten.is_empty() {
        log.append(&unwritten)?;
    }
    let old_head = pass.before.clone().ok_or("missing original head")?;
    let plan = pass.finish();
    engine.sync()?;
    let new_head = engine
        .block_reference()
        .expect("a tenant of a log holds a block");
    engine.close()?;
    Ok(Rewrite {
        old_head,
        plan,
        new_head,
    })
}
