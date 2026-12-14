//! Operations on a trusted, authenticated node tunnel. Node identity comes
//! from the adapter. The caller cannot select a node in a resource request.
use crate::archive::{self, Chunk, ChunkRef, Inventory, WorkRequest};
use crate::{
    Credential, Host, Reply, Request,
    services::{Step, Task},
};
use blocklog::TenantId;
use datamodel::{
    entities::core::*,
    operation_id::{INTERNAL, cluster},
};
use engine::{Caller, Engine, Entity, Error, Mutation, Operation, Result, resources::InputRefs};

#[derive(Debug)]
pub enum NodeRequest {
    ChunksSync(Inventory),
    ChunksUploadWork(WorkRequest),
    ChunksUploaded(Vec<ChunkRef>),
    Write(Operation),
    RuntimeInputs(InputRefs),
    Asset(AssetRef),
    GithubCredentials,
}

#[derive(Debug)]
pub struct RuntimeInputs {
    pub secrets: Vec<(SecretRef, Credential)>,
    pub plain_values: Vec<(PlainValueRef, String)>,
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
    Confirm(Vec<Chunk>),
    PrepareCertificate,
    Run(NodeRequest),
}

#[derive(Debug)]
pub(super) enum Action {
    Verify(u64, Box<Operation>),
}

impl Action {
    pub(super) fn start(self, reply: Reply) -> Result<Step> {
        match (self, reply) {
            (Self::Verify(node, op), Reply::NodeClock(now)) => {
                let [
                    secret,
                    Mutation::Update {
                        entity: Entity::AcmeIssuanceAttempt(attempt),
                        ..
                    },
                ] = op.changes.as_slice()
                else {
                    return Err(Error::Invalid("expected ACME certificate write"));
                };
                let (Mutation::Create(Entity::Secret(secret))
                | Mutation::Update {
                    entity: Entity::Secret(secret),
                    ..
                }) = secret
                else {
                    return Err(Error::Invalid("expected certificate secret"));
                };
                let cert = attempt
                    .certificate
                    .as_ref()
                    .ok_or(Error::Invalid("missing issued certificate"))?;
                let pem = secret
                    .value
                    .as_ref()
                    .ok_or(Error::Invalid("missing certificate PEM"))?;
                if !::application::certificate::matches_report(
                    &pem.0,
                    &attempt.hostname.0,
                    cert.not_before,
                    cert.not_after,
                    now,
                ) {
                    return Err(Error::Invalid("certificate does not match ACME report"));
                }
                Ok(Step::Call(Call::run(node, NodeRequest::Write(*op)), None))
            }
            _ => unreachable!(),
        }
    }
}

impl Call {
    pub(super) fn confirm(node: u64, verified: Vec<Chunk>) -> Self {
        Self {
            node,
            command: Command::Confirm(verified),
        }
    }
    fn run(node: u64, request: NodeRequest) -> Request {
        Request::Node(Self {
            node,
            command: Command::Run(request),
        })
    }
    pub(super) fn open(node: u64, request: NodeRequest) -> (Request, Option<Task>) {
        match request {
            NodeRequest::Write(op)
                if op.header.operation_id == cluster::ACME_ATTEMPT_CERTIFICATE =>
            {
                (
                    Request::Node(Self {
                        node,
                        command: Command::PrepareCertificate,
                    }),
                    Some(Task::Node(Action::Verify(node, Box::new(op)))),
                )
            }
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
            Command::Run(NodeRequest::Write(_) | NodeRequest::ChunksSync(_)) | Command::Confirm(_)
        )
    }

    pub(super) fn operation_id(&self) -> u32 {
        match &self.command {
            Command::Confirm(_) => INTERNAL | 20,
            Command::PrepareCertificate => INTERNAL | 19,
            Command::Run(request) => match request {
                NodeRequest::ChunksSync(_) => cluster::CHUNKS_SYNC,
                NodeRequest::ChunksUploaded(_) => cluster::CHUNKS_UPLOADED,
                NodeRequest::ChunksUploadWork(_) => cluster::CHUNKS_UPLOAD_WORK,
                NodeRequest::Write(op) => op.header.operation_id,
                NodeRequest::RuntimeInputs(_) => cluster::RUNTIME_INPUTS,
                NodeRequest::Asset(_) => cluster::ASSET,
                NodeRequest::GithubCredentials => cluster::GITHUB_CREDENTIALS,
            },
        }
    }

    pub(super) fn execute(
        self,
        engine: &mut Engine,
        now: i64,
        tenant: TenantId,
        host: &impl Host,
    ) -> Result<Reply> {
        let node = self.node;
        let request = match self.command {
            Command::Confirm(rows) => {
                return engine
                    .mark_archived(now, node, rows)
                    .map(Reply::ChunksUploaded);
            }
            Command::PrepareCertificate => {
                engine.require_member(node)?;
                return Ok(Reply::NodeClock(now));
            }
            Command::Run(request) => request,
        };
        let open = |id, sealed: &SealedSecret| host.unseal(tenant, id, sealed).map(Credential);
        match request {
            NodeRequest::ChunksSync(inv) => {
                engine.sync_chunks(now, node, inv).map(Reply::ChunksSync)
            }
            NodeRequest::ChunksUploadWork(req) => {
                engine.require_member(node)?;
                if !engine.archive_enabled()? {
                    return Ok(Reply::Candidates(vec![]));
                }
                engine.upload_candidates(node, req).map(Reply::Candidates)
            }
            NodeRequest::ChunksUploaded(refs) => {
                engine.require_member(node)?;
                if !engine.archive_enabled()? {
                    return Ok(Reply::Candidates(vec![]));
                }
                engine.reported_uploads(node, refs).map(Reply::Candidates)
            }
            NodeRequest::RuntimeInputs(refs) => {
                let inputs = engine.node_inputs(node, refs)?;
                let secrets = inputs
                    .secrets
                    .into_iter()
                    .map(|(r, s)| {
                        let value = open(r.secret_id, &s)?;
                        Ok((r, value))
                    })
                    .collect::<Result<_>>()?;
                Ok(Reply::RuntimeInputs(RuntimeInputs {
                    secrets,
                    plain_values: inputs.plain_values,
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
            NodeRequest::Write(op) => {
                let caller = Caller::Node(node);
                let changes = match op.header.operation_id {
                    cluster::ACME_ATTEMPT_CERTIFICATE => {
                        engine.submit_certificate(now, caller, op, |id, _, cert, bytes| {
                            if now >= cert.not_after {
                                return Err(Error::Invalid("expired ACME certificate"));
                            }
                            host.seal(tenant, id, bytes)
                        })
                    }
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
