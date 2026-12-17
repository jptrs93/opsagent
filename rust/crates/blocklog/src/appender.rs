use crate::{Log, Reader, Record, TenantId, frame};
use smallvec::SmallVec;
use std::{
    collections::HashMap,
    io,
    sync::Arc,
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};

// Leave a vector for the outer header on macOS and Linux.
pub(crate) const MAX_RECORDS: usize = 1023;

#[derive(Debug)]
pub struct Durable {
    pub tenant: TenantId,
    pub seq: u64,
}

// The single-tenant case needs no heap allocation for the batch.
type Batch = SmallVec<[Durable; 1]>;

/// One notice queue per committer. Both receive paths consume the same
/// batch in log order, including when shutdown follows a nonblocking read.
#[derive(Debug)]
pub struct Notices {
    sender: Arc<Sender<Batch>>,
    receiver: Receiver<Batch>,
    current: smallvec::IntoIter<[Durable; 1]>,
}

impl Default for Notices {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            sender: Arc::new(sender),
            receiver,
            current: Batch::new().into_iter(),
        }
    }
}

impl Notices {
    pub fn try_recv(&mut self) -> Option<Durable> {
        if self.current.len() == 0 {
            self.current = self.receiver.try_recv().ok()?.into_iter();
        }
        self.current.next()
    }

    /// The caller has at least one outstanding submission.
    pub fn recv(&mut self) -> Durable {
        if self.current.len() == 0 {
            self.current = self.receiver.recv().unwrap().into_iter();
        }
        self.current.next().unwrap()
    }
}

#[derive(Debug)]
struct Submission {
    record: Record,
    notify: Arc<Sender<Batch>>,
    thread: thread::Thread,
}

#[derive(Debug, Clone)]
pub struct Appender {
    queue: Sender<Submission>,
    pub reader: Reader,
}

impl Log {
    /// Drop all appender handles, then join the thread to drain and shut down.
    pub fn start(self, group_bytes: usize) -> io::Result<(Appender, JoinHandle<()>)> {
        let (queue, requests) = mpsc::channel();
        let appender = Appender {
            queue,
            reader: self.reader(),
        };
        let thread = thread::Builder::new()
            .name("block-log".into())
            .spawn(move || {
                if let Err(error) = run(requests, group_bytes, self) {
                    // The outcome of an append is unknown. No tenant may continue
                    // with a different view of this shared log.
                    let message = format!("fatal block log error, recovery required: {error}");
                    if log::log_enabled!(target: "opendeploy", log::Level::Error) {
                        log::error!(target: "opendeploy", "{message}");
                    } else {
                        eprintln!("{message}");
                    }
                    std::process::abort();
                }
            })?;
        Ok((appender, thread))
    }
}

impl Appender {
    pub fn submit(&self, record: Record, notices: &Notices) -> io::Result<()> {
        self.queue
            .send(Submission {
                record,
                notify: notices.sender.clone(),
                thread: thread::current(),
            })
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "block log stopped"))
    }
}

fn run(requests: Receiver<Submission>, limit: usize, mut log: Log) -> io::Result<()> {
    let mut next = None;
    let mut records = Vec::new();
    let mut batches = HashMap::new();
    while let Some(first) = next.take().or_else(|| requests.recv().ok()) {
        let mut bytes = frame::GROUP_BASE;
        let mut job = first;
        loop {
            bytes += job.record.group_bytes();
            if bytes > limit && !records.is_empty() {
                next = Some(job);
                break;
            }
            // The map holds the Arc for the whole group. Two committers
            // can submit on the same thread with independent queues.
            let destination = Arc::as_ptr(&job.notify);
            let (_, _, batch) = batches
                .entry(destination)
                .or_insert_with(|| (job.notify, job.thread, Batch::new()));
            batch.push(Durable {
                tenant: job.record.tenant,
                seq: job.record.seq,
            });
            records.push(job.record);
            if records.len() == MAX_RECORDS || bytes >= limit {
                break;
            }
            let Ok(more) = requests.try_recv() else { break };
            job = more;
        }
        log.append(&records)?;
        records.clear();
        for (_, (tx, thread, batch)) in batches.drain() {
            // A stopped reader can recover from the log on its next start.
            if tx.send(batch).is_ok() {
                thread.unpark();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Dir, record};

    #[test]
    fn failed_group_has_no_durable_notices() -> io::Result<()> {
        let dir = Dir::new();
        let mut log = Log::open(&dir.0, 4096)?;
        log.file = std::sync::Arc::new(std::fs::File::open(crate::chunk_path(&dir.0, 1))?);
        let (queue, requests) = mpsc::channel();
        let appender = Appender {
            queue,
            reader: log.reader(),
        };
        let notices = Notices::default();
        appender.submit(record(1, 1), &notices)?;
        appender.submit(record(2, 1), &notices)?;
        drop(appender);
        assert!(run(requests, 4096, log).is_err());
        assert!(notices.receiver.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn one_ordered_batch_per_committer_even_on_the_same_thread() -> io::Result<()> {
        let dir = Dir::new();
        let log = Log::open(&dir.0, 4096)?;
        let (queue, requests) = mpsc::channel();
        let appender = Appender {
            queue,
            reader: log.reader(),
        };
        let mut a = Notices::default();
        let b = Notices::default();
        for (tenant, dest) in [(1, &a), (2, &b), (3, &a), (4, &b)] {
            appender.submit(record(tenant, 1), dest)?;
        }
        drop(appender);
        run(requests, 4096, log)?;

        // Switch from normal polling to the shutdown path mid-batch.
        assert_eq!(a.try_recv().unwrap().tenant, [1; 32]);
        assert!(a.receiver.try_recv().is_err());
        assert_eq!(a.recv().tenant, [3; 32]);
        assert!(a.try_recv().is_none());
        let batch = b.receiver.try_recv().unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].tenant, [2; 32]);
        assert_eq!(batch[1].tenant, [4; 32]);
        assert!(b.receiver.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn greedy_groups_obey_the_byte_limit_without_reordering_the_overflow() -> io::Result<()> {
        let dir = Dir::new();
        let log = Log::open(&dir.0, 1)?;
        let (queue, requests) = mpsc::channel();
        let appender = Appender {
            queue,
            reader: log.reader(),
        };
        let notices = Notices::default();
        let limit = frame::GROUP_BASE + record(1, 1).group_bytes() * 2;
        for n in 1..=5 {
            appender.submit(record(n, 1), &notices)?;
        }
        assert!(notices.receiver.try_recv().is_err());
        let reader = appender.reader.clone();
        drop(appender);
        run(requests, limit, log)?;
        let mut expected = 1;
        for count in [2, 2, 1] {
            let batch = notices.receiver.try_recv().unwrap();
            assert_eq!(batch.len(), count);
            for notice in batch {
                assert_eq!(notice.tenant, [expected; 32]);
                assert_eq!(
                    reader.get(notice.tenant, notice.seq)?.payload(),
                    [expected, 1]
                );
                expected += 1;
            }
        }
        assert!(notices.receiver.try_recv().is_err());
        for chunk in 1..=2 {
            assert_eq!(
                std::fs::metadata(crate::chunk_path(&dir.0, chunk))?.len(),
                limit as u64
            );
        }
        assert!(crate::chunk_path(&dir.0, 3).exists());
        assert!(!crate::chunk_path(&dir.0, 4).exists());
        Ok(())
    }
}
