use super::*;
use crate::archive::*;
use datamodel::entities::reported::{
    LogicalDeploymentMetricsChunk, LogicalLogChunk, LogicalNodeMetricsChunk,
};

fn location() -> ChunkLocation {
    ChunkLocation {
        local: true,
        archive: None,
    }
}

fn own(day: u32) -> NodeMetricsChunk {
    NodeMetricsChunk::from(LogicalNodeMetricsChunk {
        id: 0,
        node_id: 0,
        day,
        seq: PositiveU32(1),
        min_time: 0,
        max_time: 1,
        row_count: ChunkRows(1),
        size_bytes: ChunkBytes(2),
        sha256: [1; 32],
        location: location(),
    })
}

fn days(first: u32, last: u32) -> Inventory {
    Inventory {
        from_day: first,
        to_day: last,
        node_metrics: Some((first..=last).map(own).collect()),
        ..Default::default()
    }
}

fn member(name: &str) -> Result<(File, Engine)> {
    let (dir, mut e) = File::create(name);
    e.write(1, |w| fixture(w, vec![Mutation::Create(config().into())]))?;
    e.commit(&mut Log::default())?;
    Ok((dir, e))
}

#[test]
fn a_day_of_a_node_with_300_deployments_is_one_inventory() -> Result<()> {
    let (_dir, mut e) = member("chunk-day")?;
    let log = |deployment| {
        LogChunk::from(LogicalLogChunk {
            id: 0,
            deployment_id: deployment,
            node_id: 0,
            day: 7,
            level: 2,
            seq: 1,
            min_time: 0,
            max_time: 1,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(2),
            sha256: [2; 32],
            location: location(),
        })
    };
    let metrics = |deployment| {
        DeploymentMetricsChunk::from(LogicalDeploymentMetricsChunk {
            id: 0,
            deployment_id: deployment,
            node_id: 0,
            day: 7,
            seq: PositiveU32(1),
            min_time: 0,
            max_time: 1,
            row_count: ChunkRows(1),
            size_bytes: ChunkBytes(2),
            sha256: [3; 32],
            location: location(),
        })
    };
    let day = Inventory {
        from_day: 7,
        to_day: 7,
        logs: Some((1..=300).map(log).collect()),
        deployment_metrics: Some((1..=300).map(metrics).collect()),
        node_metrics: Some(vec![own(7)]),
    };
    assert_eq!(e.sync_chunks(2, 1, day)?.created, 601);
    Ok(())
}

#[test]
fn an_inventory_and_a_report_of_uploads_hold_a_bounded_count() -> Result<()> {
    let (_dir, mut e) = member("chunk-counts")?;
    let most = INVENTORY_CHUNKS as u32;
    assert!(matches!(
        e.sync_chunks(2, 1, days(1, most + 1)),
        Err(Error::Request(_))
    ));
    assert_eq!(e.sync_chunks(2, 1, days(1, most))?.created, most);
    e.commit(&mut Log::default())?;
    let uploads = |count| {
        (0..count)
            .map(|id| ChunkRef {
                kind: Kind::NodeMetrics,
                id,
            })
            .collect()
    };
    let most = REPORTED_UPLOADS as u64;
    assert!(matches!(
        e.reported_uploads(1, uploads(most + 1)),
        Err(Error::Request(_))
    ));
    assert_eq!(
        e.reported_uploads(1, uploads(most))?.len(),
        most as usize - 1
    );
    Ok(())
}

#[test]
fn a_node_holds_a_bounded_count_of_chunks_without_an_archive_copy() -> Result<()> {
    let (_dir, mut e) = member("chunk-total")?;
    let most = UNARCHIVED_PER_NODE as u32;
    let step = INVENTORY_CHUNKS as u32;
    let over = |result: Result<SyncCounts>| {
        matches!(
            result,
            Err(Error::Law(found)) if found == &law::REPORTED_NODE_METRICS_CHUNK_UNARCHIVED_PER_NODE
        )
    };
    let mut first = 1;
    while first <= most {
        let last = (first + step - 1).min(most);
        // The count holds the writes of the open block.
        assert_eq!(
            e.sync_chunks(2, 1, days(first, last))?.created,
            last + 1 - first
        );
        if last + 2 * step < most {
            e.commit(&mut Log::default())?;
        }
        first = last + 1;
    }
    for _ in 0..2 {
        assert!(over(e.sync_chunks(3, 1, days(most + 1, most + 1))));
        e.commit(&mut Log::default())?;
    }

    // Another kind has its own count, and a day that leaves makes room.
    let mut other = days(most + 1, most + 1);
    other.deployment_metrics = Some(vec![]);
    other.node_metrics = None;
    assert_eq!(e.sync_chunks(4, 1, other)?, SyncCounts::default());
    let mut gone = days(1, 1);
    gone.node_metrics = Some(vec![]);
    assert_eq!(e.sync_chunks(4, 1, gone)?.released, 1);
    assert_eq!(e.sync_chunks(4, 1, days(most + 1, most + 1))?.created, 1);
    assert!(over(e.sync_chunks(4, 1, days(most + 2, most + 2))));
    Ok(())
}

#[test]
fn a_chunk_over_one_tebibyte_is_refused_by_the_law_of_its_size() -> Result<()> {
    let (_dir, mut e) = member("chunk-size")?;
    let sized = |bytes| {
        let mut chunk = own(7);
        chunk.unredacted.size_bytes = ChunkBytes(bytes);
        Inventory {
            from_day: 7,
            to_day: 7,
            node_metrics: Some(vec![chunk]),
            ..Default::default()
        }
    };
    assert!(matches!(
        e.sync_chunks(2, 1, sized((1 << 40) + 1)),
        Err(Error::Law(found)) if found == &law::REPORTED_CHUNK_BYTES_AT_MOST_ONE_TEBIBYTE
    ));
    assert_eq!(e.sync_chunks(2, 1, sized(1 << 40))?.created, 1);
    Ok(())
}
