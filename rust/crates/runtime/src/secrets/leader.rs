//! The leader scope. The leader mints its key alone, seals the credentials
//! of the cluster to it and opens them itself, with no release.
use super::*;
use datamodel::custody::{Holder, Scope};

/// The leader's own values carry no proposal to bind to.
const ORIGIN: [u8; 32] = [0; 32];

/// Establish a reserved epoch of the leader scope. The halves are in the
/// local store before the public record names them. `control` is the
/// position that governs the block of the write: in the founding block the
/// engine has not published it yet.
pub fn mint(
    engine: &mut Engine,
    tenant: TenantId,
    vault: &NodeKeys,
    control: &control::Verified,
    pending: CustodialKey,
    now: i64,
) -> Result<CustodyKeyContext> {
    let node = engine.leader();
    // A write authored after the time of its block is refused, and the
    // founding block is open before this call.
    let now = engine.pending_time().unwrap_or(now);
    let custody = CustodyKeyContext {
        cluster: tenant,
        suite: vault.suite,
        key: pending,
    };
    let mint = auth::custodian::LeaderMint::new(custody, control, node, now, &vault.signer())
        .ok_or(Error::Unavailable)?;
    for share in mint.shares {
        vault.keep(share)?;
    }
    engine.acquire_custody(
        now,
        node,
        Holder::LeaderAndStandbys,
        mint.key.key.clone(),
        Some((mint.recovery, mint.write)),
        mint.pair,
    )?;
    Ok(mint.key)
}

/// The reserved epoch of the leader scope that no one has minted yet.
pub(super) fn pending(engine: &Engine) -> Result<Option<CustodialKey>> {
    Ok(engine
        .records::<CustodialKey>()?
        .into_iter()
        .find(|key| key.scope() == Scope::Leader && key.public_key().is_none()))
}

/// Seal a value the leader made itself to a key of the leader scope.
pub fn seal_with(
    vault: &NodeKeys,
    guard: PositiveU32,
    key: CustodyKeyContext,
    id: u64,
    value: &[u8],
) -> Result<CustodialSealed> {
    let parts = custody::encrypt(key, ORIGIN, value).ok_or(Error::Unavailable)?;
    vault.protect(id, guard, &parts).ok_or(Error::Unavailable)
}

/// Open a secret of the leader scope with the halves in the local store.
pub fn open(
    engine: &Engine,
    tenant: TenantId,
    host: &impl Host,
    id: u64,
    sealed: &CustodialSealed,
) -> Result<Vec<u8>> {
    let vault = node_keys(host, tenant)?;
    let key = key(engine, tenant, sealed.key_id, &vault)?;
    let pair = engine.custody_pair(key.key.id, Holder::LeaderAndStandbys)?;
    open_with(&vault, key, pair.as_ref(), id, sealed)
}

/// Open with a vault that is not the running one. Under TDH2a the pair
/// names the two halves.
pub fn open_with(
    vault: &NodeKeys,
    key: CustodyKeyContext,
    pair: Option<&CustodianPair>,
    id: u64,
    sealed: &CustodialSealed,
) -> Result<Vec<u8>> {
    if key.key.scope() != Scope::Leader {
        return Err(Error::Denied);
    }
    let (holder, leader) = match vault.suite {
        CustodySuite::Standard => (key.key.public_key().ok_or(Error::Unavailable)?, None),
        CustodySuite::Tdh2a => {
            let pair = pair
                .filter(|p| p.key_id == key.key.id && p.holder() == Holder::LeaderAndStandbys)
                .ok_or(Error::Unavailable)?;
            (pair.custodian_point, Some(pair.leader_point))
        }
    };
    let holder = vault.share(holder).ok_or(Error::Unavailable)?;
    let leader = leader
        .map(|point| vault.share(point).ok_or(Error::Unavailable))
        .transpose()?;
    let parts = vault
        .unwrap_key(id, key, sealed)
        .ok_or(Error::Unavailable)?;
    let mut value = holder
        .open(leader.as_deref(), &parts)
        .ok_or(Error::Unavailable)?;
    Ok(std::mem::take(&mut value))
}
