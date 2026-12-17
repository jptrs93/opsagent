//! The public values the Go primary prepared for the new chain: the founding
//! statement it fixed and the signing key each node stated.
use crate::{Result, convert::Founding, source::Source};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use datamodel::entities::core::{
    ControlGenesis, ControlMember, ControlPolicy, ControlRecord, ControlStatement,
    ControlStatementParent, NonEmptyBytes, PositiveU64, RecoveryScheme, RootKey, SmkRecovery,
    WrapKey, WriteTrust,
};
use std::path::Path;

/// The record that founds the chain: the primary node leads, alone, under
/// the trusted-primary policy.
pub(crate) fn genesis(founding: &Founding, leader: u64) -> Result<ControlRecord> {
    let key = *founding
        .node_signing_public_keys
        .get(&leader)
        .ok_or_else(|| format!("the primary node {leader} has no signing key"))?;
    if key == founding.root_signing_public_key {
        return Err("the root key and the primary node share a signing key".into());
    }
    Ok(ControlRecord {
        id: 1,
        statement: ControlStatement {
            sequence: PositiveU64(1),
            parent: ControlStatementParent::ControlGenesis(ControlGenesis {
                nonce: founding.nonce,
                root_commitment: founding.root_commitment,
            }),
            leader: ControlMember {
                node_id: leader,
                signing_public_key: NonEmptyBytes(key.to_vec()),
            },
            standbys: vec![],
            policy: ControlPolicy {
                root_signing_public_key: NonEmptyBytes(founding.root_signing_public_key.to_vec()),
                authorities: vec![],
                promotion_quorum: None,
                write_trust: WriteTrust::TrustedPrimary,
            },
        },
        signatures: vec![],
    })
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

fn root_key(record: &serde_json::Value) -> Result<RootKey> {
    let root = &record["root"];
    Ok(RootKey {
        id: root["id"]
            .as_u64()
            .ok_or("the founding record states no root key")?,
        kdf_salt: NonEmptyBytes(bytes(&root["kdf_salt"], "salt")?),
        recovery_public_key: WrapKey {
            scheme: RecoveryScheme::HpkeX25519,
            public_key: NonEmptyBytes(bytes(&root["recovery_public_key"], "recovery key")?),
        },
        smk_recovery: SmkRecovery::Symmetric,
        revoked_at: None,
        signing_public_key: key(&root["signing_public_key"], "root signing key")?,
    })
}

/// Reads the root key the store at `source` prepared for the new chain.
pub fn root(source: &Path) -> Result<RootKey> {
    root_key(&record(&Source::open(source)?)?)
}

/// Reads the founding values of the store at `source`. The record holds
/// sealed keys beside them, which this does not read.
pub fn prepared(source: &Path) -> Result<Founding> {
    let source = Source::open(source)?;
    let record = record(&source)?;
    let root = root_key(&record)?;
    let leader = record["leader_node_id"]
        .as_u64()
        .ok_or("the founding record states no leader")?;
    let mut founding = Founding {
        nonce: key(&record["nonce"], "nonce")?,
        root_commitment: root.initial_commitment(),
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
    if genesis(&founding, leader)?.statement.digest() != key(&record["tenant_id"], "tenant")? {
        return Err("the founding record states another tenant than its statement gives".into());
    }
    Ok(founding)
}
