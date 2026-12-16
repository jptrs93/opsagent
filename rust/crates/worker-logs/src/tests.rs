use super::*;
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
    let wal = logs.join("20261214_1300.wal");
    let mut writer = fs::File::create(wal)?;
    let line = r#"{"msg":"accepted","level":"info","http":{"status":201}}"#;
    let mut bad = frame(900, 0, "corrupt");
    bad[10] ^= 1;
    writer.write_all(&bad)?;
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
    };
    {
        let mut db = store.db.lock().unwrap();
        logs::import(&mut db, &store.logs)?;
        let first = logs::query(&db, 7, q.clone())?;
        assert_eq!(first.records.len(), 1);
        assert_eq!(first.records[0].raw.as_ref().unwrap(), line.as_bytes());
        assert_eq!(first.records[0].fields["http.status"], "201");
    }
    drop(store);
    writer.write_all(&tail[12..])?;
    let store = Store::open(&dir, 7)?;
    let mut db = store.db.lock().unwrap();
    logs::import(&mut db, &store.logs)?;
    logs::import(&mut db, &store.logs)?;
    let before = logs::query(&db, 7, q.clone())?;
    assert_eq!(before.stats.matched, 2);
    assert_eq!(before.records[0].message, "refused");
    archive::compact(&mut db, 3600000)?;
    archive::compact(&mut db, 3600000)?;
    let (through, history) = archive::inventory(&db, 7, 0)?;
    assert!(archive::inventory(&db, 7, through)?.1.is_empty());
    let chunks = history[0].logs.as_ref().unwrap();
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].unredacted.row_count.0, 2);
    assert_eq!(logs::query(&db, 7, q.clone())?.records, before.records);
    q.filters.push(Filter {
        field: "http.status".into(),
        operator: "gte".into(),
        values: vec!["400".into()],
        text: false,
    });
    let result = logs::query(&db, 7, q)?;
    assert_eq!(result.records.len(), 1);
    assert_eq!(result.histogram.unwrap().counts_by_level["ERROR"], [0, 1]);
    Ok(())
}

#[tokio::test]
async fn cpu_rates_are_weighted_by_bucket_overlap_and_ignore_counter_resets() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), 7)?;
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
    let mut db = store.db.lock().unwrap();
    for _ in 0..2 {
        let MetricResultsData::Range(v) = metrics::query(&db, 7, query.clone())?.data else {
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
        archive::compact(&mut db, 3600000)?;
    }
    assert_eq!(
        archive::inventory(&db, 7, 0)?.1[0]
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
    let store = Store::open(dir.path(), 7)?;
    for n in [20, 10] {
        let timestamp =
            std::time::UNIX_EPOCH + std::time::Duration::from_secs((now_ms() / 1000 - n) as u64);
        let time = time::OffsetDateTime::from(timestamp)
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        store.ingest("node_metrics",json!({"Time":time,"Memory":{"Total":120,"Available":20},"CPU":{"UsageUsec":(20-n)*7}})).await?;
    }
    let q = MetricsQuery {
        scope: MetricsQueryScope::Nodes(Nodes { node_id: Some(7) }),
        mode: MetricsQueryMode::Latest(MetricsQueryLatest {}),
        fields: vec![],
    };
    let db = store.db.lock().unwrap();
    let MetricResultsData::Latest(v) = metrics::query(&db, 7, q)?.data else {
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
    store.assignments([(5, (22, 3, true))].into());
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
        store.preparing(5, false);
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
    let store = Store::open(dir.path(), 7)?;
    let logs = store.logs.join("22");
    fs::create_dir_all(&logs)?;
    let path = logs.join("20261201_1200.wal");
    let mut db = store.db.lock().unwrap();
    let mut file = fs::File::create(&path)?;
    const DAY: i64 = 86_400_000;
    file.write_all(&frame(100, 1, "a"))?;
    file.write_all(&frame(DAY + 100, 2, "b"))?;
    logs::import(&mut db, &store.logs)?;
    archive::compact(&mut db, DAY * 2)?;
    let (through, initial) = archive::inventory(&db, 7, 0)?;
    assert_eq!(initial.len(), 2);
    file.write_all(&frame(200, 3, "late"))?;
    file.set_modified(std::time::UNIX_EPOCH)?;
    drop(file);
    logs::import(&mut db, &store.logs)?;
    assert!(path.exists());
    archive::compact(&mut db, DAY * 2)?;
    let (new, changed) = archive::inventory(&db, 7, through)?;
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].from_day, 0);
    assert_eq!(changed[0].logs.as_ref().unwrap().len(), 2);
    logs::import(&mut db, &store.logs)?;
    assert!(!path.exists());
    assert!(archive::inventory(&db, 7, new)?.1.is_empty());
    Ok(())
}

#[tokio::test]
async fn sparse_volume_belongs_to_the_node_across_runs_and_expires() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), 7)?;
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
    let mut db = store.db.lock().unwrap();
    archive::compact(&mut db, 7_200_000)?;
    let MetricResultsData::Range(result) = metrics::query(&db, 7, query)?.data else {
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
