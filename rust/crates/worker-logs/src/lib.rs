//! The index shares the worker MatDB. Each query holds a read lock across
//! the handoff from committed files to the remaining WAL suffix.
use client::{ClusterClient, cluster::ReverseRequest, msg, payload::*};
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use worker_store::{Batch, Shared, series::*};

mod archive;
mod column;
mod disk;
mod logs;
mod metrics;
mod prepare;
pub use prepare::Activity;
pub mod system;

#[derive(Debug, Clone)]
pub struct Store {
    shared: Shared,
    log_gate: Arc<std::sync::RwLock<()>>,
    spools: Arc<logs::spool::Spools>,
    metric_gate: Arc<std::sync::RwLock<()>>,
    metrics: PathBuf,
    archive: PathBuf,
    node: u64,
    logs: PathBuf,
    build: PathBuf,
    builds: Arc<Mutex<prepare::Builds>>,
}

fn error(e: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::other(e)
}

impl Store {
    fn remember(
        &self,
        tx: &mut Batch,
        id: u64,
        deployment: u64,
        version: u32,
        ordinal: u32,
    ) -> io::Result<()> {
        let key = id.to_be_bytes();
        if tx.get(&self.shared, INSTANCES, &key)?.is_none() {
            tx.put(
                INSTANCES,
                key,
                serde_json::to_vec(&(deployment, version, ordinal))?,
            );
        }
        Ok(())
    }

    #[cfg(test)]
    fn open(data_dir: &Path, node: u64) -> io::Result<Self> {
        Self::new(data_dir, node, Shared::open(data_dir, node)?)
    }

    pub fn new(data_dir: &Path, node: u64, shared: Shared) -> io::Result<Self> {
        let sibling = |ext: &str| {
            let mut name = data_dir.as_os_str().to_owned();
            name.push(ext);
            PathBuf::from(name)
        };
        let store = Self {
            shared,
            log_gate: Default::default(),
            spools: Default::default(),
            metric_gate: Default::default(),
            metrics: sibling("-metrics"),
            archive: sibling("-log-archive"),
            node,
            logs: sibling("-run-logs"),
            build: sibling("-build-logs"),
            builds: Default::default(),
        };
        logs::collector::recover(&store)?;
        metrics::Table::Run.open(&store)?;
        metrics::Table::Node.open(&store)?;
        Ok(store)
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Store) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let store = self.clone();
        tokio::task::spawn_blocking(move || work(&store)).await?
    }

    /// Keep collecting while the cluster connection is down or waiting for S3.
    pub async fn maintain(&self) {
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(30));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            if let Err(e) = self.run(|s| archive::maintain(s, now_ms())).await {
                log::warn!(target: "opendeploy", "Worker storage maintenance failed: {e}");
            }
            if let Err(e) = self.run(logs::spool::refresh).await {
                log::warn!(target: "opendeploy", "Live log index refresh failed: {e}");
            }
            if let Err(e) = self.run(logs::scan::backfill).await {
                log::warn!(target: "opendeploy", "Log summary backfill failed: {e}");
            }
        }
    }

    pub fn instance(&self, id: u64, deployment: u64, version: u32, ordinal: u32) -> io::Result<()> {
        let mut tx = Batch::default();
        self.remember(&mut tx, id, deployment, version, ordinal)?;
        self.shared.commit(tx)
    }

    pub async fn ingest(&self, kind: &str, data: Value) -> io::Result<()> {
        let kind = match kind {
            "metrics" => metrics::Table::Run,
            "node_metrics" => metrics::Table::Node,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        self.run(move |s| {
            let _guard = s.metric_gate.write().unwrap();
            metrics::insert(s, kind, data)
        })
        .await
    }

    pub async fn respond(&self, req: ReverseRequest) -> io::Result<()> {
        let failure = |e: io::Error| {
            log::warn!(target: "opendeploy", "Observation query failed: {e}");
            Failure {
                reason: Reason::Unavailable,
                detail: "observation unavailable".into(),
            }
        };
        match req {
            ReverseRequest::Contribute(..)
            | ReverseRequest::Transfer(..)
            | ReverseRequest::Rewrap(..)
            | ReverseRequest::Rewrapped(..) => {
                unreachable!("handled by the worker custodian")
            }
            ReverseRequest::Logs(q, r) => {
                let result = self
                    .run(move |s| {
                        let compression = q.accept_compression;
                        let rows = {
                            let _guard = s.log_gate.read().unwrap();
                            logs::query(s, q)?
                        };
                        client::logs::reply(rows, compression)
                    })
                    .await;
                r.send(match result {
                    Ok(reply) => reply,
                    Err(e) => msg::QueryLogs::Refused(failure(e)),
                })
                .map_err(error)
            }
            ReverseRequest::Metrics(q, r) => {
                let result = self
                    .run(move |s| {
                        let _guard = s.metric_gate.read().unwrap();
                        metrics::query(s, q)
                    })
                    .await;
                r.send(match result {
                    Ok(v) => msg::QueryMetrics::Result(v),
                    Err(e) => msg::QueryMetrics::Refused(failure(e)),
                })
                .map_err(error)
            }
            ReverseRequest::PrepareOutput(v, r) => {
                let result = self
                    .output(
                        v,
                        |bytes| {
                            r.send(msg::ClusterPrepareOutput::Chunk(bytes))
                                .map_err(error)
                        },
                        || r.is_closed(),
                    )
                    .await;
                r.send(match result {
                    Ok(()) => msg::ClusterPrepareOutput::Finished(Empty {}),
                    Err(e) => msg::ClusterPrepareOutput::Failed(failure(e)),
                })
                .map_err(error)
            }
        }
    }

    /// Each connection starts by reporting the complete inventory. After
    /// that report only days changed by a new immutable chunk.
    pub async fn archive(&self, client: &ClusterClient) {
        let mut through = None;
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(30));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            if let Err(e) = archive::sync(self, client, &mut through).await {
                log::warn!(target: "opendeploy", "Worker archive sync failed: {e}");
            }
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[cfg(test)]
mod cross;
#[cfg(test)]
mod tests;
