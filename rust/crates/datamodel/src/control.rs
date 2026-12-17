//! Detached control verification. A consumer supplies its signature verifier
//! and pins the founding statement digest independently of ordinary block replay.
use crate::{Record, entities::core::*};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

impl RootKey {
    pub fn initial_commitment(&self) -> [u8; 32] {
        Sha256::new()
            .chain_update(b"OpenDeploy/initial-root/v1")
            .chain_update(self.encoded())
            .finalize()
            .into()
    }
}

pub fn members(s: &ControlStatement) -> impl Iterator<Item = &ControlMember> {
    std::iter::once(&s.leader).chain(&s.standbys)
}

fn shape(s: &ControlStatement) -> Result<(), &'static str> {
    let mut keys = BTreeSet::new();
    let mut distinct = |key: &NonEmptyBytes| key.0.len() == 32 && keys.insert(key.clone());
    if !s.standbys.windows(2).all(|w| w[0].node_id < w[1].node_id)
        || s.standbys.iter().any(|m| m.node_id == s.leader.node_id)
        || members(s).any(|m| m.node_id == 0 || !distinct(&m.signing_public_key))
    {
        return Err("invalid primary membership");
    }
    let p = &s.policy;
    if !distinct(&p.root_signing_public_key)
        || !p.authorities.windows(2).all(|w| w[0].id < w[1].id)
        || p.authorities.iter().any(|a| {
            a.id.0 == 0 || !(a.promote || a.manage_standbys) || !distinct(&a.signing_public_key)
        })
    {
        return Err("invalid control policy");
    }
    if p.promotion_quorum.is_some() {
        return Err("worker voting is disabled");
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ControlVerification {
    #[default]
    Required,
    Warn,
    Disabled,
}

/// The caller pins the founding digest. No tenant log is needed for this check.
pub fn verify_record(
    tenant: &[u8; 32],
    previous: Option<&ControlStatement>,
    record: &ControlRecord,
    verify: impl Fn(&NonEmptyBytes, &[u8; 32], &NonEmptyBytes) -> bool,
) -> Result<(), &'static str> {
    verify_history(
        tenant,
        previous,
        record,
        ControlVerification::Required,
        verify,
    )
}

/// Only historical signatures are configurable. Always check the chain and membership.
pub fn verify_history(
    tenant: &[u8; 32],
    previous: Option<&ControlStatement>,
    record: &ControlRecord,
    mode: ControlVerification,
    verify: impl Fn(&NonEmptyBytes, &[u8; 32], &NonEmptyBytes) -> bool,
) -> Result<(), &'static str> {
    let s = &record.statement;
    shape(s)?;
    let hash = s.digest();
    let (policy, promotion, membership, policy_change) = match (&s.parent, previous) {
        (ControlStatementParent::ControlGenesis(_), None)
            if s.sequence.0 == 1 && &hash == tenant =>
        {
            (&s.policy, false, false, true)
        }
        (ControlStatementParent::ControlSuccessor(parent), Some(old))
            if old.sequence.0.checked_add(1) == Some(s.sequence.0)
                && parent.resume_from.epoch == old.sequence
                && parent.resume_from.block_seq.0 > 0
                && !matches!(&old.parent, ControlStatementParent::ControlSuccessor(p) if parent.resume_from.block_seq<=p.resume_from.block_seq)
                && parent.previous_hash == old.digest() =>
        {
            let existing: BTreeMap<_, _> = members(old).map(|m| (m.node_id, m)).collect();
            if existing.get(&s.leader.node_id) != Some(&&s.leader)
                || s.standbys
                    .iter()
                    .any(|m| existing.get(&m.node_id).is_some_and(|&prior| prior != m))
            {
                return Err("promotion requires an existing standby and stable member keys");
            }
            let changed = existing.len() != s.standbys.len() + 1
                || members(s).any(|m| !existing.contains_key(&m.node_id));
            (
                &old.policy,
                s.leader != old.leader,
                changed,
                s.policy != old.policy,
            )
        }
        _ => return Err("invalid control predecessor"),
    };
    if mode == ControlVerification::Disabled
        || (previous.is_none()
            && s.policy.write_trust == WriteTrust::TrustedPrimary
            && record.signatures.is_empty())
    {
        return Ok(());
    }
    let signatures = || {
        let mut seen = BTreeSet::new();
        let mut authorized = false;
        for sig in &record.signatures {
            let (id, key, allowed) = match &sig.signer {
                ControlSignatureSigner::ControlRootSigner(_) => {
                    (0, &policy.root_signing_public_key, true)
                }
                ControlSignatureSigner::ControlAuthoritySigner(a) => {
                    let auth = policy
                        .authorities
                        .iter()
                        .find(|x| x.id == a.authority_id)
                        .ok_or("unauthorised control signature")?;
                    (
                        a.authority_id.0,
                        &auth.signing_public_key,
                        !policy_change
                            && (!promotion || auth.promote)
                            && (!membership || auth.manage_standbys),
                    )
                }
                ControlSignatureSigner::NodeId(_) => return Err("unauthorised control signature"),
            };
            if !seen.insert(id) {
                return Err("unauthorised control signature");
            }
            if !verify(key, &hash, &sig.signature) {
                return Err("invalid control signature");
            }
            authorized |= allowed;
        }
        if !authorized {
            return Err("unauthorised control signature");
        }
        Ok(())
    };
    match signatures() {
        Err(error) if mode == ControlVerification::Warn => {
            eprintln!("warning: control epoch {}: {error}", s.sequence.0);
            Ok(())
        }
        result => result,
    }
}
