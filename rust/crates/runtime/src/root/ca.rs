//! The private keys stay on the leader. It keeps one candidate while the
//! signers collect signatures on the decision that sets its fingerprint.
use super::{ControlInput, Engine, Error, Host, Reply, Result, TenantId, p};
use crate::{pki, secrets::node_keys};
use datamodel::{control::ControlMutationBody, entities::core::Node};
use engine::{cluster::Slot, law};
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug)]
pub struct Candidate {
    pub(super) material: pki::Material,
    pub(super) control_head: [u8; 32],
    pub(super) started: Instant,
}

impl Candidate {
    fn pending(&self, control_head: &[u8; 32]) -> bool {
        self.control_head == *control_head && self.started.elapsed() < LIFETIME
    }

    fn fingerprint(&self) -> Result<[u8; 32]> {
        pki::fingerprint(&self.material.ca.certificate).ok_or(Error::Unavailable)
    }
}

pub(super) fn offer(
    ca: &mut Option<Candidate>,
    engine: &Engine,
    host: &impl Host,
    tenant: TenantId,
    now: i64,
    request: p::ClusterCaRequest,
) -> Result<Reply> {
    let control = engine.control().ok_or(Error::Denied)?;
    if request.control_head != control.control_head {
        return Err(Error::Stale);
    }
    let digest = request.digest(&tenant);
    super::signed_by_root(
        &control.state,
        request.signer_id,
        &digest,
        &request.signature,
    )?;
    let leader = node_keys(host, tenant)?;
    if leader.seed().principal_key() != ::control::leader(&control.state).signing_key {
        return Err(Error::Unavailable);
    }
    let candidate = match ca {
        Some(candidate) if candidate.pending(&control.control_head) => candidate,
        _ => {
            let node = engine
                .latest::<Node>(engine.leader_node())?
                .and_then(|row| row.value)
                .ok_or(Error::Unavailable)?;
            let material =
                pki::Material::generate(&node.unredacted.reported.tls_key_fingerprint, now)
                    .ok_or(Error::Unavailable)?;
            ca.insert(Candidate {
                material,
                control_head: control.control_head,
                started: Instant::now(),
            })
        }
    };
    let mut offer = p::ClusterCaOffer {
        fingerprint: candidate.fingerprint()?,
        signature: [0; 64],
    };
    offer.signature = leader
        .signer()
        .sign(&offer.digest(&digest))
        .as_ref()
        .try_into()
        .unwrap();
    Ok(Reply::CaStarted(Box::new(offer)))
}

pub(super) fn commit(
    ca: &mut Option<Candidate>,
    engine: &mut Engine,
    host: &impl Host,
    tenant: TenantId,
    now: i64,
    submission: p::ControlSubmission,
) -> Result<Reply> {
    let control = engine.control().ok_or(Error::Denied)?;
    let candidate = ca
        .as_ref()
        .filter(|c| c.pending(&control.control_head))
        .ok_or(Error::Stale)?;
    let material = &candidate.material;
    if !material.valid(now) {
        return Err(Error::Unavailable);
    }
    let mutations = &submission.write.changes.mutations;
    let decided = mutations.iter().rev().find_map(|m| match &m.body {
        Some(ControlMutationBody::ClusterIdentity(identity)) => {
            Some(identity.cluster_ca_fingerprint)
        }
        _ => None,
    });
    if decided != Some(candidate.fingerprint()?) {
        return Err(Error::Law(&law::CONTROL_EFFECTS_CLUSTER_CA));
    }
    let vault = node_keys(host, tenant)?;
    let key = crate::secrets::current(engine, tenant, datamodel::custody::Scope::Leader, &vault)?;
    let guard = engine.guard_key()?.version;
    let mut seal = |slot: Slot, id: u64| {
        crate::secrets::leader::seal_with(
            &vault,
            guard,
            key.clone(),
            id,
            match slot {
                Slot::CaCert => &material.ca.certificate,
                Slot::CaKey => &material.ca.key.0,
                Slot::PrimaryCert => &material.primary_certificate,
                Slot::PrimaryKey => &material.primary_key.0,
                Slot::WorkloadCaCert | Slot::WorkloadCaKey => return Err(Error::Denied),
            },
        )
    };
    let input = ControlInput {
        nodes: submission.nodes,
        leader: None,
        seal: Some(&mut seal),
    };
    engine.apply_control(now, submission.control_seq.0, submission.write, input)?;
    *ca = None;
    Ok(Reply::Done)
}
