//! Go test overlays exercise the real collectors and query engines without
//! adding a dependency on Rust to either Go package.
use super::*;
use crate::disk::DAY;
use serde_json::json;
use std::{fs, process::Command};

fn go(root: &Path, check: bool) -> io::Result<()> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let backend = crate_dir.join("../../../backend").canonicalize()?;
    let overlay = root.join("overlay.json");
    let mut replace = std::collections::BTreeMap::new();
    for (package, test) in [("log/logmanager", "log"), ("metrics/metricstore", "metric")] {
        replace.insert(
            backend.join(format!("lib/{package}/rust_files_test.go")),
            crate_dir.join(format!("tests/go/{test}_test.go")),
        );
    }
    fs::write(&overlay, serde_json::to_vec(&json!({"Replace":replace}))?)?;
    let status = Command::new("go")
        .current_dir(backend)
        .env("WORKER_FIXTURE", root.join("node"))
        .env("CHECK", if check { "yes" } else { "" })
        .args(["test", "-overlay"])
        .arg(overlay)
        .args([
            "-count=1",
            "-run",
            "^TestWorkerFiles$",
            "./lib/log/logmanager",
            "./lib/metrics/metricstore",
        ])
        .status()?;
    assert!(status.success());
    Ok(())
}

#[tokio::test]
#[ignore = "requires Go and the backend module"]
async fn go_to_rust_and_back() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    go(root, false)?;
    let data = root.join("node");

    let store = Store::open(&data, 7)?;
    let t = 1781532000000;
    // The two collectors have independent indexes. Give each the fixture
    // metadata of the other writer, without migrating a worker database.
    let day = (t / DAY) as u32;
    let dir = store.archive.join("42/20260615");
    let path = fs::read_dir(&dir)?.next().unwrap()?.path();
    let name = path.file_stem().unwrap().to_str().unwrap();
    let seq = name.rsplit_once('_').unwrap().1.parse()?;
    let go_file = worker_store::logs::File {
        deployment: 42,
        node: 7,
        level: 1,
        day,
        seq,
        min_time: t * 1_000_000 + 1_123_456_789,
        max_time: (t + 2000) * 1_000_000,
        rows: 2,
        size: path.metadata()?.len(),
        created_at: t,
        sha256: String::new(),
    };
    assert_eq!(go_file.name(), path.file_name().unwrap().to_str().unwrap());
    let keys = [("count", 0), ("ok", 2), ("n", 1)].map(|(key, kind)| worker_store::logs::Variant {
        key: key.into(),
        kind,
        placement: 0,
        rows: 1,
    });
    // An unindexed Go file is not an abandoned Rust output.
    fs::File::open(&path)?.set_modified(std::time::SystemTime::UNIX_EPOCH)?;
    logs::collector::reconcile(&store, t)?;
    assert!(path.exists());
    let mut batch = Batch::default();
    go_file.insert(&mut batch, &keys)?;
    store.shared.commit(batch)?;
    let scope = WorkloadFilter {
        deployment_id: Some(42),
        version: None,
        node_id: Some(7),
        instance_id: None,
        component: None,
        run: None,
    };
    let time = TimeRange {
        start: Some(t),
        end: Some(t + 3_600_000),
    };
    let logs = || {
        logs::query(
            &store,
            LogQuery {
                time: time.clone(),
                scope: scope.clone(),
                include_raw: true,
                limit: 100,
                filters: vec![],
                histogram_buckets: 0,
                newest_first: false,
                accept_compression: None,
            },
        )
    };
    let check = |nodes: bool, count: u64| -> io::Result<()> {
        let scope = if nodes {
            MetricsQueryScope::Nodes(Nodes { node_id: Some(7) })
        } else {
            MetricsQueryScope::WorkloadFilter(scope.clone())
        };
        let result = metrics::query(
            &store,
            MetricsQuery {
                scope,
                fields: vec![],
                mode: MetricsQueryMode::Range(MetricsQueryRange {
                    time: time.clone(),
                    step_ms: 10000,
                }),
            },
        )?;
        let MetricResultsData::Range(r) = result.data else {
            panic!()
        };
        assert_eq!(r.scanned_rows, count);
        let cpu = r
            .series
            .iter()
            .find(|s| s.field == "cpu_usage_usec")
            .unwrap();
        assert_eq!(cpu.values[0], Some(1.));
        if !nodes {
            assert_eq!(
                r.series
                    .iter()
                    .find(|s| s.field == "psi_cpu_full_avg10")
                    .unwrap()
                    .values[1],
                Some(2.5)
            )
        }
        Ok(())
    };
    let before = logs()?.records;
    assert_eq!(
        before
            .iter()
            .map(|r| r.message.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    for nodes in [true, false] {
        check(nodes, 2)?
    }
    store.ingest("metrics",json!([{"Time":"2026-06-15T14:00:20Z","Key":{"DeploymentID":42,"InstanceID":8,"DeploymentVersion":0,"Ordinal":0,"Run":0},"Cgroup":{"CPU":{"UsageUsec":20}}}])).await?;
    store.ingest("node_metrics",json!({"Time":"2026-06-15T14:00:20Z","CPU":{"UsageUsec":20},"ExtraFS":{"/vol":{"TotalBytes":512}}})).await?;
    logs::collector::maintain(&store, t + 3_700_000)?;
    for table in [metrics::Table::Run, metrics::Table::Node] {
        table.maintain(&store, t + DAY)?
    }
    assert_eq!(logs()?.records, before);
    for nodes in [true, false] {
        check(nodes, 3)?
    }
    // Mix the writers in the following day's open WAL as well.
    store.ingest("metrics",json!([{"Time":"2026-06-16T01:00:10Z","Key":{"DeploymentID":42,"InstanceID":8,"DeploymentVersion":0,"Ordinal":0,"Run":0},"Cgroup":{"CPU":{"UsageUsec":30}}}])).await?;
    store.ingest("node_metrics",json!({"Time":"2026-06-16T01:00:10Z","CPU":{"UsageUsec":30},"ExtraFS":{"/vol":{"TotalBytes":512}}})).await?;
    for (table, dep) in [(metrics::Table::Run, 42), (metrics::Table::Node, 0)] {
        let mut times = vec![];
        table.scan(&store, dep, t, t + DAY, |m| {
            times.push(m.time);
            Ok(())
        })?;
        times.sort_unstable();
        assert_eq!(times, [t, t + 10000, t + 20000, t + 39600000, t + 39610000]);
    }
    let files = worker_store::logs::files(&store.shared, &[])?;
    assert_eq!(files.len(), 2);
    let rust = files.iter().find(|f| f.seq != seq).unwrap();
    let keys = rust.variants(&store.shared)?;
    assert!(keys.iter().any(|k| k.key == "z" && k.placement == 1));
    let fixture = json!({"seq":rust.seq,"size":rust.size,"keys":keys});
    fs::write(data.join("rust.json"), serde_json::to_vec(&fixture)?)?;
    // Both engines get the same L1 inputs before either sweep reclaims them.
    logs::collector::maintain(&store, t + DAY)?;
    let merged = worker_store::logs::files(&store.shared, &[])?;
    assert_eq!(merged.len(), 1);
    assert_eq!((merged[0].level, merged[0].rows), (2, 3));
    assert_eq!(logs()?.records, before);
    drop(store);
    go(root, true)?;
    Ok(())
}
