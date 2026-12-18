use super::*;
use crate::disk::DAY;
use worker_store::logs::{Marker, files};
fn fixture(root: &tempfile::TempDir) -> io::Result<Store> {
    let data = root.path().join("data");
    fs::create_dir_all(&data)?;
    Store::open(&data, 7)
}
use crc_fast::{CrcAlgorithm, checksum};
use serde_json::json;
use std::{fs, io::Write};

// Go log/v2 layout, including the trailing length which permits reverse scans.
fn frame(time_ms: i64, seq: u64, line: &str) -> Vec<u8> {
    let mut body = vec![1];
    body.extend((time_ms * 1_000_000).to_be_bytes());
    for value in [3u32, 8, 22, 7, 4] {
        body.extend(value.to_be_bytes());
    }
    body.push(1);
    body.extend(seq.to_be_bytes());
    body.extend(line.as_bytes());
    let size = (body.len() as u32).to_be_bytes();
    let mut frame = vec![0xfd];
    frame.extend(size);
    frame.extend_from_slice(&body);
    frame.extend((checksum(CrcAlgorithm::Crc32Iscsi, &body) as u32).to_be_bytes());
    frame.extend(size);
    frame
}

fn scope() -> WorkloadFilter {
    WorkloadFilter {
        deployment_id: Some(22),
        version: Some(3),
        instance_id: Some(5),
        node_id: Some(7),
        run: Some(8),
        component: None,
    }
}

#[test]
fn partial_tail_is_imported_once_across_restart_and_compaction() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("node");
    fs::create_dir(&dir)?;
    let store = Store::open(&dir, 7)?;
    store.instance(5, 22, 3, 4)?;
    let logs = store.logs.join("22");
    fs::create_dir_all(&logs)?;
    let wal = logs.join("19700101_0000.wal");
    let mut writer = fs::File::create(wal)?;
    let line = r#"{"msg":"accepted","level":"info","http":{"status":201}}"#;
    let mut bad = frame(900, 0, "corrupt");
    bad[10] ^= 1;
    writer.write_all(&bad)?;
    writer.write_all(&frame(950, 0, &"x".repeat(1000))[..30])?;
    writer.write_all(&frame(1000, 1, line))?;
    let tail = frame(
        1500,
        2,
        r#"{"message":"refused","level":"error","http":{"status":401}}"#,
    );
    writer.write_all(&tail[..12])?;
    let mut q = LogQuery {
        scope: scope(),
        time: TimeRange {
            start: Some(0),
            end: Some(2000),
        },
        filters: vec![],
        limit: 10,
        histogram_buckets: 2,
        include_raw: true,
        newest_first: true,
        accept_compression: None,
    };
    {
        let first = logs::query(&store, q.clone())?;
        assert_eq!(first.records.len(), 1);
        assert_eq!(first.records[0].raw.as_ref().unwrap(), line.as_bytes());
        assert_eq!(first.records[0].fields["http.status"], "201");
    }
    drop(store);
    writer.write_all(&tail[12..])?;
    let store = Store::open(&dir, 7)?;
    let before = logs::query(&store, q.clone())?;
    assert_eq!(before.stats.matched, 2);
    assert_eq!(before.records[0].message, "refused");
    archive::maintain(&store, DAY * 2)?;
    archive::maintain(&store, DAY * 2)?;
    let through = archive::inventory(&store)?;
    let history = through.changes(None);
    assert!(
        archive::inventory(&store)?
            .changes(Some(&through.days))
            .is_empty()
    );
    let chunks = history[0].logs.as_ref().unwrap();
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].unredacted.row_count.0, 2);
    assert_eq!(logs::query(&store, q.clone())?.records, before.records);
    q.filters.push(Filter {
        field: "http.status".into(),
        operator: "gte".into(),
        values: vec!["400".into()],
        text: false,
    });
    let result = logs::query(&store, q)?;
    assert_eq!(result.records.len(), 1);
    assert_eq!(result.histogram.unwrap().counts_by_level["ERROR"], [0, 1]);
    Ok(())
}

#[tokio::test]
async fn cpu_rates_are_weighted_by_bucket_overlap_and_ignore_counter_resets() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = fixture(&dir)?;
    let sample = |time: &str, usage: i64| {
        json!({
            "Key":{"DeploymentID":22,"DeploymentVersion":3,"Ordinal":4,"InstanceID":5,"Run":8},
            "Time":time,"Terminal":false,
            "Cgroup":{"Memory":{"Current":256,"OOMKill":0},"CPU":{"UsageUsec":usage}},
            "Net":{"RxBytes":1,"TCP":{"TimeWait":3}}
        })
    };
    store
        .ingest(
            "metrics",
            json!([
                sample("1970-01-01T00:00:00Z", 10),
                sample("1970-01-01T00:00:15Z", 40),
                sample("1970-01-01T00:00:20Z", 60),
                sample("1970-01-01T00:00:30Z", 1)
            ]),
        )
        .await?;
    let r = MetricsQueryRange {
        time: TimeRange {
            start: Some(0),
            end: Some(30000),
        },
        step_ms: 10000,
    };
    let query = MetricsQuery {
        scope: MetricsQueryScope::WorkloadFilter(scope()),
        mode: MetricsQueryMode::Range(r),
        fields: vec![],
    };
    for _ in 0..2 {
        let MetricResultsData::Range(v) = metrics::query(&store, query.clone())?.data else {
            panic!()
        };
        let field = |name: &str| {
            v.series
                .iter()
                .find(|s| s.field == name)
                .unwrap()
                .values
                .clone()
        };
        assert_eq!(field("cpu_usage_usec"), [Some(2.), Some(3.), None]);
        assert_eq!(field("mem_current"), [Some(256.); 3]);
        assert_eq!(field("mem_oom_kill"), [Some(0.); 3]);
        assert_eq!(field("tcp_time_wait"), [Some(3.); 3]);
        archive::maintain(&store, DAY * 2)?;
    }
    assert_eq!(
        archive::inventory(&store)?.changes(None)[0]
            .deployment_metrics
            .as_ref()
            .unwrap()
            .len(),
        1
    );
    Ok(())
}

#[tokio::test]
async fn node_samples_have_independent_latest_values_and_rates() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = fixture(&dir)?;
    let now = time::OffsetDateTime::now_utc();
    for n in [20, 10] {
        let time = (now - time::Duration::seconds(n))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        store.ingest("node_metrics",json!({"Time":time,"Memory":{"Total":120,"Available":20},"CPU":{"UsageUsec":(20-n)*7}})).await?;
    }
    let q = MetricsQuery {
        scope: MetricsQueryScope::Nodes(Nodes { node_id: Some(7) }),
        mode: MetricsQueryMode::Latest(MetricsQueryLatest {}),
        fields: vec![],
    };
    let MetricResultsData::Latest(v) = metrics::query(&store, q)?.data else {
        panic!()
    };
    assert_eq!(v.samples[0].gauges["mem_used"], 100.);
    assert_eq!(v.samples[0].rates_per_second["cpu_usage_usec"], 7.);
    assert_eq!(v.samples[0].source.node_id, 7);
    Ok(())
}

#[tokio::test]
async fn live_build_waits_for_the_file_and_drains_after_completion() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let data = root.path().join("data");
    fs::create_dir(&data)?;
    let store = Store::open(&data, 7)?;
    let dir = store.build.join("22");
    fs::create_dir_all(&dir)?;
    store.assignments(
        [(
            5,
            (
                22,
                3,
                Activity {
                    preparing: true,
                    ..Default::default()
                },
            ),
        )]
        .into(),
    );
    let request = DeploymentVersion {
        deployment_id: 22,
        version: 3,
    };
    let path = dir.join("v3.log");
    let (send, mut received) = tokio::sync::mpsc::unbounded_channel();
    let read = store.output(request, |v| send.send(v).map_err(error), || false);
    let write = async {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let mut file = fs::File::create(path)?;
        file.write_all(b"building")?;
        assert_eq!(received.recv().await.unwrap(), b"building");
        file.write_all(b"done")?;
        store.activity(5, Activity::default());
        assert_eq!(received.recv().await.unwrap(), b"done");
        io::Result::Ok(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        tokio::try_join!(read, write)
    })
    .await??;
    Ok(())
}

#[test]
fn inventory_resends_the_whole_changed_day_after_late_logs() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = fixture(&dir)?;
    let logs = store.logs.join("22");
    fs::create_dir_all(&logs)?;
    let path = logs.join("19700101_0000.wal");
    fs::write(&path, frame(100, 1, "a"))?;
    fs::write(logs.join("19700102_0000.wal"), frame(DAY + 100, 2, "b"))?;
    archive::maintain(&store, DAY * 3)?;
    let first = archive::inventory(&store)?;
    assert_eq!(first.days.len(), 2);
    let late = logs.join("19700102_0030.wal");
    fs::write(&late, frame(DAY + 1_800_100, 3, "late"))?;
    archive::maintain(&store, DAY * 3)?;
    let new = archive::inventory(&store)?;
    let changed = new.changes(Some(&first.days));
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].from_day, 1);
    assert_eq!(changed[0].logs.as_ref().unwrap().len(), 2);
    assert!(!late.exists());
    assert!(
        archive::inventory(&store)?
            .changes(Some(&new.days))
            .is_empty()
    );
    archive::maintain(&store, DAY * 31)?;
    let gone = archive::inventory(&store)?.changes(Some(&new.days));
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].from_day, 0);
    assert!(gone[0].logs.as_ref().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
async fn sparse_volume_belongs_to_the_node_across_runs_and_expires() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = fixture(&dir)?;
    let sample = |run, t, volume| {
        json!({
            "Key":{"DeploymentID":22,"DeploymentVersion":3,"Ordinal":4,"InstanceID":5,"Run":run},
            "Time": t, "Volume":volume
        })
    };
    store
        .ingest(
            "metrics",
            json!([
                sample(7, "1970-01-01T00:01:00Z", json!({"Bytes":77,"Inodes":3})),
                sample(8, "1970-01-01T01:30:00Z", Value::Null)
            ]),
        )
        .await?;
    let query = MetricsQuery {
        scope: MetricsQueryScope::WorkloadFilter(scope()),
        mode: MetricsQueryMode::Range(MetricsQueryRange {
            time: TimeRange {
                start: Some(1_800_000),
                end: Some(6_300_000),
            },
            step_ms: 900_000,
        }),
        fields: vec!["volume_bytes".into()],
    };
    archive::maintain(&store, DAY * 2)?;
    let MetricResultsData::Range(result) = metrics::query(&store, query)?.data else {
        panic!()
    };
    assert_eq!(result.series.len(), 1);
    assert_eq!(
        result.series[0].values,
        [Some(77.), Some(77.), Some(77.), Some(77.), None]
    );
    assert_eq!(result.series[0].source.instance.as_ref().unwrap().id, 0);
    Ok(())
}

#[tokio::test]
async fn equal_timestamps_survive_restart_and_compaction() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    for n in 1..=2 {
        let store = fixture(&dir)?;
        let logs = store.logs.join("22");
        fs::create_dir_all(&logs)?;
        fs::File::options()
            .create(true)
            .append(true)
            .open(logs.join("19700101_0000.wal"))?
            .write_all(&frame(123, n, "line"))?;
        store
            .ingest(
                "node_metrics",
                json!({"Time":"1970-01-01T00:00:00.123Z","CPU":{"Count":n}}),
            )
            .await?;
        store.ingest("metrics",json!([{"Time":"1970-01-01T00:00:00.123Z","Key":{"DeploymentID":22,"InstanceID":5,"DeploymentVersion":3,"Ordinal":4,"Run":n}}])).await?;
    }
    let store = fixture(&dir)?;
    archive::maintain(&store, DAY * 2)?;
    let listing = archive::inventory(&store)?;
    let day = &listing.days[&0];
    assert_eq!(day.logs.as_ref().unwrap()[0].unredacted.row_count.0, 2);
    assert_eq!(
        day.deployment_metrics.as_ref().unwrap()[0]
            .unredacted
            .row_count
            .0,
        2
    );
    assert_eq!(
        day.node_metrics.as_ref().unwrap()[0].unredacted.row_count.0,
        2
    );
    Ok(())
}

#[test]
fn large_spool_splits_into_durable_batches_and_chunks_without_losing_lines() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path().join("node");
    fs::create_dir(&data)?;
    let store = Store::open(&data, 7)?;
    let logs = store.logs.join("22");
    fs::create_dir_all(&logs)?;
    let mut file = fs::File::create(logs.join("19700101_0000.wal"))?;
    let line = "x".repeat(32 * 1024);
    for n in 0..2000 {
        file.write_all(&frame(100 + n, n as u64, &line))?;
    }
    drop(file);
    store.assignments(
        [(
            5,
            (
                22,
                3,
                Activity {
                    producing: true,
                    ..Default::default()
                },
            ),
        )]
        .into(),
    );
    archive::maintain(&store, 3_600_000)?;
    assert_eq!(files(&store.shared, &[])?.len(), 1);
    assert!(Marker::load(&store.shared, 22)?.unwrap().byte_offset > 0);
    drop(store);
    let store = Store::open(&data, 7)?;
    let query = || {
        logs::query(
            &store,
            LogQuery {
                scope: WorkloadFilter {
                    instance_id: None,
                    ..scope()
                },
                time: TimeRange {
                    start: Some(0),
                    end: Some(2200),
                },
                filters: vec![],
                limit: 1,
                histogram_buckets: 0,
                include_raw: false,
                newest_first: true,
                accept_compression: None,
            },
        )
    };
    assert_eq!(query()?.stats.matched, 2000);
    archive::maintain(&store, DAY * 2)?;
    let files = files(&store.shared, &[])?;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].level, 2);
    assert_eq!(files[0].rows, 2000);
    assert_eq!(query()?.stats.matched, 2000);
    Ok(())
}

#[test]
fn pending_log_rename_and_marker_resume_from_the_same_bucket() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let dir = store.logs.join("22");
    fs::create_dir_all(&dir)?;
    let path = dir.join("19700101_0000.wal");
    let a = frame(100, 0, r#"{"k":1}"#);
    fs::write(&path, [a.clone(), frame(200, 1, r#"{"k":2.0}"#)].concat())?;
    archive::maintain(&store, 300)?;
    let marker = Marker::load(&store.shared, 22)?.unwrap();
    assert_eq!(marker.byte_offset, a.len() as u64);
    let f = files(&store.shared, &[])?.pop().unwrap();
    let keys = f.variants(&store.shared)?;
    assert_eq!(
        keys.iter()
            .map(|v| (v.kind, v.placement, v.rows))
            .collect::<Vec<_>>(),
        [(0, 0, 1), (1, 0, 1)]
    );
    let name = logs::collector::path(&store, &f)?;
    fs::rename(&name, name.with_file_name(format!("{}.parquet.tmp", f.seq)))?;
    drop(store);
    fs::File::options()
        .append(true)
        .open(&path)?
        .write_all(&frame(250, 2, "new"))?;
    let store = fixture(&root)?;
    assert!(name.is_file());
    archive::maintain(&store, DAY + 1_000_000)?;
    let output = files(&store.shared, &[])?;
    assert_eq!(output.len(), 1);
    assert_eq!((output[0].level, output[0].rows), (2, 3));
    assert_eq!(store.shared.keys(LOG_FILE_KEYS, &[])?, [output[0].key()]);
    assert!(!path.exists());
    Ok(())
}

#[tokio::test]
async fn metric_manifest_recovers_in_matdb_and_expires_with_its_files() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let row = |dep| json!({"Time":"1970-01-01T00:00:01Z","Key":{"DeploymentID":dep,"InstanceID":dep,"Ordinal":1,"DeploymentVersion":1,"Run":1},"Cgroup":{"CPU":{"UsageUsec":0}}});
    store.ingest("metrics", json!([row(22), row(23)])).await?;
    let wal = store.metrics.join("19700101.wal");
    let bytes = fs::read(&wal)?;
    let dir = store.metrics.join("19700101");
    let table = metrics::Table::Run;
    table.maintain(&store, DAY + 599_999)?;
    assert!(wal.exists());
    table.maintain(&store, DAY + 600_000)?;
    let a = dir.join("d22_n7_1.parquet");
    let b = dir.join("d23_n7_1.parquet");
    assert!(!dir.join("n7_1.manifest").exists());
    assert_eq!(store.shared.keys(METRIC_MANIFESTS, &[])?.len(), 1);
    // Simulate a crash after committing the outputs but before WAL removal.
    fs::write(&wal, &bytes)?;
    drop(store);
    let store = fixture(&root)?;
    assert!(b.exists() && !wal.exists());
    assert_eq!(table.sealed(&store)?.len(), 2);
    fs::write(&wal, bytes)?;
    fs::remove_file(&a)?;
    table.maintain(&store, DAY * 2)?;
    assert!(!b.exists() && !wal.exists());
    assert!(dir.join("d22_n7_2.parquet").is_file());
    assert_eq!(table.sealed(&store)?.len(), 2);
    table.maintain(&store, DAY * 90)?;
    assert!(dir.is_dir());
    table.maintain(&store, DAY * 91)?;
    assert!(!dir.exists());
    assert!(store.shared.keys(METRIC_MANIFESTS, &[])?.is_empty());
    Ok(())
}

#[tokio::test]
async fn metric_queries_see_committed_files_and_late_wal_samples_once() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let table = metrics::Table::Node;
    let times = |store: &Store| -> io::Result<Vec<i64>> {
        let mut times = vec![];
        table.scan(store, 0, 0, DAY, |sample| {
            times.push(sample.time);
            Ok(())
        })?;
        Ok(times)
    };
    let sample = |t| json!({"Time":t,"CPU":{"UsageUsec":10}});
    store
        .ingest("node_metrics", sample("1970-01-01T00:00:01Z"))
        .await?;
    let dir = store.metrics.join("node/19700101");
    fs::create_dir_all(&dir)?;
    // Neither temporary nor renamed files count before the MatDB commit.
    fs::write(dir.join("n7_1.parquet.tmp"), b"incomplete")?;
    fs::write(dir.join("n7_1.parquet"), b"uncommitted")?;
    assert!(table.sealed(&store)?.is_empty());
    assert_eq!(times(&store)?, [1000]);
    let wal = dir.with_extension("wal");
    let original = fs::read(&wal)?;
    table.maintain(&store, DAY * 2)?;
    // A committed WAL left behind after a failed unlink must be skipped
    // by readers and retired before appending a new batch.
    fs::write(&wal, original)?;
    assert_eq!(times(&store)?, [1000]);
    store
        .ingest("node_metrics", sample("1970-01-01T00:00:02Z"))
        .await?;
    assert_eq!(times(&store)?, [1000, 2000]);
    table.maintain(&store, DAY * 2)?;
    drop(store);
    let store = fixture(&root)?;
    assert_eq!(times(&store)?, [1000, 2000]);
    assert_eq!(table.sealed(&store)?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn run_and_node_manifests_have_independent_sequences_and_retention() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let time = "1970-01-01T00:00:01Z";
    store
        .ingest(
            "node_metrics",
            json!({"Time": time, "CPU": {"UsageUsec": 10}}),
        )
        .await?;
    store
        .ingest(
            "metrics",
            json!([{"Time":time, "Key":{
                "DeploymentID":22, "InstanceID":5, "Run":1, "Ordinal":0, "DeploymentVersion":1
            }}]),
        )
        .await?;
    archive::maintain(&store, DAY * 2)?;
    drop(store);
    let store = fixture(&root)?;
    let day = &archive::inventory(&store)?.days[&0];
    assert_eq!(day.node_metrics.as_ref().unwrap().len(), 1);
    assert_eq!(day.deployment_metrics.as_ref().unwrap().len(), 1);
    assert_eq!(store.shared.keys(METRIC_MANIFESTS, &[])?.len(), 2);
    metrics::Table::Run.maintain(&store, DAY * 91)?;
    assert_eq!(store.shared.keys(METRIC_MANIFESTS, &[])?.len(), 1);
    assert_eq!(metrics::Table::Node.sealed(&store)?.len(), 1);
    assert!(metrics::Table::Run.sealed(&store)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn previous_metric_manifest_is_imported_after_finishing_pending_rename() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    store
        .ingest(
            "node_metrics",
            json!({"Time":"1970-01-01T00:00:01Z","CPU":{"UsageUsec":10}}),
        )
        .await?;
    let table = metrics::Table::Node;
    table.maintain(&store, DAY * 2)?;
    let dir = store.metrics.join("node/19700101");
    let file = dir.join("n7_1.parquet");
    let sidecar = dir.join("n7_1.manifest");
    let record = store.shared.records(METRIC_MANIFESTS, &[])?.pop().unwrap();
    fs::write(&sidecar, &record.bytes)?;
    fs::rename(&file, file.with_added_extension("tmp"))?;
    let mut batch = Batch::default();
    batch.delete(METRIC_MANIFESTS, record.key);
    store.shared.commit(batch)?;
    drop(store);
    let store = fixture(&root)?;
    assert!(!sidecar.exists());
    assert!(file.exists());
    assert_eq!(table.sealed(&store)?.len(), 1);
    assert_eq!(
        store.shared.records(METRIC_MANIFESTS, &[])?[0].bytes,
        record.bytes
    );
    Ok(())
}

#[test]
fn producer_exit_commits_typed_spills_and_rolls_off_after_thirty_days() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    store.instance(5, 22, 3, 4)?;
    store.assignments(
        [(
            5,
            (
                22,
                3,
                Activity {
                    producing: true,
                    ..Default::default()
                },
            ),
        )]
        .into(),
    );
    let dir = store.logs.join("22");
    fs::create_dir_all(&dir)?;
    let mut line = json!({"tags":["web","api"],"z":17});
    for i in 0..400 {
        line[format!("key{i}")] = json!(true);
    }
    fs::write(
        dir.join("19700101_0000.wal"),
        [frame(1000, 1, &line.to_string()), frame(2000, 2, "plain")].concat(),
    )?;
    archive::maintain(&store, 3000)?;
    assert!(files(&store.shared, &[])?.is_empty());
    let mut query = LogQuery {
        scope: scope(),
        time: TimeRange {
            start: Some(100),
            end: Some(2000),
        },
        filters: vec![
            Filter {
                field: "z".into(),
                operator: "gte".into(),
                values: vec!["17".into()],
                text: false,
            },
            Filter {
                field: "tags".into(),
                operator: "eq".into(),
                values: vec!["api".into()],
                text: true,
            },
        ],
        histogram_buckets: 2,
        include_raw: false,
        limit: 0,
        newest_first: false,
        accept_compression: None,
    };
    let before = logs::query(&store, query.clone())?;
    assert_eq!(before.records.len(), 1);
    assert_eq!(before.histogram.unwrap().start, 0);
    assert_eq!(before.fields.len(), 200);
    store.activity(5, Activity::default());
    archive::maintain(&store, 4000)?;
    let f = files(&store.shared, &[])?.pop().unwrap();
    let keys = f.variants(&store.shared)?;
    assert_eq!(
        keys.iter()
            .filter(|k| k.placement == 1)
            .map(|k| k.key.as_str())
            .collect::<Vec<_>>(),
        ["tags", "z"]
    );
    assert_eq!(logs::query(&store, query.clone())?.records, before.records);
    query.filters.truncate(1);
    query.filters[0].field = "absent".into();
    assert_eq!(logs::query(&store, query.clone())?.stats.scanned, 0);
    query.filters[0].operator = "not_exists".into();
    assert_eq!(logs::query(&store, query)?.stats.matched, 1);
    archive::maintain(&store, 30 * DAY)?;
    let old = archive::inventory(&store)?;
    assert_eq!(old.days.len(), 1);
    archive::maintain(&store, 31 * DAY)?;
    assert!(files(&store.shared, &[])?.is_empty());
    assert!(!logs::collector::path(&store, &f)?.exists());
    let changes = archive::inventory(&store)?.changes(Some(&old.days));
    assert_eq!(changes.len(), 1);
    assert!(changes[0].logs.as_ref().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
async fn upload_streams_verified_bytes_with_one_signed_length() -> io::Result<()> {
    use std::io::{BufRead, BufReader, Read};
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    store
        .ingest(
            "node_metrics",
            json!({"Time":"1970-01-01T00:00:01Z","CPU":{"UsageUsec":0}}),
        )
        .await?;
    archive::maintain(&store, 2 * DAY)?;
    let listing = archive::inventory(&store)?;
    let chunk = listing.days[&0].node_metrics.as_ref().unwrap()[0].clone();
    let path = store.metrics.join("node/19700101/n7_1.parquet");
    let bytes = fs::read(&path)?;
    let size = bytes.len() as u64;
    let sha = chunk.unredacted.sha256;
    let server = std::net::TcpListener::bind("127.0.0.1:0")?;
    let upload = Upload {
        chunk: UploadChunk::NodeMetricsChunk(chunk),
        url: format!("http://{}/object", server.local_addr()?),
        headers: [("Content-Length".into(), size.to_string())].into(),
    };
    let receiver = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (mut socket, _) = server.accept()?;
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        let mut reader = BufReader::new(&socket);
        let mut lengths = vec![];
        for line in reader.by_ref().lines() {
            let line = line?.to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(v) = line.strip_prefix("content-length: ") {
                lengths.push(v.to_string())
            }
        }
        assert_eq!(lengths, [size.to_string()]);
        let mut body = vec![0; size as usize];
        reader.read_exact(&mut body)?;
        assert_eq!(body, bytes);
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .map_err(error)?;
    archive::send(&client, &listing, upload.clone(), sha, size).await?;
    receiver.await??;
    fs::write(&path, vec![0; size as usize])?;
    let e = archive::send(&client, &listing, upload, sha, size)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("digest mismatch"));
    Ok(())
}

#[test]
fn cleanup_reclaims_abandoned_outputs_and_handles_a_missing_marker_file() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let dir = store.logs.join("22");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("19700101_0000.wal"), frame(10, 1, "line"))?;
    archive::maintain(&store, 100)?;
    let f = files(&store.shared, &[])?.pop().unwrap();
    let path = logs::collector::path(&store, &f)?;
    let orphan = path.with_file_name("L2_10-10_n7_321.parquet");
    fs::rename(&path, &orphan)?;
    fs::File::open(&orphan)?.set_modified(std::time::SystemTime::UNIX_EPOCH)?;
    drop(store);
    let store = fixture(&root)?;
    archive::maintain(&store, 61_000)?;
    assert!(!orphan.exists());
    assert!(files(&store.shared, &[])?.is_empty());
    assert!(store.shared.keys(LOG_FILE_KEYS, &[])?.is_empty());
    assert!(store.shared.keys(LOG_FILE_AGGREGATES, &[])?.is_empty());
    Ok(())
}

#[test]
fn ordered_sample_spans_archives_and_live_tail() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    store.instance(5, 22, 3, 4)?;
    let dir = store.logs.join("22");
    fs::create_dir_all(&dir)?;
    let mut wal = fs::File::create(dir.join("19700101_0000.wal"))?;
    // Two interleaved files, each crossing a column batch boundary. All
    // timestamps tie, so ordering by sequence matters even with a small limit.
    for first in [0, 1] {
        for seq in (first..12000).step_by(2) {
            let line = if seq % 3 == 0 {
                format!(r#"{{"level":"warn","msg":"PLÜS {seq}","id":{seq}}}"#)
            } else {
                format!(r#"{{"id":{seq}}}"#)
            };
            wal.write_all(&frame(100, seq, &line))?;
        }
        archive::maintain(&store, 1000)?;
    }
    assert_eq!(files(&store.shared, &[])?.len(), 2);
    wal.write_all(&frame(
        100,
        12000,
        r#"{"level":"warn","message":"plüs live","id":12000}"#,
    ))?;
    wal.write_all(&frame(101, 12001, "outside"))?;
    let mut q = LogQuery {
        scope: scope(),
        time: TimeRange {
            start: Some(100),
            end: Some(101),
        },
        filters: vec![],
        limit: 3,
        histogram_buckets: 1,
        include_raw: true,
        newest_first: true,
        accept_compression: None,
    };
    for newest in [true, false] {
        q.newest_first = newest;
        let result = logs::query(&store, q.clone())?;
        assert_eq!(result.stats.scanned, 12001);
        assert_eq!(result.stats.matched, 12001);
        assert_eq!(result.stats.sampled, 5000);
        let hist = result.histogram.unwrap();
        assert_eq!(hist.counts_by_level["WARN"], [4001]);
        assert_eq!(hist.counts_by_level[""], [8000]);
        let expected = if newest {
            [12000, 11999, 11998]
        } else {
            [0, 1, 2]
        };
        for (r, seq) in result.records.iter().zip(expected) {
            assert_eq!(r.seq, seq);
            assert_eq!(r.fields["id"], seq.to_string());
        }
        assert_eq!(result.records.len(), 3);
    }
    q.newest_first = true;
    q.histogram_buckets = 0;
    q.filters.push(Filter {
        field: "message".into(),
        operator: "contains".into(),
        values: vec!["PlÜs".into()],
        text: false,
    });
    let mut mixed = logs::query(&store, q.clone())?;
    assert_eq!(mixed.stats.matched, 4001);
    assert_eq!(mixed.records[0].message, "plüs live");
    assert_eq!(mixed.records[1].message, "PLÜS 11997");
    archive::maintain(&store, DAY * 2)?;
    let mut compacted = logs::query(&store, q)?;
    mixed.stats.took_ms = 0;
    compacted.stats.took_ms = 0;
    assert_eq!(mixed, compacted);
    Ok(())
}

fn minute_query() -> LogQuery {
    LogQuery {
        scope: WorkloadFilter {
            version: None,
            run: None,
            instance_id: None,
            ..scope()
        },
        time: TimeRange {
            start: Some(15_000),
            end: Some(225_000),
        },
        filters: vec![],
        histogram_buckets: 4,
        include_raw: true,
        limit: 100,
        newest_first: true,
        accept_compression: None,
    }
}

// All fixture frames have version 3. Restricting the version forces a row
// scan of exactly the same records, including the field sample and histogram.
fn compare_scan(store: &Store, q: &LogQuery) -> io::Result<LogResults> {
    let mut scoped = q.clone();
    scoped.scope.version = Some(3);
    let mut expected = logs::query(store, scoped)?;
    let mut actual = logs::query(store, q.clone())?;
    actual.stats.took_ms = 0;
    expected.stats.took_ms = 0;
    assert_eq!(actual, expected);
    Ok(actual)
}

#[test]
fn minute_counts_and_sample_across_overlapping_files_and_wal() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let dir = store.logs.join("22");
    fs::create_dir_all(&dir)?;
    let mut wal = fs::File::create(dir.join("19700101_0000.wal"))?;
    wal.write_all(&frame(14_999, 0, "outside"))?;
    wal.write_all(&frame(15_000, 1, "inside"))?;
    for file in 0..2 {
        for i in 0..6000 {
            let time = if i < 3000 { 60_000 } else { 120_000 };
            let line = match i % 4 {
                0 => r#"{"level":"info","x":2}"#,
                1 => r#"{"level":"error","x":3}"#,
                2 => r#"{"level":"audit","x":4}"#,
                _ => "plain",
            };
            wal.write_all(&frame(time, 2 * i + file, line))?;
        }
        archive::maintain(&store, 300_000)?;
    }
    assert_eq!(store.shared.keys(LOG_FILE_AGGREGATES, &[])?.len(), 2);
    for (i, time) in [120_000, 60_000, 224_999, 119_999, 225_000, 121_000]
        .into_iter()
        .enumerate()
    {
        wal.write_all(&frame(time, i as u64, r#"{"level":"error","msg":"live"}"#))?;
    }
    let mut q = minute_query();
    for newest in [false, true] {
        q.newest_first = newest;
        let result = compare_scan(&store, &q)?;
        assert_eq!(result.stats.matched, 12_006);
        let hist = result.histogram.unwrap();
        assert_eq!(hist.bucket_ms, 60_000);
        assert_eq!(hist.counts_by_level["OTHER"], [0, 1500, 1500, 0]);
    }
    for buckets in [0, 1, 4, 30] {
        q.histogram_buckets = buckets;
        for (operator, value) in [
            ("eq", "ERROR"),
            ("in", "AUDIT"),
            ("not_exists", ""),
            ("eq", "ABSENT"),
        ] {
            q.filters = vec![Filter {
                field: "level".into(),
                operator: operator.into(),
                values: vec![value.into()],
                text: false,
            }];
            compare_scan(&store, &q)?;
        }
    }
    q.filters.clear();
    q.histogram_buckets = 1;
    let entry = files(&store.shared, &[])?.remove(0);
    let key = entry.key();
    let original = store.shared.get(LOG_FILE_AGGREGATES, &key)?.unwrap();
    let mut tx = Batch::default();
    tx.delete(LOG_FILE_AGGREGATES, key.clone());
    store.shared.commit(tx)?;
    compare_scan(&store, &q)?;
    let inventory = archive::inventory(&store)?;
    logs::scan::backfill(&store)?;
    assert_eq!(store.shared.get(LOG_FILE_AGGREGATES, &key)?, Some(original));
    assert!(
        archive::inventory(&store)?
            .changes(Some(&inventory.days))
            .is_empty()
    );
    archive::maintain(&store, DAY * 2)?;
    let output = files(&store.shared, &[])?;
    assert_eq!(output.len(), 1);
    assert_eq!(output[0].level, 2);
    assert_eq!(
        store.shared.keys(LOG_FILE_AGGREGATES, &[])?,
        [output[0].key()]
    );
    compare_scan(&store, &q)?;
    archive::maintain(&store, DAY * 31)?;
    assert!(store.shared.keys(LOG_FILE_AGGREGATES, &[])?.is_empty());
    Ok(())
}

#[test]
fn spool_retries_incomplete_frames_and_tracks_the_collector_marker() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let dir = store.logs.join("22");
    fs::create_dir_all(&dir)?;
    let path = dir.join("19700101_0000.wal");
    let mut wal = fs::File::create(&path)?;
    let q = minute_query();
    wal.write_all(&frame(130_000, 1, "first"))?;
    let tail = frame(70_000, 2, "late");
    wal.write_all(&tail[..20])?;
    logs::spool::refresh(&store)?;
    assert_eq!(compare_scan(&store, &q)?.stats.matched, 1);
    wal.write_all(&tail[20..])?;
    wal.write_all(&frame(131_000, 3, "third"))?;
    assert_eq!(compare_scan(&store, &q)?.stats.matched, 3);
    fs::write(&path, frame(135_000, 4, "shorter"))?;
    assert_eq!(compare_scan(&store, &q)?.stats.matched, 1);
    let replacement = dir.join("replacement");
    fs::write(&replacement, frame(75_000, 5, "replacement file"))?;
    fs::rename(&replacement, &path)?;
    assert_eq!(compare_scan(&store, &q)?.records[0].seq, 5);
    archive::maintain(&store, 300_000)?;
    let mut wal = fs::File::options().append(true).open(&path)?;
    wal.write_all(&frame(74_000, 6, "after commit"))?;
    assert_eq!(compare_scan(&store, &q)?.stats.matched, 2);
    drop(store);
    let store = fixture(&root)?;
    assert_eq!(compare_scan(&store, &q)?.stats.matched, 2);
    Ok(())
}

#[test]
fn high_cardinality_levels_fall_back_to_scanning() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let dir = store.logs.join("22");
    fs::create_dir_all(&dir)?;
    let mut wal = fs::File::create(dir.join("19700101_0000.wal"))?;
    for seq in 0..70 {
        wal.write_all(&frame(
            90_000,
            seq,
            &format!(r#"{{"level":"custom{seq}"}}"#),
        ))?;
    }
    let q = minute_query();
    assert_eq!(compare_scan(&store, &q)?.stats.matched, 70);
    archive::maintain(&store, 300_000)?;
    assert_eq!(compare_scan(&store, &q)?.stats.matched, 70);
    Ok(())
}

#[test]
fn sparse_and_dense_live_levels_share_the_same_minute() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let store = fixture(&root)?;
    let dir = store.logs.join("22");
    fs::create_dir_all(&dir)?;
    let mut wal = fs::File::create(dir.join("19700101_0000.wal"))?;
    for seq in 0..100 {
        let line = if seq % 10 == 0 {
            r#"{"level":"error"}"#
        } else {
            r#"{"level":"info"}"#
        };
        wal.write_all(&frame(90_000, seq, line))?;
    }
    let mut q = minute_query();
    for (value, n) in [("ERROR", 10), ("INFO", 90)] {
        q.filters = vec![Filter {
            field: "level".into(),
            operator: "eq".into(),
            values: vec![value.into()],
            text: false,
        }];
        let result = compare_scan(&store, &q)?;
        assert_eq!(result.stats.matched, n);
        assert_eq!(result.stats.scanned, 100);
    }
    q.filters.clear();
    assert_eq!(compare_scan(&store, &q)?.stats.matched, 100);
    Ok(())
}
