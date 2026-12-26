//! Application owners handle X.509. The engine owns invitation use and
//! current membership. Only the enrollment create writes.
use crate::{
    Credential, Host, Identity, Reply, Request,
    decisions::Decisions,
    pki,
    services::{Step, Task},
};
use blocklog::TenantId;
use datamodel::{
    custody::Scope,
    operation_id::{INTERNAL, client, cluster},
    wire::{CheckpointPin, ControlSequence},
};
use engine::Rule;
use engine::{
    Caller, Change, Engine, EntityView, Error, Operation, Result,
    cluster::{EnrollmentState, Slot},
};
use std::sync::Arc;

pub const PROTOCOL_VERSION: u32 = datamodel::CLUSTER_PROTOCOL_VERSION;

#[derive(Debug)]
pub struct Enrollment {
    pub write: Operation,
    pub certificate_request: Vec<u8>,
    pub cluster_protocol_version: u32,
}

#[derive(Debug)]
pub struct CertificateRequest {
    pub certificate_request: Vec<u8>,
    pub cluster_protocol_version: u32,
    pub software_version: String,
    pub checkpoint: Option<CheckpointPin>,
}

#[derive(Debug)]
pub enum Status {
    Unknown,
    Pending,
    Rejected,
    Accepted {
        node_id: u64,
        node_name: String,
        certificate: pki::Certificate,
        control: ControlSequence,
    },
}

/// Provision off the running threads. The caller commits through the normal
/// log owner. Loading an existing tenant never generates replacement keys.
///
/// The engine reads the committed state, and this runs inside block 1. The
/// caller passes what the founding decision staged: the control position
/// and the TLS key of the node of the leader.
pub fn bootstrap(
    engine: &mut Engine,
    tenant: TenantId,
    host: &impl Host,
    control: &control::Verified,
    tls_key_fingerprint: &[u8; 32],
    ca: pki::Authority,
) -> Result<()> {
    let now = host.now();
    let material =
        pki::Material::with_ca(ca, tls_key_fingerprint, now).ok_or(Error::Unavailable)?;
    let workload =
        pki::Authority::generate("opendeploy-workload-ca", now).ok_or(Error::Unavailable)?;
    let vault = crate::secrets::node_keys(host, tenant)?;
    let pending = engine.bootstrap_cluster(now)?;
    let key = crate::secrets::leader::mint(engine, tenant, &vault, control, pending, now)?;
    engine.seal_cluster(now, |slot, id| {
        let value = match slot {
            Slot::CaCert => &material.ca.certificate,
            Slot::CaKey => &material.ca.key.0,
            Slot::PrimaryCert => &material.primary_certificate,
            Slot::WorkloadCaCert => &workload.certificate,
            Slot::WorkloadCaKey => &workload.key.0,
            Slot::PrimaryKey => &material.primary_key.0,
        };
        crate::secrets::leader::seal_with(
            &vault,
            engine::custody::FIRST_GUARD_VERSION,
            key.clone(),
            id,
            value,
        )
    })
}

fn open(engine: &Engine, tenant: TenantId, host: &impl Host, slot: Slot) -> Result<Vec<u8>> {
    let (id, sealed) = engine.cluster_secret(slot)?;
    crate::secrets::leader::open(engine, tenant, host, id, &sealed)
}

fn authority(engine: &Engine, tenant: TenantId, host: &impl Host) -> Result<pki::Authority> {
    Ok(pki::Authority {
        certificate: open(engine, tenant, host, Slot::CaCert)?,
        key: Credential(open(engine, tenant, host, Slot::CaKey)?),
    })
}

/// Trusted, offline renewal. Works after server certificate expiry, provided
/// the original CA is valid. Commit before loading the replacement.
pub fn renew_primary(engine: &mut Engine, tenant: TenantId, host: &impl Host) -> Result<()> {
    let ca = authority(engine, tenant, host)?;
    let key = Credential(open(engine, tenant, host, Slot::PrimaryKey)?);
    let now = host.now();
    let vault = crate::secrets::node_keys(host, tenant)?;
    let scope = crate::secrets::current(engine, tenant, Scope::Leader, &vault)?;
    let guard = engine.guard_key()?.version;
    engine.renew_primary_certificate(now, |id, primary| {
        let cert = ca
            .issue_primary(primary, &key, now)
            .ok_or(Error::Unavailable)?;
        crate::secrets::leader::seal_with(&vault, guard, scope.clone(), id, &cert)
    })
}

/// Trusted host startup, after log catch-up and vault unlock.
pub fn load(engine: &Engine, tenant: TenantId, host: &impl Host) -> Result<pki::Material> {
    let material = pki::Material {
        ca: authority(engine, tenant, host)?,
        primary_certificate: open(engine, tenant, host, Slot::PrimaryCert)?,
        primary_key: Credential(open(engine, tenant, host, Slot::PrimaryKey)?),
    };
    if !material.valid(host.now()) {
        return Err(Error::Unavailable);
    }
    Ok(material)
}

#[derive(Clone, Debug)]
pub(super) enum Purpose {
    /// With the checkpoint that the request pinned.
    Collect(Option<CheckpointPin>),
    Renew,
}

#[derive(Debug)]
pub(super) enum Action {
    Submit(Box<Operation>, Vec<u8>),
    Status(Vec<u8>, Option<CheckpointPin>),
    Peer(Arc<[u8]>),
    Issue(Purpose, pki::NodeKey),
}

#[derive(Debug)]
pub(super) enum Command {
    Prepare { version: u32, invite: Option<u64> },
    Submit(u64, Box<Operation>, Option<std::net::IpAddr>),
    PeerCa,
    Authorize(Purpose, [u8; 32]),
    Release(Purpose, [u8; 32], pki::Certificate),
}

/// Only the exchange owner can construct the post-verification steps.
#[derive(Debug)]
pub struct Call(pub(super) Command);

impl Command {
    pub(super) fn request(self) -> Request {
        Request::Cluster(Call(self))
    }
}

impl Call {
    pub(super) fn writes(&self) -> bool {
        matches!(self.0, Command::Submit(..))
    }

    pub(super) fn operation_id(&self) -> u32 {
        match &self.0 {
            Command::Prepare { .. } => INTERNAL | 16,
            Command::Submit(..) => client::ENROLLMENT_REQUEST,
            Command::PeerCa => INTERNAL | 17,
            Command::Authorize(Purpose::Collect(_), _) => client::ENROLLMENT_STATUS,
            Command::Authorize(Purpose::Renew, _) => cluster::RENEW_CERTIFICATE,
            Command::Release(..) => INTERNAL | 18,
        }
    }

    pub(super) fn execute(
        self,
        engine: &mut Engine,
        now: i64,
        binding: Option<Identity>,
        tenant: TenantId,
        host: &impl Host,
        decisions: &Decisions,
    ) -> Result<Reply> {
        use Command::*;
        match self.0 {
            _ if binding.is_some() => Err(Error::Denied),
            Prepare { version, invite } => {
                if version != PROTOCOL_VERSION {
                    return Err(Error::Request("cluster protocol mismatch"));
                }
                let Some(id) = invite else {
                    return Ok(Reply::Done);
                };
                // The engine checks the invitation signature against staged state at Submit.
                engine.cluster_secret(Slot::CaCert)?;
                Ok(Reply::NodeInvite(id))
            }
            Submit(invite, op, source) => {
                let mutations = engine.submit(now, Caller::NodeInvite(invite), *op)?;
                if let Some(ip) = source {
                    engine
                        .node_requested(now, mutations[0].entity_id, ip.to_string())
                        .map_err(|e| Error::Operator(Box::new(e)))?;
                }
                Ok(Reply::NodeSubmitted(mutations))
            }
            PeerCa => Ok(Reply::ClusterCa(
                open(engine, tenant, host, Slot::CaCert)?,
                now,
            )),
            Authorize(purpose, key) => match engine.enrollment_state(&key)? {
                EnrollmentState::Member { .. } => {
                    Ok(Reply::ClusterSigner(authority(engine, tenant, host)?, now))
                }
                state => inactive(purpose, state),
            },
            // An administrator can evict a node while the worker is signing.
            Release(purpose, key, certificate) => {
                // A CA cutover may also have committed while signing. Never
                // pair the new control sequence with a leaf from the old CA.
                let state = &engine.control().expect("a founded cluster").state;
                let pin = state.cluster_identity.value.cluster_ca_fingerprint;
                if pki::fingerprint(&certificate.ca_pem) != Some(pin) {
                    return Err(Error::Stale);
                }
                match engine.enrollment_state(&key)? {
                    EnrollmentState::Member { id, name } => Ok(match purpose {
                        Purpose::Collect(checkpoint) => Reply::EnrollmentStatus(Status::Accepted {
                            node_id: id,
                            node_name: name,
                            control: decisions.sequence(engine, checkpoint.as_ref())?,
                            certificate,
                        }),
                        Purpose::Renew => Reply::RenewedCertificate(certificate),
                    }),
                    state => inactive(purpose, state),
                }
            }
        }
    }
}

fn inactive(purpose: Purpose, state: EnrollmentState) -> Result<Reply> {
    if matches!(purpose, Purpose::Renew) {
        return Err(Error::Denied);
    }
    Ok(Reply::EnrollmentStatus(match state {
        EnrollmentState::Unknown => Status::Unknown,
        EnrollmentState::Pending => Status::Pending,
        EnrollmentState::Rejected => Status::Rejected,
        EnrollmentState::Member { .. } => unreachable!(),
    }))
}

fn authorize(purpose: Purpose, key: pki::NodeKey) -> Step {
    Step::Call(
        Command::Authorize(purpose.clone(), *key.fingerprint()).request(),
        Some(Task::Cluster(Action::Issue(purpose, key))),
    )
}

fn verify_request(csr: &[u8]) -> Result<pki::NodeKey> {
    pki::NodeKey::from_request(csr).ok_or(Error::Request("invalid cluster certificate request"))
}

impl Action {
    pub(super) fn start(self, reply: Reply, source: Option<std::net::IpAddr>) -> Result<Step> {
        match (self, reply) {
            (Self::Submit(write, csr), Reply::NodeInvite(invite)) => {
                let [Change::Create(EntityView::Node(node))] = write.changes.as_slice() else {
                    return Err(Error::Rule(Rule::NodeEnrollmentShape));
                };
                let key = verify_request(&csr)?;
                if write.header.operation_id != client::ENROLLMENT_REQUEST
                    || node.unredacted().reported().tls_key_fingerprint() != *key.fingerprint()
                {
                    return Err(Error::Rule(Rule::NodeEnrollmentForm));
                }
                Ok(Step::Call(
                    Command::Submit(invite, write, source).request(),
                    None,
                ))
            }
            (Self::Status(csr, checkpoint), Reply::Done) => Ok(authorize(
                Purpose::Collect(checkpoint),
                verify_request(&csr)?,
            )),
            (Self::Peer(peer), Reply::ClusterCa(ca, now)) => {
                let key = pki::NodeKey::from_peer(&ca, &peer, now).ok_or(Error::Denied)?;
                Ok(authorize(Purpose::Renew, key))
            }
            (Self::Issue(purpose, key), Reply::ClusterSigner(ca, now)) => {
                let cert = ca.issue(&key, now).ok_or(Error::Unavailable)?;
                Ok(Step::Call(
                    Command::Release(purpose, *key.fingerprint(), cert).request(),
                    None,
                ))
            }
            (Self::Issue(..), reply @ Reply::EnrollmentStatus(_)) => Ok(Step::Reply(reply)),
            _ => unreachable!("cluster exchange step and reply disagree"),
        }
    }
}
