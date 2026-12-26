//! Secret release and custody acquisition. An attempt belongs to one
//! exchange. The durable record is established only on confirmation.
use crate::{
    ConnectionId, Host, NodeQuery, Reply, dispatch::Context, observability::Plan, vault::NodeKeys,
};
use blocklog::TenantId;
use datamodel::{
    control::{ControlState, EntitlementEntry, EntityVersion},
    custody::{Holder as Held, Scope},
    entities::core::*,
    protocols::*,
};
use engine::{Caller, Engine, Error, Result};
use std::{collections::BTreeMap, sync::Arc};

pub(super) fn node_keys(host: &impl Host, tenant: TenantId) -> Result<Arc<NodeKeys>> {
    host.vault(tenant)
        .and_then(|v| v.current())
        .ok_or(Error::Unavailable)
}

mod acquire;
pub mod leader;
mod local;
mod reconcile;
mod requests;
pub(super) use acquire::{Acquisitions, Session};
pub(crate) use acquire::{RETRY_CUSTODY, TransferReply};
pub use local::report_inventory;
pub(crate) use local::{Ask, LocalCustodian};
pub(crate) use reconcile::{Answer, Reconciler};
pub(crate) use requests::Purpose;
use requests::{Requests, TIMEOUT};

/// The control state after the last published block. The custodian of the
/// leader and the exchanges of a member run on a founded cluster.
fn verified(engine: &Engine) -> &control::Verified {
    engine.control().expect("a founded cluster")
}

fn sign(vault: &NodeKeys, digest: &[u8; 32]) -> [u8; 64] {
    let signature = vault.signer().sign(digest);
    signature.as_ref().try_into().expect("an Ed25519 signature")
}

/// The principal that a node states and the entitlement of that principal.
pub(crate) fn seat(engine: &Engine, node: u64) -> Result<Option<(u32, EntitlementEntry)>> {
    let principal = engine
        .latest::<Node>(node)?
        .and_then(|n| n.value)
        .and_then(|n| n.unredacted.principal_id);
    Ok(principal.and_then(|principal| {
        control::entitlement(&verified(engine).state, principal)
            .map(|entitlement| (principal, entitlement.clone()))
    }))
}

/// Removes the keys that this machine held by an entitlement and that no
/// decision lets its principal hold any more. The leader scope is held by
/// role.
pub(super) fn withdraw(engine: &Engine, vault: &NodeKeys) -> Result<()> {
    let state = &verified(engine).state;
    let own = control::principal_by_key(state, &vault.seed().principal_key());
    for key in engine.records::<CustodialKey>()? {
        let covered = key.scope() == Scope::Leader
            || own.is_some_and(|own| control::may_hold(state, own.id, &key.scope.kind));
        if !covered && let Some(point) = key.public_key() {
            vault.retire(point)?;
        }
    }
    Ok(())
}

pub(super) fn current(
    engine: &Engine,
    tenant: TenantId,
    scope: Scope,
    vault: &NodeKeys,
) -> Result<CustodyKeyContext> {
    Ok(CustodyKeyContext {
        cluster: tenant,
        suite: vault.suite,
        key: engine.current_key(scope)?,
    })
}

fn key(
    engine: &Engine,
    cluster: TenantId,
    key_id: u64,
    vault: &NodeKeys,
) -> Result<CustodyKeyContext> {
    let key = engine
        .latest::<CustodialKey>(key_id)?
        .and_then(|k| k.value)
        .ok_or(Error::Unavailable)?;
    Ok(CustodyKeyContext {
        cluster,
        suite: vault.suite,
        key,
    })
}

struct Holder {
    source: CustodySource,
    public: [u8; 32],
    pair: Option<CustodianPair>,
    leader: Option<Arc<custody::Share>>,
}

impl Holder {
    fn load(
        engine: &Engine,
        vault: &NodeKeys,
        node: u64,
        key: &CustodyKeyContext,
        report: Option<&KeyMaterialStatus>,
    ) -> Result<Option<Self>> {
        // The leader holds the leader scope with its standbys. A standby
        // does not answer a release.
        let held = match key.key.scope() {
            Scope::Leader => (node == engine.leader()).then_some(Held::LeaderAndStandbys),
            _ => seat(engine, node)?
                .filter(|(_, e)| control::covers(&e.value.selectors, &key.key.scope.kind))
                .map(|(_, e)| Held::Entitlement(e.value.id)),
        };
        let Some(held) = held else {
            return Ok(None);
        };
        Ok(match key.suite {
            CustodySuite::Standard => {
                if report.is_some_and(|r| r.private_keys.binary_search(&key.key.id).is_err()) {
                    return Ok(None);
                }
                let holder = match held {
                    Held::Entitlement(id) => CustodySourceHolder::CustodyEntitlementId(id),
                    Held::LeaderAndStandbys => {
                        CustodySourceHolder::LeaderAndStandbys(LeaderAndStandbys {})
                    }
                };
                Some(Self {
                    source: CustodySource { holder },
                    public: key.key.public_key().ok_or(Error::Unavailable)?,
                    pair: None,
                    leader: None,
                })
            }
            CustodySuite::Tdh2a => {
                let Some(pair) = engine.custody_pair(key.key.id, held)? else {
                    return Ok(None);
                };
                if report.is_some_and(|r| r.custodian_shares.binary_search(&pair.id).is_err()) {
                    return Ok(None);
                }
                let Some(leader) = vault.share(pair.leader_point) else {
                    return Ok(None);
                };
                Some(Self {
                    source: CustodySource {
                        holder: CustodySourceHolder::CustodianPairId(pair.id),
                    },
                    public: pair.custodian_point,
                    pair: Some(pair),
                    leader: Some(leader),
                })
            }
        })
    }
    fn local(
        engine: &Engine,
        vault: &NodeKeys,
        key: &CustodyKeyContext,
    ) -> Result<Option<(Self, Arc<custody::Share>)>> {
        Ok(Self::load(engine, vault, engine.leader(), key, None)?
            .and_then(|h| vault.share(h.public).map(|share| (h, share))))
    }
    fn remote(
        engine: &Engine,
        vault: &NodeKeys,
        node: u64,
        key: &CustodyKeyContext,
    ) -> Result<Option<Self>> {
        let Some(n) = engine.latest::<Node>(node)?.and_then(|n| n.value) else {
            return Ok(None);
        };
        let Some(report) = &n.redacted.reported.key_material else {
            return Ok(None);
        };
        if !matches!(
            n.unredacted.status,
            NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
        ) {
            return Ok(None);
        }
        Self::load(engine, vault, node, key, Some(report))
    }
    /// The contribution of the leader share, by the principal of the leader.
    fn contribute(
        &self,
        state: &ControlState,
        vault: &NodeKeys,
        request: &ReleaseRequest,
        parts: &CustodialWriteParts,
    ) -> Result<Option<ReleaseContribution>> {
        let author = control::leader(state).id;
        self.leader
            .as_ref()
            .map(|share| {
                let sign = |digest: &[u8; 32]| sign(vault, digest);
                share
                    .contribute(ShareRole::Leader, self.source, author, request, parts, sign)
                    .ok_or(Error::Request("invalid release request"))
            })
            .transpose()
    }
}

fn load_parts(
    engine: &Engine,
    vault: &NodeKeys,
    sealed: &CustodialSealed,
    request: &ReleaseRequest,
) -> Result<CustodialWriteParts> {
    let ctx = &request.context;
    let key = key(engine, ctx.cluster, sealed.key_id, vault)?;
    vault
        .unwrap_key(ctx.reference.secret_id, key, sealed)
        .ok_or(Error::Unavailable)
}
/// The leader answers with the shares of its own custodian. Its principal
/// is the author of both contributions.
fn bootstrap(
    state: &ControlState,
    vault: &NodeKeys,
    (local, share): (Holder, Arc<custody::Share>),
    parts: CustodialWriteParts,
    request: &ReleaseRequest,
) -> Result<CustodialRelease> {
    let leader = local.contribute(state, vault, request, &parts)?;
    let author = control::leader(state).id;
    let sign = |digest: &[u8; 32]| sign(vault, digest);
    let custodian = share
        .contribute(
            ShareRole::Custodian,
            local.source,
            author,
            request,
            &parts,
            sign,
        )
        .ok_or(Error::Request("invalid release request"))?;
    Ok(CustodialRelease {
        parts,
        leader,
        custodian,
    })
}

impl Acquisitions {
    pub(super) fn input(
        &self,
        engine: &Engine,
        vault: &NodeKeys,
        sealed: &CustodialSealed,
        request: &ReleaseRequest,
    ) -> Result<InputReleaseReleased> {
        let parts = load_parts(engine, vault, sealed, request)?;
        // No workload receives a credential of the cluster itself.
        if parts.custody.key.scope() == Scope::Leader {
            return Err(Error::Denied);
        }
        let state = &verified(engine).state;
        let node = request.context.requester_id;
        if node != engine.leader()
            && let Some(h) = Holder::remote(engine, vault, node, &parts.custody)?
        {
            let leader = h.contribute(state, vault, request, &parts)?;
            return Ok(InputReleaseReleased::LocalInput(Box::new(LocalInput {
                parts,
                leader,
                source: h.source,
            })));
        }
        let local = Holder::local(engine, vault, &parts.custody)?.ok_or(Error::Unavailable)?;
        Ok(InputReleaseReleased::CustodialRelease(Box::new(bootstrap(
            state, vault, local, parts, request,
        )?)))
    }
    /// Re-enter the engine after the reverse exchange. Recheck the session,
    /// pin, member and pair before producing the contribution of the leader.
    pub(super) fn reveal(
        &self,
        batch: &Context<'_, impl Host>,
        engine: &Engine,
        members: &BTreeMap<u64, ConnectionId>,
        caller: Caller,
        request: ReleaseRequest,
        reply: Option<(u64, ReleaseContribution)>,
    ) -> Result<Reply> {
        let Context { tenant, now, host } = *batch;
        engine.check_release(caller, now, &request)?;
        let ctx = &request.context;
        let sealed = engine.reveal_secret(caller, now, ctx.reference.clone())?;
        let vault = node_keys(host, tenant)?;
        let parts = load_parts(engine, &vault, &sealed, &request)?;
        let state = &verified(engine).state;
        let release = if let Some((node, custodian)) = reply {
            let h = Holder::remote(engine, &vault, node, &parts.custody)?.ok_or(Error::Denied)?;
            let signed = |key: &CustodyKeyContext, c: &ReleaseContribution, digest: &[u8; 32]| {
                auth::custodian::signed_contribution(state, key, c, digest, h.pair.as_ref())
            };
            if !members.contains_key(&node)
                || h.public != custodian.verification
                || !custody::valid_contribution(
                    &custodian,
                    &request,
                    &parts.custody,
                    h.source,
                    ShareRole::Custodian,
                    signed,
                )
            {
                return Err(Error::Denied);
            }
            let leader = h.contribute(state, &vault, &request, &parts)?;
            CustodialRelease {
                parts,
                leader,
                custodian,
            }
        } else if let Some(local) = Holder::local(engine, &vault, &parts.custody)? {
            bootstrap(state, &vault, local, parts, &request)?
        } else {
            for &node in members.keys().rev() {
                if node == engine.leader() {
                    continue;
                }
                if let Some(h) = Holder::remote(engine, &vault, node, &parts.custody)? {
                    let query = NodeQuery::Contribute(Box::new(ContributionRequest {
                        request,
                        source: h.source,
                        parts,
                    }));
                    return Ok(Reply::Plan(Box::new(Plan {
                        nodes: vec![node],
                        query,
                        completion: crate::observability::Completion::Direct,
                    })));
                }
            }
            return Err(Error::Unavailable);
        };
        Ok(Reply::Secret(ReleasedValue { content: release }))
    }
}
