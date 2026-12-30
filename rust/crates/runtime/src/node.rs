//! Operations on a trusted, authenticated node tunnel. Node identity comes
//! from the adapter. The caller cannot select a node in a resource request.
use crate::archive::{self, Chunk, ChunkRef, Inventory, WorkRequest};
use crate::dispatch::Context;
use crate::limiter::Traffic;
use crate::{
    Host, Reply, Request,
    services::{Step, Task},
};
use datamodel::{
    entities::core::*,
    operation_id::{INTERNAL, cluster},
};
use engine::Rule;
use engine::{Caller, Change, Engine, EntityView, Error, Operation, Result, resources::InputRefs};

#[derive(Debug)]
pub enum NodeRequest {
    ChunksSync(Inventory),
    ChunksUploadWork(WorkRequest),
    ChunksUploaded(Vec<ChunkRef>),
    Write(Operation),
    IngressKey,
    Certificate(Operation, Box<datamodel::protocols::CustodialWriteParts>),
    RuntimeInputs(datamodel::protocols::InputRequest),
    Asset(AssetRef),
    Acquire(datamodel::protocols::AcquireRequest),
    PrimaryMaterial(Box<datamodel::protocols::KeyRequest>),
    Confirm(Box<datamodel::protocols::messages::AcquireCustody>),
    SourceCredential(Box<datamodel::protocols::ReleaseRequest>),
}

#[derive(Debug)]
pub struct Call {
    node: u64,
    command: Command,
}
#[derive(Debug)]
enum Command {
    Transferred(Box<crate::secrets::TransferReply>),
    /// The holder gave no transfer for this join ID.
    NotTransferred(u64, [u8; 32]),
    Confirm(PositiveU32, Vec<Chunk>),
    PrepareCertificate,
    Run(NodeRequest),
}

#[derive(Debug)]
pub(super) enum Action {
    Verify(
        u64,
        Box<Operation>,
        Box<datamodel::protocols::CustodialWriteParts>,
    ),
}

impl Action {
    pub(super) fn start(self, reply: Reply) -> Result<Step> {
        match (self, reply) {
            (Self::Verify(node, op, parts), Reply::NodeClock(now)) => {
                let [
                    _,
                    Change::Update {
                        entity: EntityView::AcmeIssuanceAttempt(attempt),
                        ..
                    },
                ] = op.changes.as_slice()
                else {
                    return Err(Error::Rule(Rule::AcmeCertificateShape));
                };
                let cert = attempt
                    .certificate()
                    .ok_or(Error::Rule(Rule::AcmeCertificateShape))?;
                if !::application::certificate::matches_report(
                    cert.certificate_chain(),
                    attempt.hostname(),
                    cert.not_before(),
                    cert.not_after(),
                    now,
                ) {
                    return Err(Error::Rule(Rule::AcmeCertificateInvalid));
                }
                Ok(Step::Call(
                    Call::run(node, NodeRequest::Certificate(*op, parts)),
                    None,
                ))
            }
            _ => unreachable!(),
        }
    }
}

impl Call {
    pub(super) fn confirm(node: u64, version: PositiveU32, verified: Vec<Chunk>) -> Self {
        Self {
            node,
            command: Command::Confirm(version, verified),
        }
    }
    /// The request of the transfer names a principal. The engine finds the
    /// node that states it when the call runs.
    pub(super) fn transferred(reply: crate::secrets::TransferReply) -> Request {
        Request::Node(Self {
            node: 0,
            command: Command::Transferred(Box::new(reply)),
        })
    }
    pub(super) fn not_transferred(holder: u64, join: [u8; 32]) -> Request {
        Request::Node(Self {
            node: 0,
            command: Command::NotTransferred(holder, join),
        })
    }
    pub(super) fn run(node: u64, request: NodeRequest) -> Request {
        Request::Node(Self {
            node,
            command: Command::Run(request),
        })
    }
    pub(super) fn open(node: u64, request: NodeRequest) -> (Request, Option<Task>) {
        match request {
            NodeRequest::Certificate(op, parts) => (
                Request::Node(Self {
                    node,
                    command: Command::PrepareCertificate,
                }),
                Some(Task::Node(Action::Verify(node, Box::new(op), parts))),
            ),
            NodeRequest::ChunksUploadWork(_) => (
                Self::run(node, request),
                Some(Task::Archive(archive::Action::Assign(node))),
            ),
            NodeRequest::ChunksUploaded(_) => (
                Self::run(node, request),
                Some(Task::Archive(archive::Action::Check(node))),
            ),
            NodeRequest::Asset(r) => (
                Self::run(node, NodeRequest::Asset(r.clone())),
                Some(Task::Download(r, Some(node))),
            ),
            _ => (Self::run(node, request), None),
        }
    }

    pub(super) fn writes(&self) -> bool {
        matches!(
            self.command,
            Command::Run(
                NodeRequest::Confirm(_)
                    | NodeRequest::Certificate(..)
                    | NodeRequest::Write(_)
                    | NodeRequest::ChunksSync(_)
            ) | Command::Confirm(..)
        )
    }

    /// The budget of the member that the call draws on.
    pub(super) fn traffic(&self) -> Traffic {
        match &self.command {
            Command::Run(NodeRequest::Write(op))
                if op.header.operation_id == cluster::INSTANCE_STATUSES =>
            {
                Traffic::Statuses
            }
            Command::Run(
                NodeRequest::ChunksSync(_)
                | NodeRequest::ChunksUploadWork(_)
                | NodeRequest::ChunksUploaded(_),
            ) => Traffic::Chunks,
            _ => Traffic::Other,
        }
    }

    /// Whether the message of the call holds a write: the call itself, or
    /// what a later step of its exchange writes from it.
    pub(super) fn carries_write(&self) -> bool {
        self.writes()
            || matches!(
                self.command,
                Command::PrepareCertificate | Command::Run(NodeRequest::ChunksUploaded(_))
            )
    }

    /// The holder that answered a relayed request, and the join ID of it.
    pub(super) fn relayed(&self) -> Option<(u64, [u8; 32])> {
        match &self.command {
            Command::Transferred(reply) => Some((reply.donor, reply.transfer.join_id)),
            Command::NotTransferred(holder, join) => Some((*holder, *join)),
            _ => None,
        }
    }

    pub(super) fn written(&self) -> Option<&engine::Operation> {
        match &self.command {
            Command::Run(NodeRequest::Write(op)) => Some(op),
            _ => None,
        }
    }

    pub(super) fn operation_id(&self) -> u32 {
        match &self.command {
            Command::Confirm(..) => INTERNAL | 20,
            Command::PrepareCertificate => INTERNAL | 19,
            Command::Transferred(_) | Command::NotTransferred(..) => cluster::ACQUIRE_CUSTODY,
            Command::Run(request) => match request {
                NodeRequest::ChunksSync(_) => cluster::CHUNKS_SYNC,
                NodeRequest::ChunksUploaded(_) => cluster::CHUNKS_UPLOADED,
                NodeRequest::ChunksUploadWork(_) => cluster::CHUNKS_UPLOAD_WORK,
                NodeRequest::IngressKey => cluster::INGRESS_KEY,
                NodeRequest::Certificate(..) => cluster::ACME_ATTEMPT_CERTIFICATE,
                NodeRequest::Write(op) => op.header.operation_id,
                NodeRequest::RuntimeInputs(_) => cluster::RUNTIME_INPUTS,
                NodeRequest::Asset(_) => cluster::ASSET,
                NodeRequest::PrimaryMaterial(_) => cluster::ACQUIRE_PRIMARY_MATERIAL,
                NodeRequest::Acquire(_) | NodeRequest::Confirm(_) => cluster::ACQUIRE_CUSTODY,
                NodeRequest::SourceCredential(_) => cluster::SOURCE_CREDENTIAL,
            },
        }
    }

    pub(super) fn execute(
        self,
        engine: &mut Engine,
        context: &Context<'_, impl Host>,
        session: crate::secrets::Session,
        members: &std::collections::BTreeMap<u64, crate::ConnectionId>,
        acquisitions: &mut crate::secrets::Acquisitions,
    ) -> Result<Reply> {
        let Context { tenant, now, host } = *context;
        let node = self.node;
        if engine::hosting::standalone(node) {
            match &self.command {
                Command::Run(
                    NodeRequest::Acquire(_)
                    | NodeRequest::Confirm(_)
                    | NodeRequest::PrimaryMaterial(_),
                )
                | Command::Transferred(_)
                | Command::NotTransferred(..) => {}
                Command::Run(NodeRequest::Write(op))
                    if matches!(
                        op.header.operation_id,
                        cluster::PUBLISH_CONNECTIVITY
                            | cluster::REPORT_INVENTORY
                            | cluster::ACME_ATTEMPT_FAILURE
                    ) => {}
                _ => return Err(Error::Denied),
            }
        }
        let request = match self.command {
            Command::Confirm(version, rows) => {
                return engine
                    .mark_archived(now, node, version, rows)
                    .map(Reply::ChunksUploaded);
            }
            Command::PrepareCertificate => {
                engine.require_member(node)?;
                return Ok(Reply::NodeClock(now));
            }
            Command::NotTransferred(..) => return Ok(crate::secrets::RETRY_CUSTODY),
            Command::Transferred(reply) => {
                let node = engine.participant_route(reply.request.request.principal_id);
                let node_keys = crate::secrets::node_keys(host, tenant)?;
                return acquisitions
                    .transferred(engine, context, session, node, &node_keys, *reply);
            }
            Command::Run(request) => request,
        };
        match request {
            NodeRequest::ChunksSync(inv) => {
                engine.sync_chunks(now, node, inv).map(Reply::ChunksSync)
            }
            NodeRequest::ChunksUploadWork(req) => {
                engine.require_member(node)?;
                Ok(Reply::Candidates(
                    engine
                        .archive_version()?
                        .map(|v| engine.upload_candidates(node, req).map(|rows| (v, rows)))
                        .transpose()?,
                ))
            }
            NodeRequest::ChunksUploaded(refs) => {
                engine.require_member(node)?;
                Ok(Reply::Candidates(
                    engine
                        .archive_version()?
                        .map(|v| engine.reported_uploads(node, refs).map(|rows| (v, rows)))
                        .transpose()?,
                ))
            }
            NodeRequest::PrimaryMaterial(request) => {
                let node_keys = crate::secrets::node_keys(host, tenant)?;
                let response = crate::replication::supply(engine, &node_keys, node, &request)?;
                Ok(Reply::PrimaryMaterial(Box::new(response)))
            }
            NodeRequest::Acquire(request) => {
                acquisitions.acquire(engine, context, members, session, node, request)
            }
            NodeRequest::Confirm(proof) => {
                let node_keys = crate::secrets::node_keys(host, tenant)?;
                acquisitions.confirm(engine, session, node, now, &node_keys, *proof)
            }
            NodeRequest::RuntimeInputs(input) => {
                use datamodel::protocols as p;
                let inputs = engine.node_inputs(
                    node,
                    InputRefs {
                        secrets: input.refs.secrets,
                        plain_values: input.refs.plain_values,
                    },
                )?;
                if inputs.secrets.len() != input.requests.len() {
                    return Err(Error::Denied);
                }
                let mut secrets = Vec::new();
                for ((reference, sealed), request) in inputs.secrets.into_iter().zip(input.requests)
                {
                    if request.context.reference != reference
                        || request.context.purpose != p::ReleasePurpose::RuntimeInput
                    {
                        return Err(Error::Denied);
                    }
                    engine.check_release(Caller::Node(node), now, &request)?;
                    let certificate_chain = inputs
                        .certificates
                        .get(&(reference.secret_id, reference.version))
                        .cloned();
                    let vault = crate::secrets::node_keys(host, tenant)?;
                    let released = acquisitions.input(engine, &vault, &sealed, &request)?;
                    secrets.push(p::InputRelease {
                        context: request.context,
                        released,
                        certificate_chain,
                    });
                }
                let plain_values = inputs
                    .plain_values
                    .into_iter()
                    .map(|(reference, value)| p::PlainValue { reference, value })
                    .collect();
                Ok(Reply::RuntimeInputs(p::InputReleases {
                    secrets,
                    plain_values,
                }))
            }
            NodeRequest::SourceCredential(request) => {
                use datamodel::protocols as p;
                if request.context.purpose != p::ReleasePurpose::SourceFetch {
                    return Err(Error::Denied);
                }
                engine.check_release(Caller::Node(node), now, &request)?;
                let sealed = engine.source_credential(node, &request.context)?;
                let vault = crate::secrets::node_keys(host, tenant)?;
                let released = acquisitions.input(engine, &vault, &sealed, &request)?;
                Ok(Reply::SourceCredential(Box::new(p::InputRelease {
                    context: request.context,
                    released,
                    certificate_chain: None,
                })))
            }
            NodeRequest::Asset(r) => {
                crate::dispatch::download(engine, host, tenant, engine.node_asset(node, r)?)
            }
            NodeRequest::IngressKey => {
                engine.require_member(node)?;
                let node_keys = crate::secrets::node_keys(host, tenant)?;
                let key = crate::secrets::current(
                    engine,
                    tenant,
                    datamodel::custody::Scope::Ingress,
                    &node_keys,
                )?;
                Ok(Reply::IngressKey(key))
            }
            NodeRequest::Certificate(op, parts) => {
                engine.require_member(node)?;
                let node_keys = crate::secrets::node_keys(host, tenant)?;
                if op.custody_origin() != Some(parts.wrap.origin) {
                    return Err(Error::Invalid("key wrap made for another write"));
                }
                if crate::secrets::current(
                    engine,
                    tenant,
                    datamodel::custody::Scope::Ingress,
                    &node_keys,
                )? != parts.custody
                {
                    return Err(Error::Law(&engine::law::SECRET_KEY_EPOCH));
                }
                let guard = engine.guard_key()?.version;
                let changes =
                    engine.submit_certificate(now, Caller::Node(node), op, |id, _, cert| {
                        if now >= cert.not_after {
                            return Err(Error::Rule(Rule::AcmeCertificateInvalid));
                        }
                        node_keys
                            .protect(id, guard, &parts)
                            .ok_or(Error::Invalid("invalid encrypted private key"))
                    })?;
                Ok(Reply::NodeReceipt(
                    changes.into_iter().map(|m| m.entity_id).collect(),
                ))
            }
            NodeRequest::Write(op) => {
                let caller = match op.header.operation_id {
                    cluster::PUBLISH_CONNECTIVITY
                    | cluster::REPORT_INVENTORY
                    | cluster::ACME_ATTEMPT_FAILURE => Caller::ControlPrincipal(
                        engine.member_principal(node).ok_or(Error::Denied)?,
                    ),
                    cluster::INSTANCE_STATUSES
                    | cluster::INSTANCE_SESSION
                    | cluster::NODE_STATUS
                    | cluster::NODE_REPORT
                    | cluster::ACME_ATTEMPT_REPORT => Caller::Node(node),
                    _ => return Err(Error::Denied),
                };
                let changes = engine.submit(now, caller, op)?;
                Ok(Reply::NodeReceipt(
                    changes.into_iter().map(|m| m.entity_id).collect(),
                ))
            }
        }
    }
}
