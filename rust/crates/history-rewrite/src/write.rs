//! Writes the history in the new form: a block log and the materialised
//! state of each tenant, in a directory the call makes.
use crate::{
    Plan, Result, check,
    control::Keys,
    plan::{self, CHUNK, Pass},
    steps::{STEPS, Step},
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

/// Rebuild just the state in a temporary directory. This checks the
/// machine key, founder and sealed CA without signing or writing a log.
pub fn dry_run(source: &Path, public_origin: Option<&str>, root: &Path) -> Result<Vec<Plan>> {
    let log = plan::open(source)?;
    let old = log.reader();
    let mut plans = plan::scan(&old, STEPS, public_origin)?;
    if let [plan] = plans.as_mut_slice()
        && plan.source_version == plan::PREVIOUS
        && plan.refusals().is_empty()
    {
        let keys = Keys::read(source, root)?;
        let scratch = tempfile::tempdir()?;
        let result = write(
            &old,
            None,
            scratch.path(),
            plan.tenant,
            STEPS,
            public_origin,
            Some(&keys),
        )?;
        *plan = result.plan;
    } else if plans.len() > 1 {
        return Err("expected one self-hosted cluster".into());
    }
    Ok(plans)
}

/// Rewrites the history at `source` into the new directory `out` and checks
/// the result. Nothing is returned, and nothing is written, when every step
/// is applied already.
pub fn run(
    source: &Path,
    out: &Path,
    public_origin: Option<&str>,
    root: &Path,
) -> Result<Option<Vec<Rewrite>>> {
    rewrite(source, out, STEPS, public_origin, Some(root))
}

pub(crate) fn rewrite(
    source: &Path,
    out: &Path,
    steps: &'static [Step],
    public_origin: Option<&str>,
    root: Option<&Path>,
) -> Result<Option<Vec<Rewrite>>> {
    if out.try_exists()? {
        return Err(format!("{} exists already", out.display()).into());
    }
    let source_log = plan::open(source)?;
    let old = source_log.reader();
    let plans = plan::scan(&old, steps, public_origin)?;
    let refusals: Vec<String> = plans.iter().flat_map(Plan::refusals).collect();
    if !refusals.is_empty() {
        return Err(refusals.join("\n").into());
    }
    if plans
        .iter()
        .all(|plan| plan.source_version == engine::BLOCK_VERSION)
    {
        return Ok(None);
    }
    if plans.len() != 1 {
        return Err("expected one self-hosted cluster".into());
    }
    let keys = root.map(|path| Keys::read(source, path)).transpose()?;
    std::fs::DirBuilder::new().mode(0o700).create(out)?;
    let mut rewrites = vec![];
    {
        let mut log = Log::open(out, CHUNK)?;
        for plan in &plans {
            rewrites.push(write(
                &old,
                Some(&mut log),
                out,
                plan.tenant,
                steps,
                public_origin,
                keys.as_ref(),
            )?);
        }
    }
    let new_log = Log::open(out, CHUNK)?;
    for rewrite in &rewrites {
        check::check(&old, &new_log.reader(), out, rewrite, steps)?;
    }
    let mut text = format!("history rewritten from {}\n", source.display());
    for rewrite in &rewrites {
        text += &format!(
            "{}  last block before: {}\n  last block after: {}\n",
            rewrite.plan,
            reference(&rewrite.old_head),
            reference(&rewrite.new_head)
        );
    }
    std::fs::write(out.join("rewrite.txt"), text)?;
    Ok(Some(rewrites))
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
    mut log: Option<&mut Log>,
    out: &Path,
    tenant: [u8; 32],
    steps: &'static [Step],
    public_origin: Option<&str>,
    keys: Option<&Keys>,
) -> Result<Rewrite> {
    let mut engine = Engine::create(state(out, &tenant), page())?;
    let mut pass = Pass::new(tenant, steps, plan::PREVIOUS, public_origin);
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
        let Some(log) = log.as_deref_mut() else {
            continue;
        };
        unwritten.push(engine::record(tenant, &block)?);
        if unwritten.len() == 256 {
            log.append(&unwritten)?;
            unwritten.clear();
        }
    }
    if !unwritten.is_empty() {
        log.unwrap().append(&unwritten)?;
    }
    let old_head = pass.before.clone().ok_or("missing original head")?;
    let mut plan = pass.finish();
    if let Some(keys) = keys {
        plan.cluster_ca_fingerprint = Some(keys.prepare(&engine, &tenant)?);
    }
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
