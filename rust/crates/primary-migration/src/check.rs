//! The check of a conversion: its log, replayed from the first block by an
//! engine that holds nothing, ends at the state the conversion left.
use crate::{Report, Result, legacy::NOT_WRITTEN};
use std::path::Path;

pub(crate) const PAGE: u32 = 16384;
pub(crate) const CHUNK: u64 = 128 << 20;

pub(crate) fn state(out: &Path, tenant: &[u8; 32]) -> std::path::PathBuf {
    let name: String = tenant.iter().map(|b| format!("{b:02x}")).collect();
    out.join(format!("{name}.mat"))
}

/// Replays the log at `out` into a state file in `scratch` and compares
/// its head with the head of the state the conversion wrote. Every block
/// holds an event, and every event of the core stream holds the mutations
/// its operation makes.
pub fn check(out: &Path, report: &Report, scratch: &Path) -> Result<()> {
    let page = matstate::PageSize::new(PAGE).unwrap();
    let converted = engine::Engine::open(state(out, &report.tenant), page)?;
    let log = blocklog::Log::open(out, CHUNK)?;
    let reader = log.reader();
    if reader.head(&report.tenant) != report.blocks {
        return Err("the log does not end at the last converted block".into());
    }
    if report.unspecified != 0 {
        return Err(format!("{} events state no operation", report.unspecified).into());
    }
    let mut rebuilt = engine::Engine::create(scratch.join("replayed.mat"), page)?;
    let mut writes = 0;
    for seq in 1..=report.blocks {
        let record = reader.get(report.tenant, seq)?;
        let block = datamodel::block_codec::decode_block(record.payload())
            .map_err(|_| format!("block {seq} does not decode"))?;
        writes += block.writes.len() as u64;
        if block.writes.is_empty() || block.seal.write_seq != writes {
            return Err(format!("block {seq} has an invalid global write sequence").into());
        }
        for event in &datamodel::wire::CoreStreamFrame::from_block(&block).events {
            engine::verifier::shape(event).map_err(|e| {
                let held: Vec<String> = event
                    .mutations
                    .iter()
                    .map(|m| format!("{:?} of type {}", m.header.kind, m.header.entity_type))
                    .collect();
                format!(
                    "block {seq}: an event of operation {:#x} holds {}: {e}",
                    event.header.operation_id,
                    held.join(", ")
                )
            })?;
        }
        // Reconstruct and verify each signed custody proposal before
        // applying its assigned contribution and recovery material.
        rebuilt
            .authenticate(&report.tenant, &block)
            .map_err(|e| format!("block {seq} does not authenticate: {e}"))?;
        rebuilt
            .replay(&block)
            .map_err(|e| format!("block {seq} does not replay: {e}"))?;
    }
    if writes != report.writes {
        return Err("the log does not end at the last converted write".into());
    }
    let (held, replayed) = (converted.head(), rebuilt.head());
    if held.map(|h| (h.block_seq, &h.seal)) != replayed.map(|h| (h.block_seq, &h.seal)) {
        return Err("the replayed log ends at another state than the conversion left".into());
    }
    settings(&converted)
}

/// A Rust primary opens the secrets its settings name with its master
/// alone. A secret of a space is sealed to the key of the space, so the
/// settings in force name no such secret.
fn settings(state: &engine::Engine) -> Result<()> {
    use datamodel::{
        entities::core::{Secret, SystemConfig},
        operations::EntityType,
    };
    let Some(config) = state.latest_view::<SystemConfig>(1)?.and_then(|v| v.value) else {
        return Ok(());
    };
    let mut pins = vec![];
    engine::settings_pins(&config, |series, id, version| {
        pins.push((series, id, version.0))
    });
    for (series, id, version) in pins {
        if series != EntityType::Secret as u32 {
            continue;
        }
        let secret = state
            .version::<Secret>(id, version)?
            .and_then(|v| v.value)
            .ok_or_else(|| format!("the settings name secret {id} version {version}, which the history does not hold"))?;
        if let Some(space) = secret.unredacted.space_id {
            return Err(format!(
                "the settings name secret {id} of space {}, which a Rust primary does not open",
                space.0
            )
            .into());
        }
    }
    Ok(())
}

/// The secrets a check opened: those sealed to the key of a space or of no
/// space, and those sealed under the master.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    pub custodial: u64,
    pub system: u64,
}

/// Opens every version of every secret of the log at `out` as the Rust
/// primary and the holder of a share open it, and compares the value with
/// the value the store at `source` holds. The conversion does not write
/// the keys that open them yet.
pub fn check_secrets(
    _source: &Path,
    _out: &Path,
    _report: &Report,
    _keys: &crate::Keys,
) -> Result<Opened> {
    Err(NOT_WRITTEN.into())
}
