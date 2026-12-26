//! The checks of a rewrite, made from the two logs on disk.
use crate::{
    Requests, Result, Rewrite, field, legacy, lifecycle,
    passwords::Passwords,
    plan, requests,
    steps::Step,
    write::{page, state},
};
use blocklog::Reader;
use datamodel::{Record, block::WriteEvent, operations::Entity, wire::CoreStreamFrame};
use engine::Engine;
use std::path::Path;

type Difference = std::result::Result<(), &'static str>;

/// Compare each surviving write and its original block time after the
/// declared conversions. Every new payload is what the current release
/// writes. An engine that holds nothing replays the new log to the state
/// the rewrite left, and that state opens as a primary opens it.
pub(crate) fn check(
    old: &Reader,
    new: &Reader,
    out: &Path,
    rewrite: &Rewrite,
    steps: &[Step],
) -> Result<()> {
    let tenant = rewrite.plan.tenant;
    let extra = u64::from(rewrite.plan.cluster_ca_fingerprint.is_some());
    if new.head(&tenant) != rewrite.plan.blocks + extra
        || rewrite.plan.blocks + rewrite.plan.omitted_blocks != old.head(&tenant)
    {
        return Err("unexpected number of output blocks".into());
    }
    let scratch = out.join("check");
    std::fs::create_dir(&scratch)?;
    let mut replayed = Engine::create(scratch.join("replayed.mat"), page())?;
    let mut requests = Requests::default();
    let mut lifecycle = lifecycle::Lifecycle::default();
    let mut passwords = Passwords::default();
    let mut previous = [0; 32];
    let mut write_seq = 0;
    let mut seq = 0;
    for source_seq in 1..=old.head(&tenant) {
        let original = legacy::read(old, tenant, source_seq)?;
        let mut expected = requests::merge(original.core, original.reported)?;
        passwords.rewrite(&mut expected)?;
        lifecycle.rewrite(&mut expected, original.time)?;
        requests.translate(original.time, &mut expected)?;
        if expected.is_empty() {
            continue;
        }
        seq += 1;
        let block = plan::current(new, tenant, seq)?;
        if (original.epoch, original.time) != (block.epoch, block.time) {
            return Err(format!("block {seq}: another epoch or time").into());
        }
        if !block.seal.signature.is_empty() {
            return Err(format!("block {seq}: a signed block").into());
        }
        write_seq += expected.len() as u64;
        if block.seal.write_seq != write_seq {
            return Err(format!("block {seq}: wrong global write sequence").into());
        }
        same(
            &expected,
            &block.writes,
            rewrite.plan.public_origin.as_deref(),
            steps,
        )
        .map_err(|difference| format!("block {seq}: {difference}"))?;
        let frame = CoreStreamFrame::from_block(&block);
        if frame.history_hash(&previous) != block.seal.core.hash {
            return Err(format!("block {seq}: redacted core stream disagrees with seal").into());
        }
        previous = block.seal.core.hash;
    }
    if seq + extra != new.head(&tenant) || write_seq != rewrite.plan.events {
        return Err("unexpected number of retained blocks or writes".into());
    }
    replayed
        .recover_controlled(new, tenant)
        .map_err(|error| format!("the new history does not replay: {error}"))?;
    if let Some(pin) = rewrite.plan.cluster_ca_fingerprint {
        let control = replayed.control().ok_or("missing CA successor")?;
        let last = plan::current(new, tenant, seq + 1)?;
        if control.control_seq != 2
            || control.state.cluster_identity.value.cluster_ca_fingerprint != pin
            || last.writes.len() != 1
            || last.writes[0].mutations.len() != 1
            || last.seal.write_seq != write_seq + 1
        {
            return Err("unexpected CA successor".into());
        }
    }
    let mut written = Engine::open(state(out, &tenant), page())?;
    written
        .recover_controlled(new, tenant)
        .map_err(|error| format!("the new history does not open as a primary opens it: {error}"))?;
    let head = |engine: &Engine| {
        engine
            .head()
            .map(|head| (head.block_seq, head.seal.clone()))
    };
    if head(&written) != head(&replayed)
        || written.block_reference().as_ref() != Some(&rewrite.new_head)
    {
        return Err("the replayed log ends at another state than the rewrite left".into());
    }
    written.close()?;
    replayed.close()?;
    std::fs::remove_dir_all(&scratch)?;
    Ok(())
}

fn same(
    old: &[WriteEvent],
    new: &[WriteEvent],
    public_origin: Option<&str>,
    steps: &[Step],
) -> Difference {
    if old.len() != new.len() {
        return Err("another number of events");
    }
    for (old, new) in old.iter().zip(new) {
        if old.header != new.header || old.mutations.len() != new.mutations.len() {
            return Err("another event");
        }
        if old.signature != new.signature {
            return Err("another event signature");
        }
        for (old, new) in old.mutations.iter().zip(&new.mutations) {
            if old.header != new.header {
                return Err("another mutation");
            }
            let entity_type = new.header.entity_type;
            match (&old.body.payload, &new.body.payload) {
                (None, None) => {}
                (Some(old), Some(new)) => payload(entity_type, old, new, public_origin, steps)?,
                _ => return Err("another mutation"),
            }
        }
    }
    Ok(())
}

fn payload(
    entity_type: u32,
    old: &[u8],
    new: &[u8],
    public_origin: Option<&str>,
    steps: &[Step],
) -> Difference {
    let mut entity =
        Entity::decode(entity_type, new).map_err(|_| "a payload that does not decode")?;
    if entity.encoded() != new {
        return Err("a payload the current release writes otherwise");
    }
    if let Entity::AuthzGrantTemplate(template) = &mut entity
        && template.builtin
        && template.name.0 == "cluster_admin"
    {
        if template.spec.rules.pop() != Some(engine::builtin::custody_rotation())
            || template.encoded() != old
        {
            return Err("unexpected change to the cluster administrator template");
        }
        return Ok(());
    }
    if let Entity::SystemConfig(mut config) = entity {
        if config
            .unredacted
            .settings
            .auth
            .public_origin
            .take()
            .as_deref()
            != public_origin
            || config.encoded()
                != field::without(old, &[3, 2, 3]).map_err(|_| "invalid legacy auth settings")?
        {
            return Err("unexpected change to system configuration");
        }
        return Ok(());
    }
    let (mut old, mut new) = (old.to_vec(), new.to_vec());
    for step in steps.iter().filter(|step| step.entity_type == entity_type) {
        old = field::without(&old, step.path).map_err(|_| "an old payload that is no record")?;
        new = field::without(&new, step.path).map_err(|_| "a new payload that is no record")?;
    }
    if old == new {
        Ok(())
    } else {
        Err("a payload that differs outside the field of a step")
    }
}
