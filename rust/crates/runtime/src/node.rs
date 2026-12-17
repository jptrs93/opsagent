//! Operations on a trusted, authenticated node tunnel. Node identity comes
//! from the adapter. The caller cannot select a node in a resource request.
use crate::archive::{self, Chunk, ChunkRef, Inventory, WorkRequest};
use crate::dispatch::Context;
use crate::{
    Credential, Host, Reply, Request,
    services::{Step, Task},
};
use datamodel::{
    entities::core::*,
    operation_id::{INTERNAL, cluster},
};
use engine::Rule;
use engine::{Caller, Engine, Entity, Error, Mutation, Operation, Result, resources::InputRefs};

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
    PrimaryMaterial(Box<datamodel::protocols::PrimaryMaterialRequest>),
    InstallSlot(Box<datamodel::protocols::AuthoredWrite>),
    Confirm(Box<datamodel::protocols::messages::AcquireCustody>),
    GithubCredentials,
}

#[derive(Debug)]
pub struct RepositoryCredential {
    pub token: Credential,
    pub changed_at: i64,
}

#[derive(Debug)]
pub struct Call {
    node: u64,
    command: Command,
}
#[derive(Debug)]
enum Command {
    Transferred(Box<crate::secrets::TransferReply>),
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
                    Mutation::Update {
                        entity: Entity::AcmeIssuanceAttempt(attempt),
                        ..
                    },
                ] = op.changes.as_slice()
                else {
                    return Err(Error::Rule(Rule::AcmeCertificateShape));
                };
                let cert = attempt
                    .certificate
                    .as_ref()
                    .ok_or(Error::Rule(Rule::AcmeCertificateShape))?;
                if !::application::certificate::matches_report(
                    &cert.certificate_chain,
                    &attempt.hostname.0,
                    cert.not_before,
                    cert.not_after,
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
    pub(super) fn transferred(reply: crate::secrets::TransferReply) -> Request {
        Request::Node(Self {
            node: reply.transfer.node,
            command: Command::Transferred(Box::new(reply)),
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
                    | NodeRequest::InstallSlot(_)
                    | NodeRequest::Certificate(..)
                    | NodeRequest::Write(_)
                    | NodeRequest::ChunksSync(_)
            ) | Command::Confirm(..)
        )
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
            Command::Transferred(_) => cluster::ACQUIRE_CUSTODY,
            Command::Run(request) => match request {
                NodeRequest::ChunksSync(_) => cluster::CHUNKS_SYNC,
                NodeRequest::ChunksUploaded(_) => cluster::CHUNKS_UPLOADED,
                NodeRequest::ChunksUploadWork(_) => cluster::CHUNKS_UPLOAD_WORK,
                NodeRequest::IngressKey => cluster::INGRESS_KEY,
                NodeRequest::Certificate(..) => cluster::ACME_ATTEMPT_CERTIFICATE,
                NodeRequest::Write(op) => op.header.operation_id,
                NodeRequest::RuntimeInputs(_) => cluster::RUNTIME_INPUTS,
                NodeRequest::Asset(_) => cluster::ASSET,
                NodeRequest::PrimaryMaterial(_) | NodeRequest::InstallSlot(_) => {
                    cluster::ACQUIRE_PRIMARY_MATERIAL
                }
                NodeRequest::Acquire(_) | NodeRequest::Confirm(_) => cluster::ACQUIRE_CUSTODY,
                NodeRequest::GithubCredentials => cluster::GITHUB_CREDENTIALS,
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
            Command::Transferred(reply) => {
                let master = crate::secrets::master(host, tenant)?;
                return acquisitions.transferred(engine, context, session, node, &master, *reply);
            }
            Command::Run(request) => request,
        };
        let open = |id, sealed: &SecretSealed| host.unseal(tenant, id, sealed).map(Credential);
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
                let master = crate::secrets::master(host, tenant)?;
                let response =
                    crate::replication::supply(engine, &tenant, &master, node, &request)?;
                if matches!(
                    response,
                    datamodel::protocols::messages::AcquirePrimaryMaterial::MasterKey(_)
                ) {
                    acquisitions
                        .replicas
                        .insert(session, (now + 30_000, *request));
                }
                Ok(Reply::PrimaryMaterial(Box::new(response)))
            }
            NodeRequest::InstallSlot(write) => {
                let (_, request) = acquisitions
                    .replicas
                    .remove(&session)
                    .ok_or(Error::Denied)?;
                let id = engine.install_replica_slot(now, &tenant, node, &request, *write)?;
                Ok(Reply::PrimaryMaterial(Box::new(
                    datamodel::protocols::messages::AcquirePrimaryMaterial::Installed(
                        datamodel::protocols::NodeReceipt {
                            entity_ids: vec![id],
                        },
                    ),
                )))
            }
            NodeRequest::Acquire(request) => {
                acquisitions.acquire(engine, context, members, session, node, request)
            }
            NodeRequest::Confirm(proof) => {
                let master = crate::secrets::master(host, tenant)?;
                acquisitions.confirm(engine, session, node, now, &master, *proof)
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
                let mut secrets = Vec::new();
                for (reference, sealed) in inputs.secrets {
                    let certificate_chain = inputs
                        .certificates
                        .get(&(reference.secret_id, reference.version))
                        .cloned();
                    let context = crate::secrets::context(
                        engine,
                        tenant,
                        now,
                        Caller::Node(node),
                        reference,
                        &sealed,
                    )?;
                    let request = p::ReleaseRequest {
                        context,
                        recipient: input.recipient.clone(),
                        signature: None,
                    };
                    let vault = crate::secrets::master(host, tenant)?;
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
            NodeRequest::GithubCredentials => Ok(Reply::GithubCredentials(
                engine
                    .node_github(node)?
                    .map(|(id, sealed, changed_at)| {
                        Ok::<_, Error>(RepositoryCredential {
                            token: open(id, &sealed)?,
                            changed_at,
                        })
                    })
                    .transpose()?,
            )),
            NodeRequest::Asset(r) => {
                crate::dispatch::download(engine, host, tenant, engine.node_asset(node, r)?)
            }
            NodeRequest::IngressKey => {
                engine.require_member(node)?;
                let master = crate::secrets::master(host, tenant)?;
                let key = crate::secrets::current(engine, tenant, None, &master)?;
                Ok(Reply::IngressKey(key))
            }
            NodeRequest::Certificate(op, parts) => {
                engine.require_member(node)?;
                let master = crate::secrets::master(host, tenant)?;
                if op.custody_origin() != Some(parts.wrap.origin) {
                    return Err(Error::Invalid("key wrap made for another write"));
                }
                if crate::secrets::current(engine, tenant, None, &master)? != parts.custody {
                    return Err(Error::Law(&engine::law::SECRET_KEY_EPOCH));
                }
                let changes =
                    engine.submit_certificate(now, Caller::Node(node), op, |id, _, cert| {
                        if now >= cert.not_after {
                            return Err(Error::Rule(Rule::AcmeCertificateInvalid));
                        }
                        master
                            .protect(id, &parts)
                            .ok_or(Error::Invalid("invalid encrypted private key"))
                    })?;
                Ok(Reply::NodeReceipt(
                    changes.into_iter().map(|m| m.entity_id).collect(),
                ))
            }
            NodeRequest::Write(op) => {
                let caller = Caller::Node(node);
                let changes = match op.header.operation_id {
                    cluster::INSTANCE_STATUSES
                    | cluster::INSTANCE_SESSION
                    | cluster::NODE_STATUS
                    | cluster::NODE_REPORT
                    | cluster::ACME_ATTEMPT_REPORT
                    | cluster::ACME_ATTEMPT_FAILURE => engine.submit(now, caller, op),
                    _ => return Err(Error::Denied),
                }?;
                Ok(Reply::NodeReceipt(
                    changes.into_iter().map(|m| m.entity_id).collect(),
                ))
            }
        }
    }
}
