//! Local worker observability. One SQLite writer owns the import cursors,
//! open rows and immutable chunks. No database guard crosses an await.
use client::{ClusterClient, cluster::ReverseRequest, msg, payload::*};
use rusqlite::Connection;
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

mod archive;
mod logs;
mod metrics;
mod prepare;

#[derive(Debug, Clone)]
pub struct Store {
    db: Arc<Mutex<Connection>>,
    node: u64,
    logs: PathBuf,
    build: PathBuf,
    builds: Arc<Mutex<prepare::Builds>>,
}

fn error(e: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::other(e)
}

impl Store {
    pub fn open(data_dir: &Path, node: u64) -> io::Result<Self> {
        let db = Connection::open(data_dir.join("observations.sqlite")).map_err(error)?;
        db.execute_batch("
            PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS instances(id INTEGER PRIMARY KEY, deployment INTEGER, version INTEGER, ordinal INTEGER);
            CREATE TABLE IF NOT EXISTS cursor(path TEXT PRIMARY KEY, offset INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS observations(
                kind INTEGER NOT NULL, deployment INTEGER NOT NULL, time INTEGER NOT NULL,
                data BLOB NOT NULL);
            CREATE INDEX IF NOT EXISTS by_source ON observations(kind,deployment,time);
            CREATE TABLE IF NOT EXISTS chunks(
                seq INTEGER PRIMARY KEY AUTOINCREMENT, kind INTEGER NOT NULL,
                deployment INTEGER NOT NULL, day INTEGER NOT NULL, start INTEGER NOT NULL,
                end INTEGER NOT NULL, rows INTEGER NOT NULL, sha BLOB NOT NULL, data BLOB NOT NULL);
            CREATE INDEX IF NOT EXISTS by_day ON chunks(day,kind,deployment);
        ").map_err(error)?;
        let sibling = |ext: &str| {
            let mut name = data_dir.as_os_str().to_owned();
            name.push(ext);
            PathBuf::from(name)
        };
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            node,
            logs: sibling("-run-logs"),
            build: sibling("-build-logs"),
            builds: Default::default(),
        })
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection, &Store) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let store = self.clone();
        tokio::task::spawn_blocking(move || work(&mut store.db.lock().unwrap(), &store)).await?
    }

    pub fn instance(&self, id: u64, deployment: u64, version: u32, ordinal: u32) -> io::Result<()> {
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT OR IGNORE INTO instances VALUES(?,?,?,?)",
                rusqlite::params![id, deployment, version, ordinal],
            )
            .map_err(error)?;
        Ok(())
    }

    pub async fn ingest(&self, kind: &str, data: Value) -> io::Result<()> {
        let kind = match kind {
            "metrics" => 2,
            "node_metrics" => 3,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        self.run(move |db, _| metrics::insert(db, kind, data)).await
    }

    pub async fn respond(&self, req: ReverseRequest) -> io::Result<()> {
        let failure = |e: io::Error| {
            eprintln!("Observation query failed: {e}");
            Failure {
                reason: Reason::Unavailable,
                detail: "observation unavailable".into(),
            }
        };
        match req {
            ReverseRequest::Contribute(..) | ReverseRequest::Transfer(..) => {
                unreachable!("handled by the worker custodian")
            }
            ReverseRequest::Logs(q, r) => {
                let result = self
                    .run(move |db, s| {
                        logs::import(db, &s.logs)?;
                        logs::query(db, s.node, q)
                    })
                    .await;
                r.send(match result {
                    Ok(v) => msg::QueryLogs::Result(v),
                    Err(e) => msg::QueryLogs::Refused(failure(e)),
                })
                .map_err(error)
            }
            ReverseRequest::Metrics(q, r) => {
                let result = self.run(move |db, s| metrics::query(db, s.node, q)).await;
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
        let mut through = 0;
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(30));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            if let Err(e) = archive::sync(self, client, &mut through).await {
                eprintln!("Worker archive sync failed: {e}");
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
mod tests;
