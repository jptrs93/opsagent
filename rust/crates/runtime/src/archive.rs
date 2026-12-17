//! Object metadata checks run asynchronously on the shared Tokio runtime.
//! Both paths confirm verified rows through the same primary-authored write.
use crate::{
    Reply, Request,
    node::Call,
    services::{Dispatch, Step, Task},
};
pub use ::application::archive::{Destination, Memory, Object, Target};
pub use ::application::assets::ArchiveBucket;
pub use engine::archive::{Chunk, ChunkRef, Inventory, Kind, Summary, SyncCounts, WorkRequest};
use engine::{Error, Result};

#[derive(Debug)]
pub struct Upload {
    pub chunk: Chunk,
    pub destination: Destination,
}
#[derive(Debug, Default)]
pub struct UploadWork {
    pub uploads: Vec<Upload>,
    pub archived: u32,
}
#[derive(Debug)]
pub(super) enum Action {
    Status,
    Assign(u64),
    Check(u64),
    Finish(Option<Vec<Upload>>),
}
fn finish(uploads: Option<Vec<Upload>>, archived: u32) -> Step {
    Step::Reply(match uploads {
        Some(uploads) => Reply::ChunksUploadWork(UploadWork { uploads, archived }),
        None => Reply::ChunksUploaded(archived),
    })
}
impl Action {
    pub(super) fn start(self, dispatch: &Dispatch<'_>, reply: Reply) -> Result<Step> {
        let (node, mut uploads, chunks) = match (self, reply) {
            (Self::Status, Reply::ArchiveStatus(mut summary)) => {
                summary.enabled &= dispatch.services.archives.contains_key(&dispatch.tenant);
                return Ok(Step::Reply(Reply::ArchiveStatus(summary)));
            }
            (Self::Finish(uploads), Reply::ChunksUploaded(count)) => {
                return Ok(finish(uploads, count));
            }
            (Self::Assign(node), Reply::Candidates(rows)) => (node, Some(Vec::new()), rows),
            (Self::Check(node), Reply::Candidates(rows)) => (node, None, rows),
            _ => unreachable!(),
        };
        let Some((version, chunks)) = chunks else {
            return Ok(finish(uploads, 0));
        };
        let tenant = dispatch.tenant;
        let Some(store) = dispatch.services.archives.get(&tenant).cloned() else {
            return Ok(finish(uploads, 0));
        };
        if chunks.is_empty() {
            return Ok(finish(uploads, 0));
        }
        dispatch
            .executor
            .async_provider(dispatch.completion(), async move {
                let mut present = vec![];
                for c in chunks {
                    let expected = Object {
                        size: c.size(),
                        sha256: c.digest(),
                    };
                    let key = object_key(&c)?;
                    if c.location().archive.is_some()
                        || store
                            .head(&key)
                            .await
                            .map_err(|_| Error::Unavailable)?
                            .as_ref()
                            == Some(&expected)
                    {
                        present.push(c);
                    } else if let Some(out) = uploads.as_mut() {
                        let destination = store
                            .presign_put(&key, &expected)
                            .map_err(|_| Error::Unavailable)?;
                        out.push(Upload {
                            chunk: c,
                            destination,
                        });
                    }
                }
                if present.is_empty() {
                    return Ok(finish(uploads, 0));
                }
                Ok(Step::Call(
                    Request::Node(Call::confirm(node, version, present)),
                    Some(Task::Archive(Self::Finish(uploads))),
                ))
            })
            .map_err(|_| Error::Busy)?;
        Ok(Step::Submitted)
    }
}

// The configured archive prefix belongs to one cluster. Keep the suffix
// identical to the worker's relative path, including log times in ms.
fn object_key(chunk: &Chunk) -> Result<String> {
    let date = |day: u32| -> Result<String> {
        let t = time::OffsetDateTime::from_unix_timestamp(i64::from(day) * 86400)
            .map_err(|_| Error::Request("invalid chunk day"))?;
        Ok(format!(
            "{:04}{:02}{:02}",
            t.year(),
            t.month() as u8,
            t.day()
        ))
    };
    Ok(match chunk {
        Chunk::Log(c) => {
            let r = &c.unredacted;
            format!(
                "logs/{}/{}/L{}_{}-{}_n{}_{}.parquet",
                r.deployment_id,
                date(r.day)?,
                r.level,
                r.min_time / 1_000_000,
                r.max_time / 1_000_000,
                r.node_id,
                r.seq
            )
        }
        Chunk::Deployment(c) => {
            let r = &c.unredacted;
            format!(
                "metrics/{}/d{}_n{}_{}.parquet",
                date(r.day)?,
                r.deployment_id,
                r.node_id,
                r.seq.0
            )
        }
        Chunk::Node(c) => {
            let r = &c.unredacted;
            format!(
                "metrics/node/{}/n{}_{}.parquet",
                date(r.day)?,
                r.node_id,
                r.seq.0
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::entities::{core::PositiveU32, reported::*};

    #[test]
    fn keys_use_utc_days_and_log_bounds_in_milliseconds() -> Result<()> {
        let location = ChunkLocation {
            local: true,
            archive: None,
        };
        let log = LogicalLogChunk {
            id: 0,
            node_id: 7,
            deployment_id: 42,
            day: 1,
            level: 2,
            seq: 4,
            min_time: 86_400_123_000_001,
            max_time: 86_400_124_999_999,
            row_count: ChunkRows(2),
            size_bytes: ChunkBytes(1),
            sha256: [1; 32],
            location: location.clone(),
        };
        let run = LogicalDeploymentMetricsChunk {
            id: 0,
            node_id: 7,
            deployment_id: 42,
            day: 1,
            seq: PositiveU32(3),
            min_time: 86_400_123,
            max_time: 86_400_124,
            row_count: ChunkRows(2),
            size_bytes: ChunkBytes(1),
            sha256: [2; 32],
            location: location.clone(),
        };
        let node = LogicalNodeMetricsChunk {
            id: 0,
            node_id: 7,
            day: 1,
            seq: PositiveU32(5),
            min_time: 86_400_123,
            max_time: 86_400_124,
            row_count: ChunkRows(2),
            size_bytes: ChunkBytes(1),
            sha256: [3; 32],
            location,
        };
        assert_eq!(
            object_key(&Chunk::Log(log.into()))?,
            "logs/42/19700102/L2_86400123-86400124_n7_4.parquet"
        );
        assert_eq!(
            object_key(&Chunk::Deployment(run.into()))?,
            "metrics/19700102/d42_n7_3.parquet"
        );
        assert_eq!(
            object_key(&Chunk::Node(node.into()))?,
            "metrics/node/19700102/n7_5.parquet"
        );
        Ok(())
    }
}
