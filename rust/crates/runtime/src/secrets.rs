//! Secret release and custody acquisition. An attempt belongs to one
//! exchange. The durable record is established only on confirmation.
use crate::{
    ConnectionId, Host, NodeQuery, Reply, dispatch::Context, observability::Plan, vault::Master,
};
use blocklog::TenantId;
use datamodel::{Record, entities::core::*, protocols::*};
use engine::{Caller, Engine, Error, Result};
use std::{collections::BTreeMap, sync::Arc};

pub(super) fn master(host: &impl Host, tenant: TenantId) -> Result<Arc<Master>> {
    host.vault(tenant)
        .and_then(|v| v.current())
        .ok_or(Error::Unavailable)
}

mod acquire;
mod local;
pub(crate) use acquire::TransferReply;
pub(super) use acquire::{Acquisitions, Session};
pub(super) use local::LocalCustodian;

pub(super) fn current(
    engine: &Engine,
    tenant: TenantId,
    space: Option<SpaceNumber>,
    vault: &Master,
) -> Result<CustodyKeyContext> {
    Ok(CustodyKeyContext {
        cluster: tenant,
        suite: vault.suite,
        key: engine.current_key(space)?,
    })
}

fn key(
    engine: &Engine,
    cluster: TenantId,
    key_id: u64,
    vault: &Master,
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

pub(super) fn context(
    engine: &Engine,
    cluster: TenantId,
    now: i64,
    caller: Caller,
    reference: SecretRef,
    secret: &SecretSealed,
) -> Result<ReleaseContext> {
    let (requester, requester_id) = match caller {
        Caller::UserSession(id) => (Requester::UserSession, id),
        Caller::AgentSession(id) => (Requester::AgentSession, id),
        Caller::InstanceSession(id) => (Requester::InstanceSession, id),
        Caller::Node(id) => (Requester::Node, id),
        _ => return Err(Error::Denied),
    };
    let purpose = match (requester, secret) {
        (Requester::Node, SecretSealed::PrimarySealed(_)) => return Err(Error::Denied),
        (Requester::Node, SecretSealed::CustodialSealed(c)) => {
            let k = engine
                .latest::<CustodialKey>(c.key_id)?
                .and_then(|r| r.value)
                .ok_or(Error::Unavailable)?;
            if k.space_id.is_some() {
                ReleasePurpose::RuntimeInput
            } else {
                ReleasePurpose::IngressCertificate
            }
        }
        _ => ReleasePurpose::SessionReveal,
    };
    let content_hash = match secret {
        SecretSealed::CustodialSealed(c) => {
            custody::content_hash(c.key_id, &c.encrypted_value.0, c.wrap_hash)
        }
        SecretSealed::PrimarySealed(s) => custody::primary_hash(&s.encoded()),
    };
    Ok(ReleaseContext {
        cluster,
        custodial: matches!(secret, SecretSealed::CustodialSealed(_)),
        issued_at: now,
        requester,
        requester_id,
        reference,
        content_hash,
        expires_at: now + 30_000,
        observed_core_head: engine.head().unwrap().seal.core.hash,
        purpose,
    })
}

fn assigned(engine: &Engine, node: u64, key: &CustodyKeyContext) -> Result<CustodyAssignment> {
    engine.require_member(node)?;
    engine
        .assignment(node)?
        .filter(|a| a.covers(key.key.space_id))
        .ok_or(Error::Denied)
}

struct Holder {
    source: CustodySource,
    public: [u8; 32],
    primary: Option<Arc<custody::Share>>,
}

impl Holder {
    fn load(
        engine: &Engine,
        vault: &Master,
        node: u64,
        key: &CustodyKeyContext,
        report: Option<&KeyMaterialStatus>,
    ) -> Result<Option<Self>> {
        let Some(a) = engine
            .assignment(node)?
            .filter(|a| a.covers(key.key.space_id))
        else {
            return Ok(None);
        };
        Ok(match key.suite {
            CustodySuite::Standard => {
                if report.is_some_and(|r| r.private_keys.binary_search(&key.key.id).is_err()) {
                    return Ok(None);
                }
                Some(Self {
                    source: CustodySource::CustodyAssignmentId(a.id),
                    public: key.key.public_key().ok_or(Error::Unavailable)?,
                    primary: None,
                })
            }
            CustodySuite::Tdh2a => {
                let Some(pair) = engine.custody_pair(key.key.id, a.id)? else {
                    return Ok(None);
                };
                if report.is_some_and(|r| r.custodian_shares.binary_search(&pair.id).is_err()) {
                    return Ok(None);
                }
                let Some(p) = vault.share(pair.primary_point) else {
                    return Ok(None);
                };
                Some(Self {
                    source: CustodySource::CustodianPairId(pair.id),
                    public: pair.custodian_point,
                    primary: Some(p),
                })
            }
        })
    }
    fn local(engine: &Engine, vault: &Master, key: &CustodyKeyContext) -> Result<Self> {
        Self::load(engine, vault, engine.leader(), key, None)?.ok_or(Error::Unavailable)
    }
    fn remote(
        engine: &Engine,
        vault: &Master,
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
    fn contribute(
        &self,
        request: &ReleaseRequest,
        parts: &CustodialWriteParts,
    ) -> Result<Option<EncryptedContribution>> {
        self.primary
            .as_ref()
            .map(|p| {
                p.contribute(ShareRole::Primary, self.source, request, parts)
                    .ok_or(Error::Request("invalid release request"))
            })
            .transpose()
    }
}

fn load_parts(
    engine: &Engine,
    vault: &Master,
    sealed: &CustodialSealed,
    request: &ReleaseRequest,
) -> Result<CustodialWriteParts> {
    let ctx = &request.context;
    let key = key(engine, ctx.cluster, sealed.key_id, vault)?;
    vault
        .unwrap_key(ctx.reference.secret_id, key, sealed)
        .ok_or(Error::Unavailable)
}
fn bootstrap(
    engine: &Engine,
    vault: &Master,
    parts: CustodialWriteParts,
    request: &ReleaseRequest,
) -> Result<CustodialRelease> {
    let local = Holder::local(engine, vault, &parts.custody)?;
    let primary = local.contribute(request, &parts)?;
    let custodian = vault
        .share(local.public)
        .ok_or(Error::Unavailable)?
        .contribute(ShareRole::Custodian, local.source, request, &parts)
        .ok_or(Error::Request("invalid release request"))?;
    Ok(CustodialRelease {
        parts,
        primary,
        custodian,
    })
}

impl Acquisitions {
    pub(super) fn input(
        &self,
        engine: &Engine,
        vault: &Master,
        sealed: &SecretSealed,
        request: &ReleaseRequest,
    ) -> Result<InputReleaseReleased> {
        let SecretSealed::CustodialSealed(c) = sealed else {
            return Err(Error::Denied);
        };
        let parts = load_parts(engine, vault, c, request)?;
        let node = request.context.requester_id;
        if node != engine.leader()
            && let Some(h) = Holder::remote(engine, vault, node, &parts.custody)?
        {
            let primary = h.contribute(request, &parts)?;
            return Ok(InputReleaseReleased::LocalInput(Box::new(LocalInput {
                parts,
                primary,
                source: h.source,
            })));
        }
        Ok(InputReleaseReleased::CustodialRelease(Box::new(bootstrap(
            engine, vault, parts, request,
        )?)))
    }
    /// Re-enter the engine after the reverse exchange. Recheck the session,
    /// pin, member and pair before producing the primary contribution.
    pub(super) fn reveal(
        &self,
        batch: &Context<'_, impl Host>,
        engine: &Engine,
        members: &BTreeMap<u64, ConnectionId>,
        caller: Caller,
        request: ReleaseRequest,
        reply: Option<(u64, EncryptedContribution)>,
    ) -> Result<Reply> {
        let Context { tenant, now, host } = *batch;
        let ctx = &request.context;
        let sealed = engine.reveal_secret(caller, now, ctx.reference.clone())?;
        let current = context(engine, tenant, now, caller, ctx.reference.clone(), &sealed)?;
        if ctx.expires_at <= now
            || ctx.expires_at > current.expires_at
            || ctx.issued_at.checked_add(30_000) != Some(ctx.expires_at)
            || ctx.custodial != current.custodial
            || ctx.cluster != current.cluster
            || ctx.requester != current.requester
            || ctx.requester_id != current.requester_id
            || ctx.purpose != current.purpose
            || ctx.content_hash != current.content_hash
        {
            return Err(Error::Denied);
        }
        let SecretSealed::CustodialSealed(c) = &sealed else {
            return Ok(Reply::Secret(ReleasedValue {
                content: ReleasedValueContent::PrimaryValue(PrimaryValue {
                    data: host.unseal(tenant, ctx.reference.secret_id, &sealed)?,
                }),
            }));
        };
        let vault = master(host, tenant)?;
        let parts = load_parts(engine, &vault, c, &request)?;
        let release = if let Some((node, custodian)) = reply {
            let h = Holder::remote(engine, &vault, node, &parts.custody)?.ok_or(Error::Denied)?;
            if !members.contains_key(&node)
                || h.source != custodian.source
                || h.public != custodian.verification
                || custodian.role != ShareRole::Custodian
                || custodian.request_hash != custody::request_digest(&request)
            {
                return Err(Error::Denied);
            }
            let primary = h.contribute(&request, &parts)?;
            CustodialRelease {
                parts,
                primary,
                custodian,
            }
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
            bootstrap(engine, &vault, parts, &request)?
        };
        Ok(Reply::Secret(ReleasedValue {
            content: ReleasedValueContent::CustodialRelease(Box::new(release)),
        }))
    }
}
