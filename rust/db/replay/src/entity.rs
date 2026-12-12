use crate::log::Block;
use crate::retention::Prune;
use matstate::Changes;
use std::collections::{BTreeMap, BTreeSet};

use datamodel::entities::core::{NonEmptyBytes, PositiveU64};
use datamodel::materialised::BlockMeta;
use datamodel::storage::{self, EntitySeriesFacts, StateFacts};
use matstate::{Record, Write};
use sha2::{Digest, Sha256};

pub(crate) const KEY_LENGTH: u32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ElementKey {
    pub(crate) entity_id: u64,
    pub(crate) version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Element {
    pub(crate) key: ElementKey,
    pub(crate) body: storage::Element,
}

impl ElementKey {
    pub(crate) fn bytes(&self) -> [u8; 12] {
        let mut bytes = [0; 12];
        bytes[..8].copy_from_slice(&self.entity_id.to_be_bytes());
        bytes[8..].copy_from_slice(&self.version.to_be_bytes());
        bytes
    }
}

pub(crate) fn element(record: &Record) -> Element {
    let (entity_id, version) = record.key[..12].split_at(8);
    Element {
        key: ElementKey {
            entity_id: u64::from_be_bytes(entity_id.try_into().expect("8 bytes")),
            version: u32::from_be_bytes(version.try_into().expect("4 bytes")),
        },
        body: storage::Element::decode(&record.bytes).expect("the bytes of an element"),
    }
}

pub(crate) fn state_facts(block: &BlockMeta) -> Vec<u8> {
    let facts = StateFacts {
        block: block.clone(),
        versions: Vec::new(),
    };
    let mut encoded = Vec::new();
    facts.encode(&mut encoded);
    encoded
}

pub(crate) fn series_facts(encoded: &[u8]) -> EntitySeriesFacts {
    EntitySeriesFacts::decode(encoded).expect("the facts of a series")
}

#[derive(Debug, Default)]
pub(crate) struct Positions {
    next: BTreeMap<u32, u64>,
    skipped: BTreeMap<u32, Vec<u64>>,
}

impl Positions {
    pub(crate) fn number(&self, id: u32, position: u64) -> u64 {
        let skipped = self
            .skipped
            .get(&id)
            .map_or(0, |v| v.partition_point(|&n| n < position));
        position + 1 - skipped as u64
    }
}

#[derive(Default)]
struct Batch<'a> {
    adds: Vec<&'a Element>,
    prunes: BTreeSet<ElementKey>,
    entities: u64,
}

pub(crate) fn apply(
    write: &mut Write<'_>,
    blocks: &[Block],
    due: &[Prune],
    positions: &mut Positions,
) -> Result<(), matstate::Error> {
    let mut batches: BTreeMap<u32, Batch<'_>> = BTreeMap::new();
    for (id, elements) in blocks.iter().flat_map(|b| &b.elements) {
        batches.entry(*id).or_default().adds.extend(elements);
    }
    for prune in due {
        let batch = batches.entry(prune.entity_type).or_default();
        batch.prunes.insert(prune.key);
        batch.entities += prune.entities;
    }
    for (id, batch) in batches {
        let mut facts = series_facts(write.facts(id));
        let mut encoded = Vec::new();
        let repeated = write.state.key_lengths[&id] > KEY_LENGTH;
        let next = positions.next.entry(id).or_default();
        for e in batch.adds {
            let pos = *next;
            *next += 1;
            facts.next_entity_id = facts
                .next_entity_id
                .max(Some(PositiveU64(e.key.entity_id + 1)));
            if batch.prunes.contains(&e.key) {
                positions.skipped.entry(id).or_default().push(pos);
                continue;
            }
            let mut key = e.key.bytes().to_vec();
            if repeated {
                key.extend(pos.to_be_bytes());
            }
            let mut bytes = Vec::new();
            e.body.encode(&mut bytes);
            encoded.push((key, bytes));
            facts.group_hash = Some(extend_group_hash(
                facts.group_hash.as_ref(),
                std::slice::from_ref(e),
            ));
        }
        let adds: Vec<_> = encoded
            .iter()
            .map(|(k, v)| (k.as_slice(), v.as_slice()))
            .collect();
        let prunes: Vec<_> = batch
            .prunes
            .iter()
            .flat_map(|key| {
                write.indexes[&id]
                    .find(&key.bytes())
                    .map(|(k, _)| k.to_vec())
            })
            .collect();
        let prunes: Vec<_> = prunes.iter().map(Vec::as_slice).collect();
        let removed = write.apply(
            id,
            Changes {
                adds: &adds,
                prunes: &prunes,
                patches: &[],
            },
        )?;
        let encoded = updated_facts(
            facts,
            &removed.pruned,
            batch.entities,
            batch.prunes.len() as u64,
        );
        write.set_facts(id, encoded);
    }
    Ok(())
}

pub(crate) fn prune_version(
    write: &mut Write<'_>,
    id: u32,
    key: &ElementKey,
) -> Result<(), matstate::Error> {
    prune(write, id, &key.bytes(), 0)
}
pub(crate) fn prune_entity(
    write: &mut Write<'_>,
    id: u32,
    entity_id: u64,
) -> Result<(), matstate::Error> {
    prune(write, id, &entity_id.to_be_bytes(), 1)
}
fn prune(
    write: &mut Write<'_>,
    id: u32,
    prefix: &[u8],
    entities: u64,
) -> Result<(), matstate::Error> {
    let keys: Vec<_> = write.indexes[&id]
        .find(prefix)
        .map(|(k, _)| k.to_vec())
        .collect();
    let prunes: Vec<_> = keys.iter().map(Vec::as_slice).collect();
    let facts = series_facts(write.facts(id));
    let removed = write.apply(
        id,
        Changes {
            prunes: &prunes,
            ..Default::default()
        },
    )?;
    let versions: BTreeSet<_> = removed.pruned.iter().map(|r| &r.key[8..12]).collect();
    let encoded = updated_facts(facts, &removed.pruned, entities, versions.len() as u64);
    write.set_facts(id, encoded);
    Ok(())
}
fn updated_facts(
    mut facts: EntitySeriesFacts,
    removed: &[Record],
    entities: u64,
    versions: u64,
) -> Vec<u8> {
    if !removed.is_empty() {
        let pruned: Vec<_> = removed.iter().map(element).collect();
        let hash = reduce_group_hash(facts.group_hash.as_ref().unwrap(), &pruned);
        facts.group_hash = hash.0.iter().any(|&b| b != 0).then_some(hash);
    }
    facts.pruned.entities += entities;
    facts.pruned.versions += versions;
    let mut encoded = Vec::new();
    facts.encode(&mut encoded);
    encoded
}

pub(crate) fn extend_group_hash(
    hash: Option<&NonEmptyBytes>,
    elements: &[Element],
) -> NonEmptyBytes {
    let mut sum: [u8; 32] = match hash {
        Some(hash) => hash.0[..].try_into().expect("a group hash of 32 bytes"),
        None => [0; 32],
    };
    for element in elements {
        let mut carry = 0;
        for (byte, added) in sum.iter_mut().zip(element_hash(element)) {
            let total = u16::from(*byte) + u16::from(added) + carry;
            *byte = total as u8;
            carry = total >> 8;
        }
    }
    NonEmptyBytes(sum.to_vec())
}

pub(crate) fn reduce_group_hash(hash: &NonEmptyBytes, elements: &[Element]) -> NonEmptyBytes {
    let mut sum: [u8; 32] = hash.0[..].try_into().expect("a group hash of 32 bytes");
    for element in elements {
        let mut borrow = 0;
        for (byte, removed) in sum.iter_mut().zip(element_hash(element)) {
            let total = i16::from(*byte) - i16::from(removed) - borrow;
            *byte = total.rem_euclid(256) as u8;
            borrow = i16::from(total < 0);
        }
    }
    NonEmptyBytes(sum.to_vec())
}

fn element_hash(element: &Element) -> [u8; 32] {
    let value = element.body.value.as_ref();
    let value = value.map_or(&[][..], |value| &value.0);
    let mut hash = Sha256::new();
    hash.update(element.key.entity_id.to_le_bytes());
    hash.update(element.key.version.to_le_bytes());
    hash.update(Sha256::digest(&element.body.metadata.0));
    hash.update(Sha256::digest(value));
    hash.finalize().into()
}
