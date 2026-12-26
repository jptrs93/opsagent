use super::*;
use rusqlite::params;
use serde_json::json;
use worker_store::series::REPORTS;

// The schema is the one the Go worker creates its log index with.
const LOG_SCHEMA: &str = include_str!("../../../../backend/storage/logdb/sql/schema.sql");

// The schema is the one the Go worker creates its store with.
const SCHEMA: &str = include_str!("../../../../backend/storage/secondarydb/sq/sql/schema.sql");

const INSERT: &str = "INSERT INTO scheduled_instance_status (scheduled_instance_id, version, \
    updated_at, preparer_artifact, preparer_inputs_status, preparer_image_status, runner_pid, \
    runner_artifact, runner_status, runner_num_restarts, runner_last_restart_at, \
    runner_extra_blob, runner_exit_code, runner_crash_reason, runner_devices) \
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)";

fn go_worker(data: &Path, node: Option<u64>) -> Connection {
    let db = Connection::open(data.join(SOURCE)).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    db.execute("INSERT INTO local_kv VALUES ('format_version', x'35')", [])
        .unwrap();
    if let Some(node) = node {
        db.execute(
            "INSERT INTO local_kv VALUES ('node_id', ?1)",
            [node.to_string().into_bytes()],
        )
        .unwrap();
    }
    db
}

fn assign(db: &Connection, node: u64, instance: u64) {
    let path = [3, node, 4, instance].map(u64::to_be_bytes).concat();
    db.execute("INSERT INTO projection_tree VALUES (?1, 1, x'00')", [path])
        .unwrap();
}

fn running(db: &Connection, instance: u64, version: u32, restarts: u32) {
    db.execute(
        INSERT,
        params![
            instance as i64,
            version,
            1_765_962_000_123_456_789_i64,
            "registry.example/app@sha256:abc",
            2,
            4,
            4242,
            "registry.example/app@sha256:abc",
            2,
            restarts,
            1_765_962_000_500_i64,
            b"".as_slice(),
            None::<i64>,
            0,
            ""
        ],
    )
    .unwrap();
}

fn reports(data: &Path, node: u64) -> Vec<(u64, u32, Value)> {
    let store = Shared::open(data, node).unwrap();
    store
        .records(REPORTS, &[])
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                u64::from_be_bytes(r.key[..8].try_into().unwrap()),
                u32::from_be_bytes(r.key[8..].try_into().unwrap()),
                serde_json::from_slice(&r.bytes).unwrap(),
            )
        })
        .collect()
}

#[test]
fn the_last_status_of_each_assigned_instance_is_imported() {
    let dir = tempfile::tempdir().unwrap();
    let db = go_worker(dir.path(), Some(7));
    assign(&db, 7, 40);
    assign(&db, 7, 41);
    assign(&db, 8, 42);
    running(&db, 40, 3, 0);
    running(&db, 40, 4, 2);
    running(&db, 42, 1, 0);
    running(&db, 99, 5, 0);
    // The proxy of the node reports under instance 1 and is no assignment.
    running(&db, 1, 9, 0);
    drop(db);

    assert_eq!(import(dir.path(), 7).unwrap().statuses, 1);
    let want = json!({
        "instance_id": 40,
        "updated_at": "2025-12-17T09:00:00.123456789Z",
        "preparer": {"artifact": "registry.example/app@sha256:abc", "inputs": 2, "image": 4},
        "runner": {
            "running_pid": 4242,
            "running_artifact": "registry.example/app@sha256:abc",
            "status": 2,
            "number_of_restarts": 2,
            "last_restart_at": "2025-12-17T09:00:00.5Z",
            "crash_reason": 0,
        },
    });
    assert_eq!(reports(dir.path(), 7), vec![(40, 4, want)]);
    assert!(!dir.path().join(STAGING).exists());
}

#[test]
fn a_half_nothing_reported_and_the_lists_of_a_crash_keep_their_form() {
    let dir = tempfile::tempdir().unwrap();
    let db = go_worker(dir.path(), None);
    assign(&db, 2, 50);
    assign(&db, 2, 51);
    assign(&db, 2, 52);
    db.execute(
        INSERT,
        params![
            50,
            1,
            0,
            "",
            1,
            0,
            None::<i64>,
            None::<String>,
            None::<i64>,
            None::<i64>,
            None::<i64>,
            b"".as_slice(),
            None::<i64>,
            0,
            ""
        ],
    )
    .unwrap();
    db.execute(
        INSERT,
        params![
            51,
            6,
            5,
            "image:1",
            2,
            4,
            None::<i64>,
            "image:1",
            5,
            3,
            None::<i64>,
            br#"["no route"]"#.as_slice(),
            137,
            6,
            r#"["GPU-0"]"#
        ],
    )
    .unwrap();
    drop(db);

    assert_eq!(import(dir.path(), 2).unwrap().statuses, 2);
    let stored = reports(dir.path(), 2);
    assert_eq!(
        stored[0],
        (50, 1, json!({"instance_id": 50, "preparer": {"inputs": 1}}))
    );
    assert_eq!(
        stored[1].2["runner"],
        json!({
            "running_artifact": "image:1",
            "status": 5,
            "number_of_restarts": 3,
            "exit_code": 137,
            "crash_reason": 6,
            "devices": ["GPU-0"],
        })
    );
}

#[test]
fn an_existing_store_and_the_store_of_another_node_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let db = go_worker(dir.path(), Some(7));
    assign(&db, 7, 40);
    assign(&db, 9, 40);
    running(&db, 40, 4, 0);
    assert_eq!(import(dir.path(), 9).unwrap(), Imported::default());
    assert!(!dir.path().join("worker-9.matdb").exists());

    assert_eq!(import(dir.path(), 7).unwrap().statuses, 1);
    running(&db, 40, 5, 1);
    assert_eq!(import(dir.path(), 7).unwrap(), Imported::default());
    assert_eq!(reports(dir.path(), 7)[0].1, 4);
}

#[test]
fn a_directory_with_no_go_worker_imports_nothing_and_another_format_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(import(dir.path(), 7).unwrap(), Imported::default());
    assert_eq!(adopt_identity(dir.path()).unwrap(), None);
    let db = go_worker(dir.path(), Some(7));
    db.execute(
        "UPDATE local_kv SET value = x'34' WHERE key = 'format_version'",
        [],
    )
    .unwrap();
    assert!(import(dir.path(), 7).is_err());
    assert!(adopt_identity(dir.path()).is_err());
}

#[test]
fn the_keys_of_a_go_worker_are_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    drop(go_worker(data, Some(7)));
    fs::create_dir(data.join("tls")).unwrap();
    fs::write(data.join("tls/node.key"), "key").unwrap();
    let refused = adopt_identity(data).unwrap_err();
    assert_eq!(refused.to_string(), KEYS_NOT_CONVERTED);
    assert!(!data.join("member").exists() && !data.join("node.seed").exists());
}

#[test]
#[ignore = "the conversion of a Go worker's keys to a node seed is not written yet"]
fn the_identity_of_a_go_worker_becomes_the_member() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    drop(go_worker(data, Some(7)));
    fs::create_dir(data.join("tls")).unwrap();
    fs::write(data.join("tls/node.key"), "key").unwrap();
    fs::write(data.join("tls/node.crt"), "certificate").unwrap();
    fs::write(data.join("tls/ca.crt"), "authority").unwrap();

    assert_eq!(adopt_identity(data).unwrap(), Some(7));
    let member = data.join("member");
    let read = |name: &str| fs::read_to_string(member.join(name)).unwrap();
    assert_eq!(
        (
            read("key.pem"),
            read("cert.pem"),
            read("ca.pem"),
            read("node.id")
        ),
        (
            "key".into(),
            "certificate".into(),
            "authority".into(),
            "7".into()
        )
    );
    use std::os::unix::fs::PermissionsExt;
    let mode = |name: &str| {
        fs::metadata(member.join(name))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!((mode(""), mode("key.pem")), (0o700, 0o600));

    // A member is never replaced.
    fs::write(data.join("tls/node.key"), "another").unwrap();
    assert_eq!(adopt_identity(data).unwrap(), None);
    assert_eq!(read("key.pem"), "key");
}

#[test]
fn an_invite_and_the_node_of_a_primary_adopt_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    drop(go_worker(data, None));
    assert_eq!(adopt_identity(data).unwrap(), None);
    assert!(!data.join("member").exists());

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    drop(go_worker(data, Some(7)));
    fs::create_dir(data.join("member")).unwrap();
    fs::write(data.join("member/invite"), "https://primary.example/invite").unwrap();
    assert_eq!(adopt_identity(data).unwrap(), None);
    assert!(!data.join("member/node.id").exists());
}

fn go_archive(data: &Path) -> Connection {
    let mut archive = data.as_os_str().to_owned();
    archive.push(ARCHIVE);
    fs::create_dir(&archive).unwrap();
    let db = Connection::open(Path::new(&archive).join(INDEX)).unwrap();
    db.execute_batch(LOG_SCHEMA).unwrap();
    db
}

fn log_file(db: &Connection, deployment: u64, seq: i64, level: u32, sha256: &str) -> i64 {
    db.execute(
        "INSERT INTO log_files (deployment_id, day, level, node, seq, min_time, max_time, \
            row_count, byte_size, created_at, sha256) VALUES (?1, 20439, ?2, 7, ?3, ?4, ?5, 12, 4096, 1765962001, ?6)",
        params![
            deployment as i64,
            level,
            seq,
            1_765_962_000_000_000_000_i64 + seq,
            1_765_962_060_000_000_000_i64 + seq,
            sha256
        ],
    )
    .unwrap();
    db.last_insert_rowid()
}

fn log_key(db: &Connection, file: i64, key: &str, kind: u8, rows: u64) {
    db.execute(
        "INSERT INTO log_file_keys VALUES (?1, ?2, ?3, 1, ?4)",
        params![file, key, kind, rows as i64],
    )
    .unwrap();
}

#[test]
fn the_log_index_of_a_go_worker_is_imported_with_its_keys_and_markers() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    fs::create_dir(&data).unwrap();
    let db = go_archive(&data);
    let sealed = log_file(&db, 42, 3, 2, "ab12");
    log_file(&db, 42, 4, 1, "");
    let other = log_file(&db, 0, 1, 1, "");
    log_key(&db, sealed, "msg", 0, 12);
    log_key(&db, sealed, "status", 1, 9);
    log_key(&db, sealed, "status", 0, 3);
    log_key(&db, other, "msg", 0, 12);
    db.execute(
        "INSERT INTO log_stream_commit_marker VALUES (42, 20439, 17, 1765962060000000004, 8192, 1765962061, '20251217_0830.wal')",
        [],
    )
    .unwrap();
    drop(db);

    let imported = import(&data, 7).unwrap();
    assert_eq!(
        imported,
        Imported {
            statuses: 0,
            log_files: 3,
            log_markers: 1
        }
    );
    let store = Shared::open(&data, 7).unwrap();
    let files = logs::files(&store, &[]).unwrap();
    assert_eq!(
        files
            .iter()
            .map(|f| (f.deployment, f.seq, f.level, f.sha256.as_str()))
            .collect::<Vec<_>>(),
        vec![(0, 1, 1, ""), (42, 3, 2, "ab12"), (42, 4, 1, "")]
    );
    let file = &files[1];
    assert_eq!(
        (file.day, file.node, file.rows, file.size, file.created_at),
        (20439, 7, 12, 4096, 1_765_962_001)
    );
    assert_eq!(
        file.name(),
        "L2_1765962000000-1765962060000_n7_3.parquet",
        "the index names the file the Go worker wrote"
    );
    assert_eq!(
        file.variants(&store).unwrap(),
        vec![
            Variant {
                key: "msg".into(),
                kind: 0,
                placement: 1,
                rows: 12
            },
            Variant {
                key: "status".into(),
                kind: 0,
                placement: 1,
                rows: 3
            },
            Variant {
                key: "status".into(),
                kind: 1,
                placement: 1,
                rows: 9
            },
        ]
    );
    assert!(files[2].variants(&store).unwrap().is_empty());
    assert_eq!(
        Marker::load(&store, 42).unwrap(),
        Some(Marker {
            day: 20439,
            bucket: 17,
            record_time: 1_765_962_060_000_000_004,
            byte_offset: 8192,
            updated_at: 1_765_962_061,
            file: "20251217_0830.wal".into(),
        })
    );
    assert_eq!(Marker::load(&store, 0).unwrap(), None);
    drop(store);

    // The store exists, so a later start imports nothing over it.
    assert_eq!(import(&data, 7).unwrap(), Imported::default());
}

#[test]
fn statuses_and_the_log_index_are_imported_into_one_store() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    fs::create_dir(&data).unwrap();
    let db = go_worker(&data, Some(7));
    assign(&db, 7, 40);
    running(&db, 40, 4, 2);
    drop(db);
    let index = go_archive(&data);
    log_file(&index, 42, 3, 2, "ab12");
    drop(index);

    assert_eq!(import(&data, 9).unwrap(), Imported::default());
    assert!(!data.join("worker-9.matdb").exists());
    assert_eq!(
        import(&data, 7).unwrap(),
        Imported {
            statuses: 1,
            log_files: 1,
            log_markers: 0
        }
    );
    assert_eq!(reports(&data, 7).len(), 1);
    assert!(log_index(&root.path().join("none")).unwrap() == LogIndex::default());
}
