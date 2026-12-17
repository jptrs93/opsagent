use super::*;
use blocklog::{Appender, Log as DiskLog, TenantId};
use std::{fs, thread};

const A: TenantId = [1; 32];
const B: TenantId = [2; 32];
struct Directory(PathBuf);
impl Directory {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("engine-log-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn start(&self) -> io::Result<(Appender, thread::JoinHandle<()>)> {
        DiskLog::open(&self.0, 1024 * 1024)?.start(64 * 1024)
    }
    fn engine(&self, n: u8) -> Result<Engine> {
        Engine::create(
            self.0.join(format!("{n}.mat")),
            PageSize::new(16384).unwrap(),
        )
    }
    fn reopen(&self, n: u8) -> Result<Engine> {
        Engine::open(
            self.0.join(format!("{n}.mat")),
            PageSize::new(16384).unwrap(),
        )
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn sign(p: &Proposal) -> io::Result<NonEmptyBytes> {
    Ok(NonEmptyBytes(p.block_seq.0.to_be_bytes().to_vec()))
}

fn first(engine: &mut Engine) -> Result<Vec<u64>> {
    engine.start_primary(1, 1, 0)?;
    let mut replies = Vec::new();
    for name in ["default", "web"] {
        let ids = engine.submit_fixture(10, op(vec![create(name)]), |_, _| Ok(()))?;
        replies.push(ids[0].entity_id);
    }
    Ok(replies)
}

#[test]
fn holds_replies_and_applies_one_batch_per_tenant_after_durability() -> Result<()> {
    let dir = Directory::new("batch");
    let (appender, thread) = dir.start()?;
    let reader = appender.reader.clone();
    let mut writer = Committer::new(appender);
    for id in [A, B] {
        writer.attach(id, dir.engine(id[0])?, |_, _| unreachable!())?;
        assert!(writer.run(id, first, sign)?.is_none());
        assert!(writer.ready(&id).is_none());
    }
    for id in [A, B] {
        let done = writer.wait()?.unwrap();
        assert_eq!(done.tenant, id);
        assert_eq!(done.replies, [1, 2]);
        let events = &done.block.core.as_ref().unwrap().events;
        assert_eq!(events.len(), 4);
        for pair in events.as_chunks::<2>().0 {
            assert_eq!(pair[0].header.operation_id, submission::ENTITY_WRITES);
            assert_eq!(
                pair[1].header.operation_id,
                crate::operations::system::PREPARE_CUSTODY
            );
            assert_eq!(pair[1].header.author_kind, AuthorKind::Node);
        }
        assert_eq!(reader.head(&id), 1);
        let engine = writer.ready(&id).unwrap();
        assert_eq!(engine.head().unwrap().block_seq.0, 1);
        assert_eq!(
            engine.indexes().laws.names.space(&Label("web".into())),
            Some(2)
        );
    }
    assert!(writer.wait()?.is_none());
    let empty = writer.run(
        A,
        |e| {
            e.wake(20)?;
            Ok(vec![])
        },
        |_| unreachable!(),
    )?;
    assert_eq!(empty, Some(vec![]));
    assert_eq!(reader.head(&A), 1);
    assert!(
        writer
            .run(
                A,
                |e| {
                    e.submit_fixture(30, op(vec![rename(2, "new", 2)]), |_, _| Ok(()))?;
                    Ok(vec![2])
                },
                sign
            )?
            .is_none()
    );
    assert_eq!(writer.wait()?.unwrap().block.block_seq.0, 2);
    assert_eq!(reader.head(&B), 1);
    writer.detach(&A).close()?;
    writer.detach(&B).close()?;
    drop(writer);
    thread.join().unwrap();
    Ok(())
}

#[test]
fn restart_replays_durable_block_even_if_notice_was_never_processed() -> Result<()> {
    let dir = Directory::new("recover");
    let (appender, thread) = dir.start()?;
    let mut writer = Committer::new(appender);
    writer.attach(A, dir.engine(1)?, |_, _| unreachable!())?;
    writer.run(A, first, sign)?;
    writer.wait()?.unwrap();
    writer.run(
        A,
        |e| {
            e.sync()?;
            e.submit_fixture(110, op(vec![rename(2, "after", 2)]), |_, _| Ok(()))?;
            Ok(vec![])
        },
        sign,
    )?;
    drop(writer);
    thread.join().unwrap();

    let (appender, thread) = dir.start()?;
    let mut writer = Committer::<()>::new(appender);
    let e = dir.reopen(1)?;
    assert_eq!(e.head().unwrap().block_seq.0, 1);
    let mut verified = vec![];
    writer.attach(A, e, |id, block| {
        assert_eq!(*id, A);
        verified.push(block.block_seq.0);
        Ok(())
    })?;
    assert_eq!(verified, [1, 2]);
    let e = writer.ready(&A).unwrap();
    assert_eq!(e.head().unwrap().block_seq.0, 2);
    assert_eq!(
        e.latest::<Space>(2)?.unwrap().value,
        Some(space(2, "after"))
    );
    assert!(matches!(
        writer.attach(B, dir.reopen(1)?, |_, _| Ok(())),
        Err(Error::Chain(_))
    ));
    drop(writer);
    thread.join().unwrap();
    Ok(())
}

#[test]
fn refused_turn_and_signing_failure_release_claims_before_the_next_turn() -> Result<()> {
    let dir = Directory::new("failed");
    let (appender, thread) = dir.start()?;
    let mut writer = Committer::new(appender);
    writer.attach(A, dir.engine(1)?, |_, _| unreachable!())?;
    assert!(matches!(
        writer.run(A, first, |_| Err(io::Error::other("key unavailable"))),
        Err(Error::Log(_))
    ));
    assert!(
        writer
            .run(
                A,
                |e| {
                    e.submit_fixture(11, op(vec![create("default")]), |_, _| Ok(()))?;
                    Err(Error::Denied)
                },
                sign
            )
            .is_err()
    );
    assert!(writer.ready(&A).unwrap().head().is_none());
    assert!(writer.try_accept()?.is_none());
    assert!(
        writer
            .run(
                A,
                |e| {
                    let reply = e.submit_fixture(12, op(vec![create("default")]), |_, _| Ok(()))?;
                    Ok(vec![reply[0].entity_id])
                },
                sign
            )?
            .is_none()
    );
    assert_eq!(writer.wait()?.unwrap().replies, [1]);
    drop(writer);
    thread.join().unwrap();
    Ok(())
}

#[test]
fn several_engine_threads_share_one_log_and_keep_independent_sequences() -> Result<()> {
    let dir = Directory::new("threads");
    let (appender, worker) = dir.start()?;
    thread::scope(|scope| {
        let mut threads = Vec::new();
        for n in 1..=4 {
            let handle = appender.clone();
            let dir = &dir;
            threads.push(scope.spawn(move || -> Result<()> {
                let id = [n; 32];
                let mut writer = Committer::new(handle);
                writer.attach(id, dir.engine(n)?, |_, _| unreachable!())?;
                writer.run(id, first, sign)?;
                for seq in 1..=10 {
                    let done = loop {
                        if let Some(done) = writer.try_accept()? {
                            break done;
                        }
                        thread::park();
                    };
                    assert_eq!(done.tenant, id);
                    assert_eq!(done.block.block_seq.0, seq);
                    if seq < 10 {
                        writer.run(
                            id,
                            |e| {
                                e.submit_fixture(
                                    10 + seq as i64,
                                    op(vec![create(&format!("space-{seq}"))]),
                                    |_, _| Ok(()),
                                )?;
                                Ok(vec![seq])
                            },
                            sign,
                        )?;
                    }
                }
                writer.detach(&id).close()
            }));
        }
        for t in threads {
            t.join().unwrap().unwrap();
        }
    });
    drop(appender);
    worker.join().unwrap();
    let log = DiskLog::open(&dir.0, 1024 * 1024)?;
    for n in 1..=4 {
        assert_eq!(log.reader().head(&[n; 32]), 10);
        assert_eq!(dir.reopen(n)?.head().unwrap().block_seq.0, 10);
    }
    Ok(())
}

#[test]
fn rejects_an_unauthenticated_or_divergent_anchor() -> Result<()> {
    let dir = Directory::new("anchor");
    let (appender, worker) = dir.start()?;
    let mut writer = Committer::new(appender);
    writer.attach(A, dir.engine(1)?, |_, _| unreachable!())?;
    writer.run(A, first, sign)?;
    writer.wait()?.unwrap();
    writer.detach(&A).close()?;
    assert!(matches!(
        writer.attach(A, dir.reopen(1)?, |_, _| Err(Error::Denied)),
        Err(Error::Denied)
    ));

    let mut other = dir.engine(2)?;
    other.start_primary(1, 1, 0)?;
    other.submit_fixture(1, op(vec![create("default")]), |_, _| Ok(()))?;
    other.commit(&mut Log::default())?;
    other.close()?;
    assert!(matches!(
        writer.attach(A, dir.reopen(2)?, |_, _| Ok(())),
        Err(Error::Chain(_))
    ));
    drop(writer);
    worker.join().unwrap();
    Ok(())
}

#[test]
fn catch_up_checks_the_outer_sequence_and_protocol_before_replay() -> Result<()> {
    let dir = Directory::new("sequence");
    let mut log = DiskLog::open(&dir.0, 4096)?;
    let mut other = dir.engine(3)?;
    first(&mut other)?;
    let mut block = other.commit(&mut Log::default())?.unwrap();
    block.block_seq = PositiveU64(2);
    log.append(&[
        blocklog::Record::encode(A, 1, crate::commit::BLOCK_VERSION, |out| {
            encode_block(&block, out)
        })?,
        blocklog::Record::encode(B, 1, 2, |out| encode_block(&block, out))?,
    ])?;
    let (appender, worker) = log.start(4096)?;
    let mut writer = Committer::<()>::new(appender);
    for (tenant, expected) in [
        (A, "outer header and block sequence disagree"),
        (B, "unsupported tenant block version"),
    ] {
        assert!(matches!(
            writer.attach(tenant, dir.engine(tenant[0])?, |_, _| unreachable!()),
            Err(Error::Chain(message)) if message == expected
        ));
    }
    drop(writer);
    worker.join().unwrap();
    Ok(())
}

#[test]
fn completion_collapses_intermediate_entity_versions_and_keeps_deletions() -> Result<()> {
    let dir = Directory::new("entity-changes");
    let (appender, worker) = dir.start()?;
    let mut writer = Committer::new(appender);
    writer.attach(A, dir.engine(1)?, |_, _| unreachable!())?;
    writer.run(
        A,
        |engine| {
            first(engine)?;
            engine.submit_fixture(10, op(vec![create("retired")]), |_, _| Ok(()))?;
            Ok(())
        },
        sign,
    )?;
    let initial = writer.wait()?.unwrap();
    assert_eq!(
        initial.changes[&SPACE][&2],
        EntityChange {
            previous: None,
            version: 1,
            deleted: false
        }
    );
    writer.run(
        A,
        |engine| {
            engine.submit_fixture(11, op(vec![rename(2, "before", 2)]), |_, _| Ok(()))?;
            engine.submit_fixture(
                11,
                op(vec![
                    rename(2, "after", 3),
                    Mutation::Delete {
                        entity_type: EntityType::Space,
                        id: 3,
                        version: 2,
                    },
                ]),
                |_, _| Ok(()),
            )?;
            Ok(())
        },
        sign,
    )?;
    let done = writer.wait()?.unwrap();
    assert_eq!(done.changes[&SPACE].len(), 2);
    assert_eq!(
        done.changes[&SPACE][&2],
        EntityChange {
            previous: Some(1),
            version: 3,
            deleted: false
        }
    );
    assert_eq!(
        done.changes[&SPACE][&3],
        EntityChange {
            previous: Some(1),
            version: 2,
            deleted: true
        }
    );
    writer.detach(&A).close()?;
    drop(writer);
    worker.join().unwrap();
    Ok(())
}

#[test]
fn historical_control_exceptions_do_not_authorize_live_successors() -> Result<()> {
    use crate::control::ControlVerification::*;
    let dir = Directory::new("historical-control");
    let mut disk = DiskLog::open(&dir.0, 1024 * 1024)?;
    let mut engine = dir.engine(1)?;
    let (mut record, leader, _) = super::authority::trusted_genesis()?;
    let tenant = record.statement.digest();
    engine.apply_control(1, &tenant, record.clone(), vec![leader])?;
    let mut log = Log::default();
    let first = engine.commit(&mut log)?.unwrap();

    // Construct an old unsigned successor directly, outside live admission.
    record.id = 2;
    record.statement.sequence.0 = 2;
    record.statement.parent = ControlStatementParent::ControlSuccessor(ControlSuccessor {
        previous_hash: tenant,
        resume_from: engine.block_reference().unwrap(),
    });
    assert!(
        engine
            .apply_control(2, &tenant, record.clone(), vec![])
            .is_err()
    );
    let mut w = engine.open_block(2, 2)?;
    let delta = w.prepare_changes([Mutation::Create(record.clone().into())])?;
    w.apply(
        EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            author_time: 2,
            session: None,
            operation_id: crate::control::APPLY_CONTROL,
        },
        None,
        delta,
    )?;
    let second = w.commit(&mut log)?;
    for b in [first, second] {
        disk.append(&[blocklog::Record::encode(
            tenant,
            b.block_seq.0,
            crate::commit::BLOCK_VERSION,
            |out| encode_block(&b, out),
        )?])?;
    }
    let reader = disk.reader();
    assert!(dir.engine(2)?.recover_controlled(&reader, tenant).is_err());
    let mut loaded = dir.engine(3)?;
    loaded.recover_history(&reader, tenant, Warn)?;
    assert_eq!(loaded.block_reference(), engine.block_reference());
    loaded.close()?;
    let mut reopened = dir.reopen(3)?;
    assert!(reopened.recover_controlled(&reader, tenant).is_err());
    reopened.recover_history(&reader, tenant, Disabled)?;
    let previous_hash = record.statement.digest();
    record.id = 3;
    record.statement.sequence.0 = 3;
    record.statement.parent = ControlStatementParent::ControlSuccessor(ControlSuccessor {
        previous_hash,
        resume_from: reopened.block_reference().unwrap(),
    });
    assert!(reopened.apply_control(3, &tenant, record, vec![]).is_err());
    Ok(())
}
