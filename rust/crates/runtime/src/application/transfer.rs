//! A single-use HTTP leg of an existing exchange. Only metadata enters the inbox.
use super::{ApplicationThread, Event as Inbox, wire::Gateway, *};
use crate::{Credential, Request, assets};
use ::application::work::Completion;
use datamodel::{entities::core::AssetRef, protocols::TransferTicket};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncWriteExt},
};

const CLAIM_TTL: Duration = Duration::from_secs(300);
const MAX_UPLOAD: u64 = 4 * 1024 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

#[derive(Debug)]
pub(crate) enum Plan {
    Upload(u64),
    Download(u64, AssetRef, Option<u64>),
}

impl Plan {
    fn size(&self) -> u64 {
        match self {
            Self::Upload(n) | Self::Download(n, ..) => *n,
        }
    }
}

struct Pending {
    connection: ConnectionId,
    request: RequestId,
    deadline: Instant,
    plan: Plan,
}
#[derive(Default)]
pub(super) struct Transfers {
    pending: HashMap<[u8; 32], Pending>,
    deadlines: BTreeSet<(Instant, [u8; 32])>,
}

#[derive(Debug)]
pub(crate) struct Event {
    tenant: TenantId,
    key: [u8; 32],
    upload_size: Option<u64>,
    reply: Approval,
}

#[derive(Debug)]
pub(crate) struct Claim {
    target: Reply,
    job: Job,
}

pub(crate) type Approval = oneshot::Sender<io::Result<Claim>>;

/// A dropped HTTP request fails its own outstanding step. The request ID is
/// unique even if a client has since reused the original exchange number.
#[derive(Debug)]
struct Job {
    storage: Arc<assets::Storage>,
    _slot: tokio::sync::OwnedSemaphorePermit,
    tenant: TenantId,
    completed: Option<Completion<Result<Step>>>,
    cancelled: oneshot::Receiver<()>,
}
impl Drop for Job {
    fn drop(&mut self) {
        if let Some(done) = self.completed.take() {
            done.complete(Err(Error::Unavailable));
        }
    }
}
impl Job {
    fn complete(mut self, step: Step) {
        self.completed.take().unwrap().complete(Ok(step));
    }
    fn active(&mut self) -> io::Result<()> {
        match self.cancelled.try_recv() {
            Err(oneshot::error::TryRecvError::Empty) => Ok(()),
            _ => Err(io::ErrorKind::ConnectionAborted.into()),
        }
    }
    async fn run<T>(&mut self, work: impl Future<Output = io::Result<T>>) -> io::Result<T> {
        tokio::select! {
            biased;
            _ = &mut self.cancelled => Err(io::ErrorKind::ConnectionAborted.into()),
            value = work => value,
        }
    }
}

impl Transfers {
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.deadlines.first().map(|v| v.0)
    }
    fn remove(&mut self, key: &[u8; 32]) -> Option<Pending> {
        let (key, p) = self.pending.remove_entry(key)?;
        self.deadlines.remove(&(p.deadline, key));
        Some(p)
    }
}
impl ApplicationThread {
    pub(super) fn offer(&mut self, c: ConnectionId, id: RequestId, plan: Plan) -> io::Result<()> {
        if matches!(plan, Plan::Upload(n) if n > MAX_UPLOAD) {
            return self.step(c, id, Err(Error::Invalid("asset exceeds upload limit")));
        }
        let Ok(secret) = Credential::generate() else {
            return self.step(c, id, Err(Error::Unavailable));
        };
        let key = secret.digest();
        let ticket = TransferTicket {
            token: format!("{}.{}", self.index, hex::encode(&secret.0)),
            size_bytes: plan.size(),
        };
        let deadline = Instant::now() + CLAIM_TTL;
        self.transfers.deadlines.insert((deadline, key));
        self.transfers.pending.insert(
            key,
            Pending {
                connection: c,
                request: id,
                deadline,
                plan,
            },
        );
        self.exchanges.services.insert(id, Service::Transfer(key));
        self.reply(c, self.exchanges.pending[&id], Ok(Reply::Transfer(ticket)))
    }

    pub(super) fn cancel_transfer(&mut self, id: RequestId) {
        if let Some(Service::Transfer(key)) = self.exchanges.services.get(&id) {
            self.transfers.remove(key);
        }
    }

    pub(super) fn expire_transfers(&mut self) -> io::Result<()> {
        while let Some(&(at, key)) = self.transfers.deadlines.first() {
            if at > Instant::now() {
                break;
            }
            let p = self.transfers.remove(&key).unwrap();
            self.step(p.connection, p.request, Err(Error::Unavailable))?;
        }
        Ok(())
    }

    pub(super) fn transfer(&mut self, event: Event) -> io::Result<()> {
        let Event {
            tenant,
            key,
            upload_size,
            reply,
        } = event;
        let Some(p) = self.transfers.pending.get(&key) else {
            let _ = reply.send(Err(io::ErrorKind::PermissionDenied.into()));
            return Ok(());
        };
        let expected = match &p.plan {
            Plan::Upload(n) => Some(*n),
            Plan::Download(..) => None,
        };
        if p.deadline <= Instant::now()
            || expected != upload_size
            || self.connections[&p.connection].0 != tenant
        {
            let _ = reply.send(Err(io::ErrorKind::PermissionDenied.into()));
            return Ok(());
        }
        let Pending {
            connection,
            request,
            plan,
            ..
        } = self.transfers.remove(&key).unwrap();
        // Consume the ticket before the engine rechecks the current caller.
        // Bucket credentials are never held by an unclaimed ticket.
        let call = match plan {
            Plan::Upload(_) => Request::PrepareUpload,
            Plan::Download(_, pin, None) => Request::Download(pin),
            Plan::Download(_, pin, Some(node)) => {
                crate::node::Call::open(node, crate::NodeRequest::Asset(pin)).0
            }
        };
        self.exchanges.services.remove(&request);
        let id = self.exchanges.renew(connection, request);
        self.exchanges.services.insert(id, Service::Claim(reply));
        let (_, engine, _) = self.connections[&connection];
        self.send(
            connection,
            tenant,
            engine,
            Incoming::Request { id, request: call },
            None,
        )
    }

    pub(super) fn approve(
        &mut self,
        connection: ConnectionId,
        id: RequestId,
        result: Result<Reply>,
    ) -> io::Result<()> {
        let Some(Service::Claim(reply)) = self.exchanges.services.remove(&id) else {
            unreachable!()
        };
        let target = match result {
            Ok(value) => value,
            Err(error) => {
                let _ = reply.send(Err(io::ErrorKind::PermissionDenied.into()));
                return self.step(connection, id, Err(error));
            }
        };
        let slot = match self.storage.reserve() {
            Ok(slot) => slot,
            Err(error) => {
                let _ = reply.send(Err(error));
                return self.step(connection, id, Err(Error::Busy));
            }
        };
        let request = self.exchanges.renew(connection, id);
        let (stop, cancelled) = oneshot::channel();
        self.exchanges
            .services
            .insert(request, Service::Transferring { _cancel: stop });
        let done = self.dispatch(connection, request).completion();
        let job = Job {
            storage: self.storage.clone(),
            _slot: slot,
            tenant: self.connections[&connection].0,
            completed: Some(done),
            cancelled,
        };
        let _ = reply.send(Ok(Claim { target, job }));
        Ok(())
    }
}

impl Gateway {
    async fn claim(
        &self,
        tenant: TenantId,
        token: &str,
        upload_size: Option<u64>,
    ) -> io::Result<Claim> {
        let denied = io::ErrorKind::PermissionDenied;
        let (owner, secret) = token.split_once('.').ok_or(denied)?;
        let mut key = [0; 32];
        hex::decode_to_slice(secret, &mut key).map_err(|_| denied)?;
        let sender = self
            .owners
            .get(owner.parse::<usize>().map_err(|_| denied)?)
            .ok_or(denied)?;
        let (reply, rx) = oneshot::channel();
        sender
            .send(Inbox::Transfer(Box::new(Event {
                tenant,
                key: Sha256::digest(key).into(),
                upload_size,
                reply,
            })))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        rx.await.map_err(|_| io::ErrorKind::BrokenPipe)?
    }

    pub async fn upload(&self, tenant: TenantId, token: &str, size: u64) -> io::Result<Upload> {
        let Claim { target, mut job } = self.claim(tenant, token, Some(size)).await?;
        let Reply::UploadTarget(target) = target else {
            unreachable!()
        };
        let (upload, bucket) = *target;
        let file = job.run(assets::temporary_file()).await?;
        Ok(Upload {
            job,
            file,
            remaining: size,
            upload,
            bucket,
            digest: Sha256::new(),
        })
    }

    pub async fn download(&self, tenant: TenantId, token: &str) -> io::Result<Download> {
        let Claim { target, mut job } = self.claim(tenant, token, None).await?;
        let Reply::Asset(asset) = target else {
            unreachable!()
        };
        let store = job.storage.clone();
        let tenant = job.tenant;
        let remaining = asset.0.unredacted.size_bytes;
        let file = job
            .run(store.verified_file(tenant, &asset.0, asset.1.as_ref()))
            .await?;
        Ok(Download {
            file,
            job: Some(job),
            remaining,
        })
    }
}

#[derive(Debug)]
pub struct Upload {
    job: Job,
    file: File,
    remaining: u64,
    upload: engine::assets::Upload,
    bucket: Option<assets::Bucket>,
    digest: Sha256,
}

impl Upload {
    /// Interrupt a wait on a slow HTTP sender when the exchange ends.
    pub async fn cancelled(&mut self) {
        let _ = (&mut self.job.cancelled).await;
    }

    pub async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.job.active()?;
        if bytes.len() as u64 > self.remaining {
            return Err(io::ErrorKind::InvalidData.into());
        }
        for slice in bytes.chunks(CHUNK) {
            self.file.write_all(slice).await?;
            self.digest.update(slice);
            self.remaining -= slice.len() as u64;
        }
        Ok(())
    }
    pub async fn finish(mut self) -> io::Result<()> {
        if self.remaining != 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.file.flush().await?;
        let file = self.file;
        let sha = self.digest.finalize().into();
        let tenant = self.job.tenant;
        let store = self.job.storage.clone();
        let keep = self.upload.keep_local();
        let stored = self
            .job
            .run(store.store_file(tenant, file, sha, self.bucket.as_ref(), keep))
            .await?;
        self.job.complete(Step::Call(
            Request::RegisterAsset(self.upload, stored),
            None,
        ));
        Ok(())
    }
}

#[derive(Debug)]
pub struct Download {
    file: File,
    job: Option<Job>,
    remaining: u64,
}
impl Download {
    pub fn remaining(&self) -> u64 {
        self.remaining
    }
    pub async fn next_chunk(&mut self) -> io::Result<Option<bytes::Bytes>> {
        let Some(job) = self.job.as_mut() else {
            return Ok(None);
        };
        job.active()?;
        let mut data = vec![0; self.remaining.min(CHUNK as u64) as usize];
        self.file.read_exact(&mut data).await?;
        self.remaining -= data.len() as u64;
        if self.remaining == 0 {
            self.job.take().unwrap().complete(Step::Reply(Reply::Done));
        }
        Ok((!data.is_empty()).then(|| data.into()))
    }
}
