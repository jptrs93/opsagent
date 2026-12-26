//! The public values the Go primary prepared for the new chain: the founding
//! statement it fixed and the signing key each node stated.
use crate::{Result, convert::Founding, legacy::NOT_WRITTEN, source::Source};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use datamodel::entities::core::ControlWrite;
use std::path::Path;

/// The decision that founds the chain: the primary node leads, alone, under
/// the trusted-leader policy. The conversion does not write it yet.
pub(crate) fn genesis(founding: &Founding, leader: u64) -> Result<ControlWrite> {
    let key = *founding
        .node_signing_public_keys
        .get(&leader)
        .ok_or_else(|| format!("the primary node {leader} has no signing key"))?;
    if key == founding.root_signing_public_key {
        return Err("the root key and the primary node share a signing key".into());
    }
    Err(NOT_WRITTEN.into())
}

fn bytes(value: &serde_json::Value, what: &str) -> Result<Vec<u8>> {
    value
        .as_str()
        .and_then(|v| STANDARD.decode(v).ok())
        .ok_or_else(|| format!("the founding record states no {what}").into())
}

fn key(value: &serde_json::Value, what: &str) -> Result<[u8; 32]> {
    bytes(value, what)?
        .try_into()
        .map_err(|_| format!("the founding record states an invalid {what}").into())
}

fn record(source: &Source) -> Result<serde_json::Value> {
    let record = source
        .founding_record()?
        .ok_or("the Go primary has not prepared the migration: it holds no founding statement")?;
    Ok(serde_json::from_slice(&record)?)
}

/// Reads the founding values of the store at `source`. The record holds
/// sealed keys beside them, which this does not read.
pub fn prepared(source: &Path) -> Result<Founding> {
    let source = Source::open(source)?;
    let record = record(&source)?;
    let leader = record["leader_node_id"]
        .as_u64()
        .ok_or("the founding record states no leader")?;
    let mut founding = Founding {
        nonce: key(&record["nonce"], "nonce")?,
        root_signing_public_key: key(&record["root_signing_public_key"], "root signing key")?,
        node_signing_public_keys: source.node_keys()?,
    };
    founding.node_signing_public_keys.insert(
        leader,
        key(&record["leader_signing_public_key"], "leader signing key")?,
    );
    if leader != source.primary_node()? {
        return Err("the founding record names a leader that is not the primary node".into());
    }
    // The recovery slots of the record are bound to the tenant it states.
    let genesis = genesis(&founding, leader)?;
    if control::genesis(&genesis.changes, &[])?.cluster_id != key(&record["tenant_id"], "tenant")? {
        return Err("the founding record states another tenant than its decision gives".into());
    }
    Ok(founding)
}
