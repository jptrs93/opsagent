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
                    let key = format!(
                        "{}/{}/{}",
                        hex::encode(tenant),
                        node,
                        hex::encode(expected.sha256)
                    );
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
