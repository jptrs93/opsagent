//! Application owners handle X.509. The engine owns invitation use and
//! current membership. Only the enrollment create writes.
use crate::{
    Credential, Host, Identity, Reply, Request, access, pki,
    services::{Step, Task},
};
use blocklog::TenantId;
use datamodel::{
    entities::core::{AuthzNodePermission, Node, NodeInvite},
    operation_id::{INTERNAL, client, cluster},
};
use engine::Rule;
use engine::{
    Caller, Engine, Entity, Error, Mutation, Operation, Result,
    cluster::{EnrollmentState, Slot},
};
use std::sync::Arc;

pub const PROTOCOL_VERSION: u32 = datamodel::CLUSTER_PROTOCOL_VERSION;

#[derive(Debug)]
pub struct Enrollment {
    pub invite: Credential,
    pub worker_signature: Option<Vec<u8>>,
    pub write: Operation,
    pub certificate_request: Vec<u8>,
    pub cluster_protocol_version: u32,
}

#[derive(Debug)]
pub struct CertificateRequest {
    pub certificate_request: Vec<u8>,
    pub cluster_protocol_version: u32,
    pub software_version: String,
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
    },
}

/// Provision off the running threads. The caller commits through the normal
/// log owner. Loading an existing tenant never generates replacement keys.
pub fn bootstrap(
    engine: &mut Engine,
    tenant: TenantId,
    host: &impl Host,
    primary: Node,
) -> Result<()> {
    let now = host.now();
    let material = pki::Material::generate(&primary.unredacted.reported.identifier, now)
        .ok_or(Error::Unavailable)?;
    let workload =
        pki::Authority::generate("opendeploy-workload-ca", now).ok_or(Error::Unavailable)?;
    engine.bootstrap_cluster(now, primary, !host.managed(tenant), |slot, id| {
        let value = match slot {
            Slot::CaCert => &material.ca.certificate,
            Slot::CaKey => &material.ca.key.0,
            Slot::PrimaryCert => &material.primary_certificate,
            Slot::WorkloadCaCert => &workload.certificate,
            Slot::WorkloadCaKey => &workload.key.0,
            Slot::PrimaryKey => &material.primary_key.0,
        };
        host.seal(tenant, id, value)
    })
}

fn open(engine: &Engine, tenant: TenantId, host: &impl Host, slot: Slot) -> Result<Vec<u8>> {
    let (id, sealed) = engine.cluster_secret(slot)?;
    host.unseal(tenant, id, &sealed)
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
    engine.renew_primary_certificate(now, |id, identifier| {
        let cert = ca
            .issue_primary(identifier, &key, now)
            .ok_or(Error::Unavailable)?;
        host.seal(tenant, id, &cert)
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

#[derive(Clone, Copy, Debug)]
pub(super) enum Purpose {
    Collect,
    Renew,
}

#[derive(Debug)]
pub(super) enum Action {
    Fingerprint,
    Submit(Box<Operation>, Vec<u8>, Option<Vec<u8>>),
    Status(Vec<u8>),
    Peer(Arc<[u8]>),
    Issue(Purpose, pki::NodeKey),
}

#[derive(Debug)]
pub(super) enum Invite {
    Bearer(Credential),
    Signed(u64),
}

#[derive(Debug)]
pub(super) enum Command {
    Fingerprint,
    Prepare {
        version: u32,
        invite: Option<Invite>,
    },
    Submit(u64, Box<Operation>, Option<std::net::IpAddr>),
    PeerCa,
    Authorize(Purpose, String),
    Adopt(String, String),
    Release(Purpose, String, pki::Certificate),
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
        matches!(self.0, Command::Submit(..) | Command::Adopt(..))
    }

    pub(super) fn operation_id(&self) -> u32 {
        match self.0 {
            Command::Fingerprint => client::CLUSTER_CA_FINGERPRINT,
            Command::Prepare { .. } => INTERNAL | 16,
            Command::Submit(..) => client::ENROLLMENT_REQUEST,
            Command::PeerCa => INTERNAL | 17,
            Command::Authorize(Purpose::Collect, _) => client::ENROLLMENT_STATUS,
            Command::Authorize(Purpose::Renew, _) | Command::Adopt(..) => {
                cluster::RENEW_CERTIFICATE
            }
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
    ) -> Result<Reply> {
        use Command::*;
        match self.0 {
            Fingerprint => {
                let session = binding.ok_or(Error::Denied)?;
                if !engine
                    .permissions(session.caller, now)?
                    .node(AuthzNodePermission::Enrol)
                {
                    return Err(Error::Denied);
                }
                Ok(Reply::ClusterCa(
                    open(engine, tenant, host, Slot::CaCert)?,
                    now,
                ))
            }
            _ if binding.is_some() => Err(Error::Denied),
            Prepare { version, invite } => {
                if version != PROTOCOL_VERSION {
                    return Err(Error::Request("cluster protocol mismatch"));
                }
                let Some(token) = invite else {
                    return Ok(Reply::Done);
                };
                // Signed invitations are verified against staged state at Submit.
                let token = match token {
                    Invite::Signed(id) => {
                        engine.cluster_secret(Slot::CaCert)?;
                        return Ok(Reply::NodeInvite(id));
                    }
                    Invite::Bearer(token) => token,
                };
                let ("n", id, key) = access::parse(&token)? else {
                    return Err(Error::Denied);
                };
                let invite = engine
                    .latest::<NodeInvite>(id)?
                    .and_then(|v| v.value)
                    .ok_or(Error::Denied)?;
                access::verify(key, &invite.redacted.link_key)?;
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
            Authorize(purpose, identifier) => match engine.enrollment_state(&identifier)? {
                EnrollmentState::Member { .. } => {
                    Ok(Reply::ClusterSigner(authority(engine, tenant, host)?, now))
                }
                state => inactive(purpose, state),
            },
            Adopt(name, identifier) => {
                let ca = authority(engine, tenant, host)?;
                engine.adopt_node_key(now, &name, &identifier)?;
                log::info!(
                    target: "opendeploy",
                    "Node {name} of the Go cluster is now named by its key {identifier}"
                );
                Ok(Reply::ClusterSigner(ca, now))
            }
            // An administrator can evict a node while the worker is signing.
            Release(purpose, identifier, certificate) => {
                match engine.enrollment_state(&identifier)? {
                    EnrollmentState::Member { id, name } => Ok(match purpose {
                        Purpose::Collect => Reply::EnrollmentStatus(Status::Accepted {
                            node_id: id,
                            node_name: name,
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
        Command::Authorize(purpose, key.identifier().into()).request(),
        Some(Task::Cluster(Action::Issue(purpose, key))),
    )
}

fn verify_request(csr: &[u8]) -> Result<pki::NodeKey> {
    pki::NodeKey::from_request(csr).ok_or(Error::Request("invalid cluster certificate request"))
}

impl Action {
    pub(super) fn start(
        self,
        reply: Reply,
        source: Option<std::net::IpAddr>,
        tenant: TenantId,
    ) -> Result<Step> {
        match (self, reply) {
            (Self::Fingerprint, Reply::ClusterCa(cert, _)) => {
                let pin = pki::fingerprint(&cert).ok_or(Error::Unavailable)?;
                Ok(Step::Reply(Reply::ClusterCaFingerprint(pin)))
            }
            (Self::Submit(write, csr, worker_signature), Reply::NodeInvite(invite)) => {
                let [Mutation::Create(Entity::Node(node))] = write.changes.as_slice() else {
                    return Err(Error::Rule(Rule::NodeEnrollmentShape));
                };
                let key = if let Some(signature) = worker_signature {
                    let public = &node.unredacted.signing_public_key.0;
                    let event = write.proposal();
                    auth::authority::verify_enrollment(&tenant, &event, public, &signature)
                        .ok_or(Error::Denied)?;
                    pki::NodeKey::from_enrollment_request(&csr, public).ok_or(Error::Denied)?
                } else {
                    verify_request(&csr)?
                };
                if write.header.operation_id != client::ENROLLMENT_REQUEST
                    || node.unredacted.reported.identifier != key.identifier()
                {
                    return Err(Error::Rule(Rule::NodeEnrollmentForm));
                }
                Ok(Step::Call(
                    Command::Submit(invite, write, source).request(),
                    None,
                ))
            }
            (Self::Status(csr), Reply::Done) => {
                Ok(authorize(Purpose::Collect, verify_request(&csr)?))
            }
            (Self::Peer(peer), Reply::ClusterCa(ca, now)) => {
                if let Some(key) = pki::NodeKey::from_peer(&ca, &peer, now) {
                    return Ok(authorize(Purpose::Renew, key));
                }
                let (key, name) =
                    pki::NodeKey::from_go_peer(&ca, &peer, now).ok_or(Error::Denied)?;
                Ok(Step::Call(
                    Command::Adopt(name, key.identifier().into()).request(),
                    Some(Task::Cluster(Action::Issue(Purpose::Renew, key))),
                ))
            }
            (Self::Issue(purpose, key), Reply::ClusterSigner(ca, now)) => {
                let cert = ca.issue(&key, now).ok_or(Error::Unavailable)?;
                Ok(Step::Call(
                    Command::Release(purpose, key.identifier().into(), cert).request(),
                    None,
                ))
            }
            (Self::Issue(..), reply @ Reply::EnrollmentStatus(_)) => Ok(Step::Reply(reply)),
            _ => unreachable!("cluster exchange step and reply disagree"),
        }
    }
}
