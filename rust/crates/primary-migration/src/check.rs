//! The check of a conversion: its log, replayed from the first block by an
//! engine that holds nothing, ends at the state the conversion left.
use crate::{Report, Result};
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
    for seq in 1..=report.blocks {
        let record = reader.get(report.tenant, seq)?;
        let block = datamodel::block_codec::decode_block(record.payload())
            .map_err(|_| format!("block {seq} does not decode"))?;
        if block.core.is_none() && block.reported.is_none() {
            return Err(format!("block {seq} holds no event").into());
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
        rebuilt
            .replay_encoded(record.payload())
            .map_err(|e| format!("block {seq} does not replay: {e}"))?;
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
    let Some(config) = state.latest::<SystemConfig>(1)?.and_then(|v| v.value) else {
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
/// the value the store at `source` holds. A copy the conversion made for
/// the settings holds the value of the version it copies.
pub fn check_secrets(
    source: &Path,
    out: &Path,
    report: &Report,
    keys: &crate::Keys,
) -> Result<Opened> {
    use crate::schema::core_entity::Value;
    use datamodel::{
        entities::core::{CustodialKey, CustodySuite, PositiveU32, SecretRef, SecretSealed},
        operations::{Entity, EntityType},
        protocols::CustodyKeyContext,
    };
    use std::collections::HashMap;
    let page = matstate::PageSize::new(PAGE).unwrap();
    let state = engine::Engine::open(state(out, &report.tenant), page)?;
    let contexts: HashMap<u64, CustodyKeyContext> = state
        .records::<CustodialKey>()?
        .into_iter()
        .map(|key| {
            let context = CustodyKeyContext {
                cluster: report.tenant,
                suite: CustodySuite::Standard,
                key,
            };
            (context.key.id, context)
        })
        .collect();
    let log = blocklog::Log::open(out, CHUNK)?;
    let reader = log.reader();
    let mut sealed: HashMap<(u64, u32), SecretSealed> = HashMap::new();
    for seq in 1..=report.blocks {
        let record = reader.get(report.tenant, seq)?;
        let block = datamodel::block_codec::decode_block(record.payload())
            .map_err(|_| format!("block {seq} does not decode"))?;
        for m in block
            .core
            .iter()
            .flat_map(|s| &s.events)
            .flat_map(|e| &e.mutations)
        {
            let Some(payload) = &m.body.payload else {
                continue;
            };
            if m.header.entity_type != EntityType::Secret as u32 {
                continue;
            }
            let Entity::Secret(secret) = Entity::decode(m.header.entity_type, payload)
                .map_err(|_| format!("secret {} does not decode", m.header.entity_id))?
            else {
                unreachable!()
            };
            let seal = secret
                .redacted
                .sealed
                .ok_or_else(|| format!("secret {} holds no seal", m.header.entity_id))?;
            sealed.insert((m.header.entity_id, m.header.version), seal);
        }
    }
    let mut opened = Opened::default();
    let copies: HashMap<(u64, u32), (u64, u32)> = report
        .copied_secrets
        .iter()
        .map(|c| ((c.source, c.source_version), (c.copy, c.version)))
        .collect();
    let source = crate::source::Source::open(source)?;
    source.blocks(report.source_blocks, |block| {
        for m in block.core.into_iter().flat_map(|e| e.mutations) {
            let Some(Value::Secret(stored)) = m.value else {
                continue;
            };
            let at = (m.entity_id, m.version);
            let Some(seal) = sealed.remove(&at) else {
                continue;
            };
            let name = format!("secret {} version {}", at.0, at.1);
            let want = keys.value(at.0, &stored.sealed.ok_or("a secret of no seal")?)?;
            let key = match &seal {
                SecretSealed::CustodialSealed(c) => Some(
                    contexts
                        .get(&c.key_id)
                        .ok_or_else(|| format!("{name} names a key the state does not hold"))?,
                ),
                SecretSealed::PrimarySealed(_) => None,
            };
            let reference = SecretRef {
                secret_id: at.0,
                version: PositiveU32(at.1),
            };
            let got = keys
                .reveal(report.primary_node, reference, key, &seal)
                .ok_or_else(|| format!("{name} of the new history does not open"))?;
            if *got != *want {
                return Err(format!("{name} opens to another value than the source holds").into());
            }
            if key.is_some() {
                opened.custodial += 1;
            } else {
                opened.system += 1;
            }
            if let Some(copy) = copies.get(&at) {
                let name = format!("secret {} version {}", copy.0, copy.1);
                let seal = sealed
                    .remove(copy)
                    .ok_or_else(|| format!("{name} is not in the new history"))?;
                let reference = SecretRef {
                    secret_id: copy.0,
                    version: PositiveU32(copy.1),
                };
                let got = keys
                    .reveal(report.primary_node, reference, None, &seal)
                    .ok_or_else(|| format!("{name} of the new history does not open"))?;
                if *got != *want {
                    return Err(format!(
                        "{name} opens to another value than the version it copies holds"
                    )
                    .into());
                }
                opened.system += 1;
            }
        }
        Ok(())
    })?;
    if let Some((id, version)) = sealed.keys().next() {
        return Err(format!("secret {id} version {version} is not in the source").into());
    }
    Ok(opened)
}
