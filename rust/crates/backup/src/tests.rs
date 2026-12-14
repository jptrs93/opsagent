use super::*;
use async_trait::async_trait;
use blocklog::{Log, Record};
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tempfile::tempdir;
use tokio::{
    sync::Notify,
    time::{advance, timeout},
};

fn record(id: u8, n: u64) -> Record {
    Record::encode([id; 32], n, 0, |out| out.extend_from_slice(&[id, n as u8])).unwrap()
}

#[derive(Default, Debug)]
struct Bucket {
    objects: Mutex<BTreeMap<String, Vec<u8>>>,
    fail: AtomicBool,
    puts: AtomicUsize,
    hold_compaction: AtomicBool,
    corrupt_download: AtomicBool,
    compacting: Notify,
    resume: Notify,
}

#[async_trait]
impl Store for Bucket {
    async fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        Ok(self
            .objects
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect())
    }
    async fn put(&self, key: &str, data: Vec<u8>) -> io::Result<()> {
        self.puts.fetch_add(1, Ordering::Relaxed);
        if self.fail.swap(false, Ordering::Relaxed) {
            return Err(io::Error::other("offline"));
        }
        if key.ends_with(".gz") && self.hold_compaction.load(Ordering::Relaxed) {
            self.compacting.notify_one();
            self.resume.notified().await;
        }
        self.objects.lock().unwrap().insert(key.to_owned(), data);
        Ok(())
    }
    async fn get(&self, key: &str) -> io::Result<Vec<u8>> {
        if key.ends_with(".gz") && self.corrupt_download.swap(false, Ordering::Relaxed) {
            return Ok(vec![0]);
        }
        self.objects
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or(io::ErrorKind::NotFound.into())
    }
    async fn delete(&self, key: &str) -> io::Result<()> {
        self.objects.lock().unwrap().remove(key);
        Ok(())
    }
}

fn serve(log: &Log, policy: Policy, bucket: Arc<dyn Store>) -> Service {
    Service::start(
        &Handle::current(),
        log.reader().physical.clone(),
        policy,
        Config::Enabled(bucket),
    )
    .unwrap()
}

async fn wait(service: &Service, f: impl Fn(&Status) -> bool) {
    let mut status = service.updates.clone();
    timeout(Duration::from_secs(10), status.wait_for(f))
        .await
        .unwrap_or_else(|_| panic!("timed out: {:?}", service.status()))
        .unwrap();
}

// Keep simulated time fixed even while a blocking file read is scheduled.
async fn spin(service: &Service, f: impl Fn(&Status) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !f(&service.status()) {
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            service.status()
        );
        task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn idle_burst_and_rate_limited_tail_without_another_notification() -> io::Result<()> {
    let dir = tempdir()?;
    let mut log = Log::open(dir.path(), 4096)?;
    let bucket = Arc::new(Bucket::default());
    let service = serve(&log, Policy::default(), bucket.clone());
    for n in 1..=2 {
        log.append(&[record(1, n)])?;
        spin(&service, |s| s.uploaded == log.reader().physical.durable()).await;
    }
    for n in 3..=12 {
        log.append(&[record(1, n)])?;
    }
    advance(Duration::from_millis(4999)).await;
    for _ in 0..20 {
        task::yield_now().await;
    }
    assert_eq!(bucket.puts.load(Ordering::Relaxed), 2);
    advance(Duration::from_millis(1)).await;
    spin(&service, |s| s.uploaded == log.reader().physical.durable()).await;
    assert_eq!(bucket.puts.load(Ordering::Relaxed), 3);
    advance(Duration::from_secs(30)).await;
    for n in 13..=14 {
        log.append(&[record(1, n)])?;
        spin(&service, |s| s.uploaded == log.reader().physical.durable()).await;
    }
    assert_eq!(bucket.puts.load(Ordering::Relaxed), 5);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_failed_attempt_retries_on_a_quiet_log() -> io::Result<()> {
    let dir = tempdir()?;
    let mut log = Log::open(dir.path(), 4096)?;
    let bucket = Arc::new(Bucket::default());
    bucket.fail.store(true, Ordering::Relaxed);
    log.append(&[record(1, 1)])?;
    let service = serve(&log, Policy::default(), bucket.clone());
    spin(&service, |s| s.upload_error.is_some()).await;
    assert_eq!(service.status().uploaded, 0);
    advance(Duration::from_secs(5)).await;
    spin(&service, |s| s.uploaded > 0).await;
    assert!(service.status().upload_error.is_none());
    assert_eq!(bucket.puts.load(Ordering::Relaxed), 2);
    Ok(())
}

#[tokio::test]
async fn uploads_continue_during_compaction_and_reconfiguration_rebuilds_coverage() -> io::Result<()>
{
    let dir = tempdir()?;
    let mut log = Log::open(dir.path(), 4096)?;
    let bucket = Arc::new(Bucket::default());
    bucket.hold_compaction.store(true, Ordering::Relaxed);
    let policy = Policy {
        burst: 10,
        compact_count: 2,
        ..Default::default()
    };
    let service = serve(&log, policy, bucket.clone());
    for seq in 1..=2 {
        log.append(&[record(1, seq)])?;
        wait(&service, |s| s.uploaded == log.reader().physical.durable()).await;
    }
    timeout(Duration::from_secs(5), bucket.compacting.notified())
        .await
        .unwrap();
    log.append(&[record(1, 3)])?;
    wait(&service, |s| s.uploaded == log.reader().physical.durable()).await;
    let end = service.status().uploaded;
    assert_eq!(bucket.objects.lock().unwrap().len(), 3);
    bucket.resume.notify_one();
    wait(&service, |s| s.last_compaction.is_some() && s.files == 2).await;
    assert_eq!(service.status().uploaded, end);
    assert_eq!(bucket.objects.lock().unwrap().len(), 2);
    let other = Arc::new(Bucket::default());
    service.config.send_replace(Config::Enabled(other.clone()));
    wait(&service, |s| s.files == 1 && s.uploaded == end).await;
    assert_eq!(other.puts.load(Ordering::Relaxed), 1);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn retain_inputs_until_the_replacement_can_be_verified() -> io::Result<()> {
    let dir = tempdir()?;
    let mut log = Log::open(dir.path(), 4096)?;
    let bucket = Arc::new(Bucket::default());
    bucket.corrupt_download.store(true, Ordering::Relaxed);
    let policy = Policy {
        compact_count: 2,
        ..Default::default()
    };
    let service = serve(&log, policy, bucket.clone());
    for seq in 1..=2 {
        log.append(&[record(1, seq)])?;
        spin(&service, |s| s.uploaded == log.reader().physical.durable()).await;
    }
    spin(&service, |s| s.compaction_error.is_some()).await;
    assert_eq!(bucket.objects.lock().unwrap().len(), 3);
    advance(policy.retry).await;
    spin(&service, |s| s.compaction_error.is_none() && s.files == 1).await;
    assert!(
        bucket
            .objects
            .lock()
            .unwrap()
            .keys()
            .next()
            .unwrap()
            .ends_with(".gz")
    );
    Ok(())
}

#[tokio::test]
async fn repair_a_gap_and_refuse_a_remote_tail_past_the_log() -> io::Result<()> {
    let dir = tempdir()?;
    let mut log = Log::open(dir.path(), 1)?;
    let bucket = Arc::new(Bucket::default());
    for n in 1..=3 {
        log.append(&[record(1, n)])?;
    }
    let policy = Policy {
        burst: 10,
        ..Default::default()
    };
    let service = serve(&log, policy, bucket.clone());
    wait(&service, |s| s.files == 3).await;
    let id = log.reader().physical.id;
    let end = service.status().uploaded;
    drop(service);
    drop(log);
    let keys = bucket.list(&prefix(id)).await?;
    bucket.delete(&keys[1]).await?;
    let log = Log::open(dir.path(), 1)?;
    assert_eq!(id, log.reader().physical.id);
    let service = serve(&log, policy, bucket.clone());
    wait(&service, |s| s.uploaded == end).await;
    assert_eq!(bucket.list(&prefix(id)).await?, keys);
    assert_eq!(bucket.puts.load(Ordering::Relaxed), 4);
    drop(service);
    drop(log);
    fs::remove_file(dir.path().join(format!("{:020}.log", 3)))?;
    let log = Log::open(dir.path(), 1)?;
    let service = serve(&log, policy, bucket.clone());
    wait(&service, |s| s.upload_error.is_some()).await;
    assert!(
        service
            .status()
            .upload_error
            .unwrap()
            .contains("past local")
    );
    assert_eq!(bucket.puts.load(Ordering::Relaxed), 4);
    Ok(())
}

#[tokio::test]
async fn restore_mixed_chunks_with_compaction_overlap_and_extract_one_tenant() -> io::Result<()> {
    let root = tempdir()?;
    let dir = root.path().join("data");
    fs::create_dir(&dir)?;
    let mut log = Log::open(&dir, 300)?;
    let bucket = Arc::new(Directory(root.path().join("remote")));
    let physical = log.reader().physical;
    let history = bucket.0.join(prefix(physical.id));
    let service = serve(
        &log,
        Policy {
            burst: 10,
            compact_count: 2,
            ..Default::default()
        },
        bucket,
    );
    log.append(&[record(1, 1), record(2, 1)])?;
    wait(&service, |s| {
        s.files == 1 && s.uploaded == physical.durable()
    })
    .await;
    let original = fs::read_dir(&history)?.next().unwrap()?.path();
    let data = fs::read(&original)?;
    log.append(&[record(1, 2)])?;
    wait(&service, |s| s.last_compaction.is_some() && s.files == 1).await;
    log.append(&[record(2, 2), record(1, 3)])?;
    wait(&service, |s| s.uploaded == physical.durable()).await;
    drop(service);
    // Simulate a crash after replacement but before cleanup.
    fs::write(&original, &data)?;
    let all = root.path().join("all");
    assert_eq!(restore(&history, &all, Selection::All)?, [[1; 32], [2; 32]]);
    for i in 1..=2 {
        let name = format!("{i:020}.log");
        assert_eq!(fs::read(dir.join(&name))?, fs::read(all.join(&name))?);
    }
    assert_ne!(Log::open(&all, 300)?.reader().physical.id, physical.id);
    let only = root.path().join("only");
    assert!(restore(&history, &only, Selection::Single).is_err());
    assert!(!only.exists());
    restore(&history, &only, Selection::Tenant([2; 32]))?;
    let recovered = Log::open(&only, 300)?;
    assert_eq!(recovered.reader().tenants(), [[2; 32]]);
    assert_eq!(recovered.reader().get([2; 32], 2)?.payload(), [2, 2]);
    let bad = root.path().join("bad");
    // This object has valid frame and object checksums, but disagrees
    // with the compacted object about who wrote the second record.
    let alternate = tempdir()?;
    let mut other = Log::open(alternate.path(), 300)?;
    other.append(&[record(1, 1), record(3, 1)])?;
    let source = other.reader().physical;
    let span = source.range(0, u64::MAX)?;
    let bytes = source.read(span)?;
    let conflict = history.join(Part::raw(span, &bytes).name());
    fs::write(&conflict, bytes)?;
    let err = restore(&history, &bad, Selection::All).unwrap_err();
    assert!(err.to_string().contains("conflicting backup overlap"));
    assert!(!bad.exists());
    fs::remove_file(conflict)?;
    fs::write(&original, &data[..data.len() - 1])?;
    assert!(restore(&history, &bad, Selection::All).is_err());
    assert!(!bad.exists());
    fs::remove_file(&original)?;
    for entry in fs::read_dir(&history)? {
        let file = entry?.path();
        if file.extension().unwrap() == "gz" {
            fs::remove_file(file)?;
        }
    }
    assert!(restore(&history, &bad, Selection::All).is_err());
    assert!(!bad.exists());
    Ok(())
}
