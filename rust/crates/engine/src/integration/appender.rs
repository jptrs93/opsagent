use super::*;
use blocklog::{Appender, Log as DiskLog, TenantId};
use datamodel::control::WriteTrust;
use std::{fs, thread};

const A: TenantId = [1; 32];
const B: TenantId = [2; 32];
pub(super) struct Directory(PathBuf);
impl Directory {
    pub(super) fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("engine-log-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    pub(super) fn start(&self) -> io::Result<(Appender, thread::JoinHandle<()>)> {
        DiskLog::open(&self.0, 1024 * 1024)?.start(64 * 1024)
    }
    pub(super) fn engine(&self, n: u8) -> Result<Engine> {
        Engine::create(
            self.0.join(format!("{n}.mat")),
            PageSize::new(16384).unwrap(),
        )
    }
    fn reopen(&self, n: u8) -> Result<Engine> {
        let mut engine = Engine::open(
            self.0.join(format!("{n}.mat")),
            PageSize::new(16384).unwrap(),
        )?;
        engine.fixture_unsigned = true;
        Ok(engine)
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

/// Found the cluster of a fresh engine in the block that its turn builds.
fn found(engine: &mut Engine, trust: WriteTrust) -> Result<()> {
    cluster::found_engine(engine, &cluster::default_founding(trust), vec![node()])
}

/// The seal of a leader whose writes are verified.
fn seal(p: &Proposal) -> io::Result<NonEmptyBytes> {
    let changes = cluster::default_founding(WriteTrust::VerifiedWrites).changes();
    let cluster = ::control::genesis(&changes, &[]).unwrap().cluster_id;
    let signature = cluster::pair(1).sign(&p.seal_digest(&cluster));
    Ok(NonEmptyBytes(signature.as_ref().to_vec()))
}

fn first(engine: &mut Engine) -> Result<Vec<u64>> {
    found(engine, WriteTrust::TrustedLeader)?;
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
        let events = &done.block.writes;
        assert_eq!(events.len(), 6);
        assert_eq!(events[0].header.operation_id, crate::control::APPLY_CONTROL);
        assert_eq!(
            events[1].header.operation_id,
            crate::operations::system::BOOTSTRAP_ACCESS
        );
        for pair in events[2..].as_chunks::<2>().0 {
            assert_eq!(pair[0].header.operation_id, submission::ENTITY_WRITES);
            assert_eq!(
                pair[1].header.operation_id,
                crate::operations::system::PREPARE_CUSTODY
            );
            assert_eq!(pair[1].header.author_kind, AuthorKind::ControlPrincipal);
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
    // Only a leader whose writes are verified signs the seal of each block.
    // A refused turn discards the founding with it, so each turn founds.
    let trust = WriteTrust::VerifiedWrites;
    let failed = writer.run(
        A,
        |e| {
            found(e, trust)?;
            let reply = e.submit_fixture(10, op(vec![create("default")]), |_, _| Ok(()))?;
            Ok(vec![reply[0].entity_id])
        },
        |_| Err(io::Error::other("key unavailable")),
    );
    assert!(matches!(failed, Err(Error::Log(_))));
    assert!(
        writer
            .run(
                A,
                |e| {
                    found(e, trust)?;
                    e.submit_fixture(11, op(vec![create("default")]), |_, _| Ok(()))?;
                    Err(Error::Denied)
                },
                seal
            )
            .is_err()
    );
    assert!(writer.ready(&A).unwrap().head().is_none());
    assert!(writer.ready(&A).unwrap().control().is_none());
    assert!(writer.try_accept()?.is_none());
    assert!(
        writer
            .run(
                A,
                |e| {
                    found(e, trust)?;
                    let reply = e.submit_fixture(12, op(vec![create("default")]), |_, _| Ok(()))?;
                    Ok(vec![reply[0].entity_id])
                },
                seal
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
    found(&mut other, WriteTrust::TrustedLeader)?;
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
fn checkpoint_and_suffix_agree_with_genesis_replay_on_the_next_write() -> Result<()> {
    let dir = Directory::new("checkpoint-suffix");
    let (appender, thread) = dir.start()?;
    let reader = appender.reader.clone();
    let mut writer = Committer::new(appender);
    writer.attach(A, dir.engine(1)?, |_, _| unreachable!())?;
    let account = |name: &str, nonce| {
        let mut request = op(vec![Mutation::Create(
            SpaceServiceAccount {
                id: 0,
                space_id: SpaceNumber(1),
                name: Label(name.into()),
            }
            .into(),
        )]);
        request.header.nonce = Some([nonce; 8]);
        request
    };
    for (name, nonce) in [("first", 1), ("second", 2), ("third", 3)] {
        writer.run(
            A,
            |e| {
                if e.head().is_none() {
                    found(e, WriteTrust::TrustedLeader)?;
                    e.submit_fixture(0, op(vec![create("prod")]), |_, _| Ok(()))?;
                }
                e.submit_fixture(10, account(name, nonce), |_, _| Ok(()))?;
                Ok(())
            },
            sign,
        )?;
        writer.wait()?.unwrap();
        if nonce == 2 {
            let mut checkpoint = dir.engine(2)?;
            checkpoint.fixture_unsigned = true;
            checkpoint.recover_log(&reader, A, |_, _| Ok(()))?;
            checkpoint.close()?;
        }
    }
    let mut restored = dir.reopen(2)?;
    let mut replayed = dir.engine(3)?;
    replayed.fixture_unsigned = true;
    assert_eq!(restored.head().unwrap().block_seq.0, 2);
    let next = |e: &mut Engine, expected: &[u64]| -> Result<Block> {
        // Recovery trusts the previously verified prefix. Only the anchor
        // and subsequent blocks go through the host's verification callback.
        let mut checked = vec![];
        e.recover_log(&reader, A, |_, block| {
            checked.push(block.block_seq.0);
            Ok(())
        })?;
        assert_eq!(checked, expected);
        let original = writer.ready(&A).unwrap();
        assert_eq!(e.block_reference(), original.block_reference());
        for scope in [0, 1] {
            assert_eq!(
                e.authorisation_head(scope),
                original.authorisation_head(scope)
            );
        }
        e.start_primary(1, 1, 11)?;
        for nonce in [1, 3] {
            assert!(matches!(
                e.submit_fixture(11, account("next", nonce), |_, _| Ok(())),
                Err(Error::Denied)
            ));
        }
        let ids = e.submit_fixture(11, account("next", 4), |_, _| Ok(()))?;
        assert_eq!((ids[0].entity_id, ids[0].version), (4, 1));
        Ok(e.commit(&mut Log::default())?.unwrap())
    };
    assert_eq!(
        next(&mut restored, &[2, 3])?,
        next(&mut replayed, &[1, 2, 3])?
    );
    drop(writer);
    thread.join().unwrap();
    Ok(())
}

#[test]
fn restart_restores_requests_before_the_checkpoint_and_accepts_an_unseen_peer() -> Result<()> {
    let dir = Directory::new("request-window");
    let (appender, thread) = dir.start()?;
    let mut writer = Committer::new(appender);
    writer.attach(A, dir.engine(1)?, |_, _| unreachable!())?;
    // The founding block is at time 0, and a request is not ahead of its block.
    let proposal = |name, nonce| {
        let mut request = op(vec![create(name)]).at(0);
        request.header.nonce = Some([nonce; 8]);
        request
    };
    for (name, nonce) in [("first", 1), ("later", 2)] {
        writer.run(
            A,
            |e| {
                if e.head().is_none() {
                    found(e, WriteTrust::TrustedLeader)?;
                }
                e.submit_fixture(10, proposal(name, nonce), |_, _| Ok(()))?;
                Ok(())
            },
            sign,
        )?;
        writer.wait()?.unwrap();
    }
    writer.detach(&A).close()?;
    writer.attach(A, dir.reopen(1)?, |_, _| Ok(()))?;
    writer.run(
        A,
        |e| {
            e.start_primary(1, 1, 11)?;
            // Change the name to isolate replay protection from the space law.
            assert!(matches!(
                e.submit_fixture(11, proposal("other", 1), |_, _| Ok(())),
                Err(Error::Denied)
            ));
            e.submit_fixture(11, proposal("other", 3), |_, _| Ok(()))?;
            Ok(())
        },
        sign,
    )?;
    writer.wait()?.unwrap();
    writer.detach(&A).close()?;
    drop(writer);
    thread.join().unwrap();
    Ok(())
}

#[test]
fn proposal_age_is_inclusive_and_refusals_consume_nothing() -> Result<()> {
    let (_file, mut engine) = File::create("request-expiry");
    let mut w = engine.open_block(1, 300_001)?;
    let request = |time| {
        let mut operation = op(vec![create("first")]).at(time);
        operation.header.nonce = Some([42; 8]);
        operation
    };
    assert!(matches!(
        w.submit(request(0), |_, _| Ok(())),
        Err(Error::Denied)
    ));
    assert!(matches!(
        w.submit(request(300_002), |_, _| Ok(())),
        Err(Error::Denied)
    ));
    assert!(w.submit(request(1), |_, _| Err(Error::Denied)).is_err());
    w.submit(request(1), |_, _| Ok(()))?;
    let block = w.commit(&mut Log::default())?;
    let mut duplicate = block.clone();
    duplicate.writes.push(duplicate.writes[0].clone());
    let (_file2, mut reader) = File::create("request-replay");
    assert!(matches!(reader.replay(&duplicate), Err(Error::Denied)));
    reader.replay(&block)?;
    Ok(())
}

#[test]
fn a_mixed_write_consumes_the_request_identity_once() -> Result<()> {
    use crate::verifier::admission::ReplayWindow;
    let (_file, mut engine) = File::create("request-streams");
    let mut w = engine.open_block(1, 10)?;
    w.submit(op(vec![create("first")]), |_, _| Ok(()))?;
    let mut block = w.commit(&mut Log::default())?;
    let mut report = block.writes[0].mutations[0].clone();
    report.header.entity_type = crate::series::INSTANCE_STATUS;
    block.writes[0].mutations.push(report);
    let window = ReplayWindow::default();
    window.check_block(&block)?;
    // Even an otherwise identical write containing only the reported
    // mutation cannot reuse the same request identity.
    let mut duplicate = block.writes[0].clone();
    duplicate.mutations.remove(0);
    block.writes.push(duplicate);
    assert!(window.check_block(&block).is_err());
    Ok(())
}

#[test]
fn restart_keeps_the_full_root_window_including_its_boundary() -> Result<()> {
    use crate::verifier::admission::{ROOT_WINDOW, marker};
    let dir = Directory::new("root-window");
    let (appender, thread) = dir.start()?;
    let mut writer = Committer::new(appender);
    writer.attach(A, dir.engine(1)?, |_, _| unreachable!())?;
    for (at, name) in [
        (0, "first"),
        (ROOT_WINDOW / 2, "second"),
        (ROOT_WINDOW, "last"),
    ] {
        writer.run(
            A,
            |e| {
                if e.head().is_none() {
                    found(e, WriteTrust::TrustedLeader)?;
                }
                e.submit_fixture(at, op(vec![create(name)]).at(at), |_, _| Ok(()))?;
                Ok(())
            },
            sign,
        )?;
        writer.wait()?.unwrap();
    }
    let mut request = header();
    request.author_kind = AuthorKind::Root;
    request.author_time = 0;
    let unused = marker(&request).unwrap();
    writer
        .ready(&A)
        .unwrap()
        .replay
        .check(&unused, ROOT_WINDOW)?;
    writer.detach(&A).close()?;
    writer.attach(A, dir.reopen(1)?, |_, _| Ok(()))?;
    let restored = writer.ready(&A).unwrap();
    restored.replay.check(&unused, ROOT_WINDOW)?;
    assert!(restored.replay.check(&unused, ROOT_WINDOW + 1).is_err());
    writer.detach(&A).close()?;
    drop(writer);
    thread.join().unwrap();
    Ok(())
}
