//! One owner per physical log. Notifications carry no data. Only the
//! confirmed contiguous coverage determines where an upload starts.
mod object;
mod restore;
mod store;

use blocklog::Physical;
use object::{Destination, Part};
pub use restore::{Selection, restore, restore_with};
use std::{
    io,
    sync::Arc,
    time::{Duration, SystemTime},
};
pub use store::{Directory, Store};
use tokio::{
    runtime::Handle,
    sync::watch,
    task::{self, JoinHandle, JoinSet},
    time::{Instant, sleep, sleep_until},
};

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub fn prefix(id: [u8; 16]) -> String {
    format!("physical-v1/{}/", hex::encode(id))
}

#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// One new upload credit each interval, capped at burst.
    pub refill: Duration,
    pub burst: u32,
    pub upload_bytes: u64,
    pub compact_count: usize,
    pub compact_bytes: u64,
    pub retry: Duration,
    pub reconcile: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            refill: Duration::from_secs(5),
            burst: 2,
            upload_bytes: 16 << 20,
            compact_count: 20,
            compact_bytes: 128 << 20,
            retry: Duration::from_secs(5),
            reconcile: Duration::from_secs(3600),
        }
    }
}

/// One credit costs one refill interval. Preserve fractional credits and
/// cap accumulated idle time, including time spent waiting on the bucket.
struct Budget {
    last: Instant,
    credit: Duration,
}

impl Budget {
    fn next(&mut self, policy: &Policy) -> Instant {
        let now = Instant::now();
        self.credit = self
            .credit
            .saturating_add(now - self.last)
            .min(policy.refill * policy.burst);
        self.last = now;
        now + policy.refill.saturating_sub(self.credit)
    }
}

#[derive(Clone, Debug)]
pub enum Config {
    Disabled,
    Enabled(Arc<dyn Store>),
    Unavailable(String),
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub configured: bool,
    pub running: bool,
    pub durable: u64,
    pub uploaded: u64,
    pub files: usize,
    pub last_upload: Option<SystemTime>,
    pub last_compaction: Option<SystemTime>,
    pub upload_error: Option<String>,
    pub compaction_error: Option<String>,
}

#[derive(Debug)]
pub struct Service {
    log: Arc<Physical>,
    pub config: watch::Sender<Config>,
    pub updates: watch::Receiver<Status>,
    task: JoinHandle<()>,
}

impl Service {
    pub fn start(
        handle: &Handle,
        log: Arc<Physical>,
        policy: Policy,
        initial: Config,
    ) -> io::Result<Self> {
        if policy.burst == 0
            || policy.refill.is_zero()
            || policy.refill.checked_mul(policy.burst).is_none()
            || policy.upload_bytes == 0
            || policy.compact_count < 2
            || policy.compact_bytes == 0
            || policy.retry.is_zero()
            || policy.reconcile.is_zero()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid backup policy",
            ));
        }
        let (config, mut changes) = watch::channel(initial);
        let (status, updates) = watch::channel(Status::default());
        let source = log.clone();
        let task = handle.spawn(async move {
            let mut budget = Budget {
                last: Instant::now(),
                credit: policy.refill * policy.burst,
            };
            loop {
                let config = changes.borrow_and_update().clone();
                let mut current = Status::default();
                match config {
                    Config::Disabled => (),
                    Config::Unavailable(error) => {
                        current.configured = true;
                        current.upload_error = Some(error);
                    }
                    Config::Enabled(store) => {
                        current.configured = true;
                        current.running = true;
                        let destination = Destination { store, prefix: prefix(source.id) };
                        // Reconfiguration cancels the old upload and drops its
                        // compaction set before listing the new destination.
                        tokio::select! {
                            biased;
                            changed = changes.changed() => {
                                if changed.is_err() { break; }
                                continue;
                            }
                            _ = run(&source, destination, &policy, &mut budget, &status, current) => unreachable!(),
                        }
                    }
                }
                status.send_replace(current);
                if changes.changed().await.is_err() { break; }
            }
        });
        Ok(Self {
            log,
            config,
            updates,
            task,
        })
    }

    pub fn status(&self) -> Status {
        let mut status = self.updates.borrow().clone();
        status.durable = self.log.durable();
        status
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}

enum Work {
    Compact(Vec<Part>),
    Cleanup(Vec<(Part, Part)>),
}

impl Work {
    async fn execute(self, dest: Destination) -> io::Result<Option<(Vec<Part>, Part)>> {
        match self {
            Self::Compact(inputs) => {
                let replacement = dest.compact(&inputs).await?;
                Ok(Some((inputs, replacement)))
            }
            Self::Cleanup(mut redundant) => {
                redundant.sort_by_key(|(p, _)| p.span.start);
                let mut checked = None;
                for (replacement, old) in redundant {
                    if checked.as_ref() != Some(&replacement) {
                        dest.download(&replacement).await?;
                        checked = Some(replacement);
                    }
                    dest.store
                        .delete(&format!("{}{}", dest.prefix, old.name()))
                        .await?;
                }
                Ok(None)
            }
        }
    }
}

async fn upload(
    log: Arc<Physical>,
    dest: &Destination,
    start: u64,
    bytes: u64,
) -> io::Result<Part> {
    let (part, data) = task::spawn_blocking(move || {
        let span = log.range(start, bytes)?;
        let data = log.read(span)?;
        blocklog::validate_groups(&data)?;
        io::Result::Ok((Part::raw(span, &data), data))
    })
    .await??;
    dest.upload(&part, data).await?;
    Ok(part)
}

async fn run(
    log: &Arc<Physical>,
    dest: Destination,
    policy: &Policy,
    budget: &mut Budget,
    updates: &watch::Sender<Status>,
    mut status: Status,
) {
    let mut known = Default::default();
    let mut maintenance = JoinSet::new();
    let mut retry_upload = Instant::now();
    let mut retry_work = Instant::now();
    loop {
        status.durable = log.durable();
        updates.send_replace(status.clone());
        let mut inventory = match dest
            .inventory(log.clone(), std::mem::take(&mut known))
            .await
        {
            Ok(inv) => inv,
            Err(e) => {
                status.upload_error = Some(e.to_string());
                updates.send_replace(status.clone());
                sleep(policy.retry).await;
                continue;
            }
        };
        status.upload_error = None;
        let reconcile = Instant::now() + policy.reconcile;
        loop {
            let now = Instant::now();
            if maintenance.is_empty() {
                if now >= reconcile {
                    known = inventory.parts;
                    break;
                }
                if now >= retry_work {
                    let work = if inventory.redundant.is_empty() {
                        inventory.plan(policy).map(Work::Compact)
                    } else {
                        Some(Work::Cleanup(inventory.redundant.clone()))
                    };
                    if let Some(work) = work {
                        maintenance.spawn(work.execute(dest.clone()));
                    }
                }
            }
            status.files = inventory.parts.len() + inventory.redundant.len();
            status.uploaded = inventory.through;
            status.durable = log.durable();
            updates.send_replace(status.clone());
            let behind = inventory.through < status.durable;
            let due = budget.next(policy).max(retry_upload);
            tokio::select! {
                biased;
                Some(result) = maintenance.join_next(), if !maintenance.is_empty() => {
                    match result.map_err(io::Error::other).and_then(|v| v) {
                        Ok(Some((inputs, replacement))) => {
                            for old in inputs {
                                inventory.parts.remove(&old.span.start);
                                inventory.redundant.push((replacement.clone(), old));
                            }
                            inventory.insert(replacement);
                            status.last_compaction = Some(SystemTime::now());
                            status.compaction_error = None;
                        }
                        Ok(None) => {
                            inventory.redundant.clear();
                            status.compaction_error = None;
                        }
                        Err(e) => {
                            status.compaction_error = Some(e.to_string());
                            retry_work = Instant::now() + policy.retry;
                        }
                    }
                }
                _ = sleep_until(due), if behind => {
                    budget.next(policy);
                    budget.credit -= policy.refill;
                    let bytes = inventory.budget(policy.upload_bytes);
                    match upload(log.clone(), &dest, inventory.through, bytes).await {
                        Ok(part) => {
                            inventory.insert(part);
                            status.upload_error = None;
                            status.last_upload = Some(SystemTime::now());
                        }
                        Err(e) => {
                            status.upload_error = Some(e.to_string());
                            retry_upload = Instant::now() + policy.retry;
                        }
                    }
                }
                _ = log.changed(), if !behind => (),
                _ = sleep_until(retry_work), if maintenance.is_empty() && retry_work > now => (),
                _ = sleep_until(reconcile), if maintenance.is_empty() => (),
            }
        }
    }
}

#[cfg(test)]
mod tests;
