use super::*;
use datamodel::{
    block::*,
    block_codec,
    entities::core::PositiveU64,
    operations::{EntityType, Mutation as Change},
    protocols::messages::ClusterSubscribe,
};
use projection::NodeFrame;

const TENANT: TenantId = [7; 32];
fn block(seq: u64) -> Block {
    let head = StreamHead {
        hash: [5; 32],
        state_root: [6; 32],
    };
    let write = WriteEvent {
        header: EventHeader {
            author_kind: AuthorKind::Node,
            author: 1,
            session: None,
            author_time: 7,
            nonce: None,
            operation_id: 2,
        },
        mutations: vec![
            Change::Delete {
                entity_type: if seq.is_multiple_of(2) {
                    EntityType::InstanceStatus
                } else {
                    EntityType::CustodialKey
                },
                id: seq,
                version: 2,
            }
            .into(),
        ],
        signature: None,
    };
    Block {
        block_seq: PositiveU64(seq),
        epoch: 1,
        time: 7,
        writes: vec![write],
        seal: BlockSeal {
            write_seq: seq,
            core: head.clone(),
            reported: head,
            signature: vec![1],
        },
    }
}
fn history(head: u64) -> (tempfile::TempDir, Reader) {
    history_of((1..=head).map(block))
}
fn history_of(blocks: impl Iterator<Item = Block>) -> (tempfile::TempDir, Reader) {
    let dir = tempfile::tempdir().unwrap();
    let mut log = blocklog::Log::open(dir.path(), 16 << 20).unwrap();
    let records = blocks
        .map(|block| {
            blocklog::Record::encode(TENANT, block.block_seq.0, 1, |buf| {
                block_codec::encode_block(&block, buf)
            })
            .unwrap()
        })
        .collect::<Vec<_>>();
    log.append(&records).unwrap();
    (dir, log.reader())
}
fn sub(mode: SubscriptionMode, after: u64, head: u64) -> Subscription {
    Subscription::new(
        ConnectionId {
            application: 0,
            id: 1,
        },
        RequestId(3),
        mode,
        after,
        head,
    )
}
fn advance(s: &mut Subscription, head: u64, out: &mut VecDeque<Output>) -> Option<Read> {
    let mode = s.mode;
    s.advance(
        TENANT,
        head,
        |_| {
            if mode == Entities {
                Data::EntitySnapshot(p::EntityFrame {
                    block_seq: head,
                    entries: vec![],
                })
            } else {
                Data::Projection(NodeFrame {
                    block_seq: head,
                    snapshot: true,
                    ..Default::default()
                })
            }
        },
        out,
    )
}
fn publish(s: &mut Subscription, n: u64, charge: usize, out: &mut VecDeque<Output>) -> bool {
    let block = block(n);
    let publication = Publication::new(&block, charge as u64);
    let projection = s.projecting().then_some(NodeFrame {
        block_seq: n,
        ..Default::default()
    });
    s.published(
        &publication,
        projection,
        || p::EntityFrame {
            block_seq: n,
            entries: vec![],
        },
        out,
    )
}
fn take(out: &mut VecDeque<Output>) -> ClusterSubscribe {
    let Output::Send {
        message:
            Message::Reply {
                result: Ok(Reply::NodeData(delivery)),
                ..
            },
        ..
    } = out.pop_front().unwrap()
    else {
        panic!()
    };
    let message = delivery.data.message();
    ClusterSubscribe::decode(&message.encoded()).unwrap()
}

#[test]
fn sparse_replay_keeps_mixed_writes_control_predecessors_and_the_tip() {
    let (_dir, reader) = history_of((1..=8).map(|seq| {
        let mut b = block(seq);
        if seq == 3 {
            let report = block(2).writes.remove(0);
            b.writes[0].mutations.push(report.mutations[0].clone());
            b.writes.insert(0, report);
        }
        if seq >= 3 {
            b.seal.write_seq += 1;
        }
        if seq == 5 || seq == 7 {
            b.writes[0].header.operation_id = engine::control::APPLY_CONTROL;
        }
        if seq >= 7 {
            b.epoch = 2;
        }
        b
    }));
    for mode in [Core, Entities] {
        let mut s = sub(mode, 0, 8);
        let read = advance(&mut s, 8, &mut VecDeque::new()).unwrap();
        let batch = read.batch(&reader).unwrap();
        let frames = batch.redacted_frames(0).unwrap();
        assert_eq!((batch.first, batch.through), (1, 8));
        assert_eq!(
            frames.iter().map(|f| f.block_seq).collect::<Vec<_>>(),
            [1, 3, 4, 5, 6, 7, 8]
        );
        let [mixed] = frames[1].events.as_slice() else {
            panic!()
        };
        assert_eq!(mixed.write_seq, 4);
        assert_eq!(mixed.mutations.len(), 2);
        assert!(frames[2].events.is_empty());
        assert!(frames[4].events.is_empty());
        assert_eq!(frames[4].write_seq, 7);
        assert!(frames[6].events.is_empty());
    }
}

#[test]
fn replay_ignores_long_gap_buffers_short_tail_and_reports_caught_up() {
    let (_dir, reader) = history(69);
    let mut s = sub(Core, 1, 66);
    let mut out = VecDeque::new();
    let first = advance(&mut s, 66, &mut out).unwrap();
    for seq in 67..=69 {
        assert!(publish(&mut s, seq, 120, &mut out));
    }
    assert!(out.is_empty());
    s.received(first.batch(&reader).unwrap(), &mut out);
    let ClusterSubscribe::Replay(batch) = take(&mut out) else {
        panic!()
    };
    assert_eq!((batch.first, batch.through), (2, 65));
    assert_eq!(batch.format, p::BatchFormat::Plain);
    assert_eq!(
        batch
            .redacted_frames(1)
            .unwrap()
            .iter()
            .map(|f| f.block_seq)
            .collect::<Vec<_>>(),
        (3..=65).step_by(2).collect::<Vec<_>>()
    );
    let rest = advance(&mut s, 69, &mut out).unwrap();
    assert_eq!((rest.after, rest.target), (65, 66));
    s.received(rest.batch(&reader).unwrap(), &mut out);
    assert!(
        matches!(take(&mut out),ClusterSubscribe::Replay(b) if b.first==66&&b.through==66&&b.redacted_frames(65).unwrap()[0].events.is_empty())
    );
    let last = advance(&mut s, 69, &mut out).unwrap();
    assert_eq!((last.after, last.target), (66, 69));
    assert!(publish(&mut s, 70, 140, &mut out));
    assert!(publish(&mut s, 71, 130, &mut out));
    assert!(out.is_empty());
    s.received(last.batch(&reader).unwrap(), &mut out);
    assert!(advance(&mut s, 71, &mut out).is_none());
    assert!(!s.projecting());
    assert!(publish(&mut s, 72, 140, &mut out));
    assert!(publish(&mut s, 73, 130, &mut out));
    for (after, seq) in [(66, 69), (69, 70), (70, 71)] {
        let ClusterSubscribe::Replay(batch) = take(&mut out) else {
            panic!()
        };
        assert_eq!((batch.first, batch.through), (after + 1, seq));
        let expected = (after + 1..=seq)
            .filter(|n| n % 2 == 1 || *n == seq)
            .map(|n| CoreStreamFrame::from_block(&block(n)))
            .collect::<Vec<_>>();
        assert_eq!(batch.redacted_frames(after).unwrap(), expected);
    }
    assert!(matches!(take(&mut out), ClusterSubscribe::CaughtUp(71)));
    for seq in 72..=73 {
        assert!(
            matches!(take(&mut out), ClusterSubscribe::Core(f) if f == CoreStreamFrame::from_block(&block(seq)))
        );
    }
    assert!(out.is_empty());
}

#[test]
fn entities_resume_redacted_history_then_pair_every_live_block() {
    let (_dir, reader) = history(4);
    let mut s = sub(Entities, 2, 4);
    let mut out = VecDeque::new();
    let read = advance(&mut s, 4, &mut out).unwrap();
    assert!(publish(&mut s, 5, 64, &mut out));
    s.received(read.batch(&reader).unwrap(), &mut out);
    assert!(advance(&mut s, 5, &mut out).is_none());
    for (after, through) in [(2, 4), (4, 5)] {
        let ClusterSubscribe::Replay(batch) = take(&mut out) else {
            panic!()
        };
        let frames = batch.redacted_frames(after).unwrap();
        let expected = (after + 1..=through)
            .map(|n| CoreStreamFrame::from_block(&block(n)))
            .collect::<Vec<_>>();
        assert_eq!(frames, expected);
    }
    assert!(matches!(take(&mut out),ClusterSubscribe::EntitySnapshot(f) if f.block_seq==5));
    for seq in 6..=7 {
        assert!(publish(&mut s, seq, 128, &mut out));
        let ClusterSubscribe::EntityUpdate(u) = take(&mut out) else {
            panic!()
        };
        assert_eq!(u.entities.block_seq, seq);
        assert!(u.entities.entries.is_empty());
        assert_eq!(u.core, CoreStreamFrame::from_block(&block(seq)));
    }
    assert!(out.is_empty());
}

#[test]
fn full_replays_canonical_bytes_and_enters_live_without_projection() {
    let (_dir, reader) = history(3);
    let mut s = sub(Full, 1, 3);
    let mut out = VecDeque::new();
    let first = advance(&mut s, 3, &mut out).unwrap();
    assert!(publish(&mut s, 4, 160, &mut out));
    s.received(first.batch(&reader).unwrap(), &mut out);
    assert!(s.advance(TENANT, 4, |_| panic!(), &mut out).is_none());
    assert!(publish(&mut s, 5, 160, &mut out));
    for (after, through) in [(1, 3), (3, 4)] {
        let ClusterSubscribe::Replay(batch) = take(&mut out) else {
            panic!()
        };
        let blocks = (after + 1..=through).map(block).collect::<Vec<_>>();
        assert_eq!(batch.format, p::BatchFormat::Plain);
        assert_eq!((batch.first, batch.through), (after + 1, through));
        assert_eq!(batch.data, blocks.encoded());
        assert_eq!(batch.full_blocks(after).unwrap(), blocks);
    }
    assert!(matches!(take(&mut out), ClusterSubscribe::CaughtUp(4)));
    assert!(matches!(take(&mut out), ClusterSubscribe::Full(b) if *b == block(5)));
    assert!(out.is_empty());
}

#[test]
fn full_already_at_head_has_no_synthetic_replay_batch() {
    let mut s = sub(Full, 12, 12);
    let mut out = VecDeque::new();
    assert!(s.advance(TENANT, 12, |_| panic!(), &mut out).is_none());
    assert!(matches!(take(&mut out), ClusterSubscribe::CaughtUp(12)));
    assert!(out.is_empty());
}

#[test]
fn full_replay_requires_exact_coverage_and_a_known_format() {
    let mut b = p::ReplayBatch {
        first: 5,
        through: 6,
        format: p::BatchFormat::Plain,
        data: vec![block(5), block(6)].encoded(),
    };
    assert!(b.full_blocks(3).is_err());
    assert!(b.full_blocks(5).is_err());
    for invalid in [
        vec![block(5)],
        vec![block(6), block(5)],
        vec![block(5), block(7)],
    ] {
        b.data = invalid.encoded();
        assert!(b.full_blocks(4).is_err());
    }
    b.through = 4;
    b.data.clear();
    assert!(b.full_blocks(4).is_err());
    let mut unknown = Vec::new();
    codec::put_varint_field(&mut unknown, 1, 5);
    codec::put_varint_field(&mut unknown, 2, 6);
    codec::put_varint_field(&mut unknown, 3, 2);
    assert!(p::ReplayBatch::decode(&unknown).is_err());
}

#[test]
fn already_caught_up_and_projection_only_start_live_on_an_idle_tenant() {
    for mode in [Projection, Core] {
        let mut s = sub(mode, 12, 12);
        let mut out = VecDeque::new();
        assert!(advance(&mut s, 12, &mut out).is_none());
        let start = take(&mut out);
        assert!(publish(&mut s, 13, 130, &mut out));
        let next = take(&mut out);
        match mode {
            Projection => {
                assert!(matches!(start, ClusterSubscribe::Snapshot(f) if f.block_seq==12));
                assert!(matches!(next, ClusterSubscribe::Update(f) if f.block_seq==13));
            }
            Core => {
                assert!(matches!(start, ClusterSubscribe::CaughtUp(12)));
                assert!(matches!(next, ClusterSubscribe::Core(f) if f.block_seq==13));
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn oversized_record_pauses_replay_and_overflow_resumes_from_queued_position() {
    let dir = tempfile::tempdir().unwrap();
    let mut log = blocklog::Log::open(dir.path(), 16 << 20).unwrap();
    let mut large = block(1);
    large.seal.signature = vec![1; CREDIT_BYTES + 1];
    log.append(&[
        blocklog::Record::encode(TENANT, 1, 1, |b| block_codec::encode_block(&large, b)).unwrap(),
    ])
    .unwrap();
    let mut s = sub(Full, 0, 2);
    let mut out = VecDeque::new();
    let range = advance(&mut s, 2, &mut out).unwrap();
    let batch = range.batch(&log.reader()).unwrap();
    let charge = batch.data.len();
    assert!(charge > CREDIT_BYTES);
    s.received(batch, &mut out);
    assert!(advance(&mut s, 2, &mut out).is_none());
    assert!(publish(&mut s, 3, TAIL_BYTES, &mut out));
    assert!(publish(&mut s, 4, 1, &mut out));
    assert!(matches!(s.phase, Phase::Replaying { target: 4 }));
    assert!(advance(&mut s, 4, &mut out).is_none());
    s.drained(charge);
    let next = advance(&mut s, 4, &mut out).unwrap();
    assert_eq!((next.after, next.target), (1, 4));
    assert!(advance(&mut s, 4, &mut out).is_none());
    drop(s);
    assert!(next.active.upgrade().is_none());
}

#[test]
fn a_full_window_pauses_new_reads_and_a_slow_live_subscriber_is_disconnected() {
    let mut s = sub(Core, 0, 100);
    let mut out = VecDeque::new();
    for i in 1..=CREDIT_FRAMES as u64 {
        let read = advance(&mut s, 100, &mut out).unwrap();
        assert_eq!(read.after, i - 1);
        s.received(
            p::ReplayBatch {
                first: i,
                through: i,
                data: vec![],
                format: p::BatchFormat::Plain,
            },
            &mut out,
        );
    }
    assert!(advance(&mut s, 100, &mut out).is_none());
    s.drained(0);
    assert_eq!(
        advance(&mut s, 100, &mut out).unwrap().after,
        CREDIT_FRAMES as u64
    );
    let mut live = sub(Projection, 100, 100);
    assert!(advance(&mut live, 100, &mut out).is_none());
    for i in 1..CREDIT_FRAMES as u64 {
        assert!(publish(&mut live, 100 + i, 10, &mut out));
    }
    assert!(!publish(
        &mut live,
        100 + CREDIT_FRAMES as u64,
        10,
        &mut out
    ));
}
