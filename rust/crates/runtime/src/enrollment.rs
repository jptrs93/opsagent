//! Application owners handle X.509. The engine owns invitation use and
//! current membership. Only the enrollment create writes.
use crate::{Host, Identity, Reply, Request, decisions::Decisions, pki, services::Step};
use blocklog::TenantId;
use datamodel::{
    operation_id::{INTERNAL, client},
    wire::{CheckpointPin, ControlSequence},
};
use engine::Rule;
use engine::{
    Caller, Change, Engine, EntityView, Error, Operation, Result,
    cluster::{EnrollmentState, Slot},
};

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
        connectivity: datamodel::wire::ClusterConnectivity,
        control: ControlSequence,
    },
}

/// The workload issuer is independent of participant transport identities.
pub fn bootstrap(
    engine: &mut Engine,
    tenant: TenantId,
    host: &impl Host,
    control: &control::Verified,
) -> Result<()> {
    let now = host.now();
    let workload =
        pki::Authority::generate("opendeploy-workload-ca", now).ok_or(Error::Unavailable)?;
    let vault = crate::secrets::node_keys(host, tenant)?;
    let pending = engine.bootstrap_cluster(now)?;
    let key = crate::secrets::leader::mint(engine, tenant, &vault, control, pending, now)?;
    engine.seal_cluster(now, |slot, id| {
        let value = match slot {
            Slot::WorkloadCaCert => &workload.certificate,
            Slot::WorkloadCaKey => &workload.key.0,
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

#[derive(Debug)]
pub(super) enum Action {
    Submit(Box<Operation>, Vec<u8>),
    Status(Vec<u8>, Option<CheckpointPin>),
}

#[derive(Debug)]
pub(super) enum Command {
    Prepare { version: u32, invite: Option<u64> },
    Submit(u64, Box<Operation>, Option<std::net::IpAddr>),
    Authorize(Option<CheckpointPin>, [u8; 32]),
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
            Command::Authorize(..) => client::ENROLLMENT_STATUS,
        }
    }

    pub(super) fn execute(
        self,
        engine: &mut Engine,
        now: i64,
        binding: Option<Identity>,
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
            Authorize(checkpoint, key) => Ok(Reply::EnrollmentStatus(
                match engine.enrollment_state(&key)? {
                    EnrollmentState::Unknown => Status::Unknown,
                    EnrollmentState::Pending => Status::Pending,
                    EnrollmentState::Rejected => Status::Rejected,
                    EnrollmentState::Member { id, name } => Status::Accepted {
                        node_id: id,
                        node_name: name,
                        control: decisions.sequence(engine, checkpoint.as_ref())?,
                        connectivity: engine.connectivity()?,
                    },
                },
            )),
        }
    }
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
            (Self::Status(csr, checkpoint), Reply::Done) => Ok(Step::Call(
                Command::Authorize(checkpoint, *verify_request(&csr)?.fingerprint()).request(),
                None,
            )),
            _ => unreachable!("cluster exchange step and reply disagree"),
        }
    }
}
