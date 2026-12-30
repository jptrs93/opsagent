//! The worker describes local files. Only the primary assigns IDs and
//! confirms an archive location, after the application verifies the object.
use crate::{
    Caller, Engine, Entity, EntityType, Error, Mutation, Result, operations::system, resources,
    series::*,
};
use crate::{hold, law};
use datamodel::entities::{core::*, reported::*};
use datamodel::views::{core as view, redacted::ClusterSettingsHostView as Host};
use std::collections::{BTreeMap, BTreeSet};

/// The most chunks one inventory lists. A node reports one day in an
/// inventory: a log file and a metric file of each deployment it ran.
pub const INVENTORY_CHUNKS: usize = 4096;
/// The most chunks of one kind that a node holds without an archive copy.
pub const UNARCHIVED_PER_NODE: usize = 100_000;
/// The most uploads one request reports, which is the most that one
/// answer assigns.
pub const REPORTED_UPLOADS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Log,
    DeploymentMetrics,
    NodeMetrics,
}
impl Kind {
    fn entity(self) -> EntityType {
        match self {
            Self::Log => EntityType::LogChunk,
            Self::DeploymentMetrics => EntityType::DeploymentMetricsChunk,
            Self::NodeMetrics => EntityType::NodeMetricsChunk,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkRef {
    pub kind: Kind,
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chunk {
    Log(LogChunk),
    Deployment(DeploymentMetricsChunk),
    Node(NodeMetricsChunk),
}

// Common fields of the three generated records.
macro_rules! with_chunk {
    ($chunk:expr,$v:ident,$body:expr) => {
        match $chunk {
            Chunk::Log($v) => $body,
            Chunk::Deployment($v) => $body,
            Chunk::Node($v) => $body,
        }
    };
}

impl Chunk {
    fn from_entity(entity: Entity) -> Self {
        match entity {
            Entity::LogChunk(v) => Self::Log(*v),
            Entity::DeploymentMetricsChunk(v) => Self::Deployment(*v),
            Entity::NodeMetricsChunk(v) => Self::Node(*v),
            _ => unreachable!(),
        }
    }
    fn into_entity(self) -> Entity {
        with_chunk!(self, c, c.into())
    }
    pub fn reference(&self) -> ChunkRef {
        let kind = match self {
            Self::Log(_) => Kind::Log,
            Self::Deployment(_) => Kind::DeploymentMetrics,
            Self::Node(_) => Kind::NodeMetrics,
        };
        ChunkRef {
            kind,
            id: with_chunk!(self, c, c.unredacted.id),
        }
    }
    pub fn node(&self) -> u64 {
        with_chunk!(self, c, c.unredacted.node_id)
    }
    pub fn digest(&self) -> [u8; 32] {
        with_chunk!(self, c, c.unredacted.sha256)
    }
    pub fn size(&self) -> u64 {
        with_chunk!(self, c, c.unredacted.size_bytes.0)
    }
    pub fn location(&self) -> &ChunkLocation {
        with_chunk!(self, c, &c.redacted.location)
    }
    fn location_mut(&mut self) -> &mut ChunkLocation {
        with_chunk!(self, c, &mut c.redacted.location)
    }
    fn identity(&self) -> (Kind, u64, u32, i64) {
        match self {
            Self::Log(c) => (
                Kind::Log,
                c.unredacted.deployment_id,
                c.unredacted.day,
                c.unredacted.seq,
            ),
            Self::Deployment(c) => (
                Kind::DeploymentMetrics,
                c.unredacted.deployment_id,
                c.unredacted.day,
                i64::from(c.unredacted.seq.0),
            ),
            Self::Node(c) => (
                Kind::NodeMetrics,
                0,
                c.unredacted.day,
                i64::from(c.unredacted.seq.0),
            ),
        }
    }
    fn validate(&self, first: u32, last: u32) -> Result<()> {
        let (kind, deployment, day, seq) = self.identity();
        if day < first || day > last {
            return Err(Error::Request("chunk outside the days of its inventory"));
        }
        let (fits, time_range) = match kind {
            Kind::Log => (
                &law::REPORTED_LOG_CHUNK_DEPLOYMENT_ID_FITS_31_BITS,
                &law::REPORTED_LOG_CHUNK_LOG_CHUNK_TIME_RANGE,
            ),
            Kind::DeploymentMetrics => (
                &law::REPORTED_DEPLOYMENT_METRICS_CHUNK_DEPLOYMENT_ID_FITS_31_BITS,
                &law::REPORTED_DEPLOYMENT_METRICS_CHUNK_DEPLOYMENT_METRICS_CHUNK_TIME_RANGE,
            ),
            Kind::NodeMetrics => (
                &law::REPORTED_DEPLOYMENT_METRICS_CHUNK_DEPLOYMENT_ID_FITS_31_BITS,
                &law::REPORTED_NODE_METRICS_CHUNK_NODE_METRICS_CHUNK_TIME_RANGE,
            ),
        };
        hold(deployment <= i32::MAX as u64, fits)?;
        hold(kind == Kind::Log || seq != 0, &law::POSITIVE_U32_POSITIVE)?;
        hold(
            !matches!(self, Self::Log(c) if !(1..=2).contains(&c.unredacted.level)),
            &law::REPORTED_LOG_CHUNK_LEVEL_RANGE,
        )?;
        with_chunk!(self, c, {
            hold(c.unredacted.min_time <= c.unredacted.max_time, time_range)?;
            hold(
                c.unredacted.row_count.0 <= 1 << 40,
                &law::REPORTED_CHUNK_ROWS_AT_MOST_TWO_TO_THE_40,
            )?;
            hold(
                c.unredacted.size_bytes.0 <= 1 << 40,
                &law::REPORTED_CHUNK_BYTES_AT_MOST_ONE_TEBIBYTE,
            )
        })
    }
    fn assign(&mut self, id: u64, node: u64) {
        with_chunk!(self, c, {
            c.unredacted.id = id;
            c.unredacted.node_id = node;
            c.redacted.location = ChunkLocation {
                local: true,
                archive: None,
            };
        });
    }
}

#[derive(Debug, Default)]
pub struct Inventory {
    pub from_day: u32,
    pub to_day: u32,
    pub logs: Option<Vec<LogChunk>>,
    pub deployment_metrics: Option<Vec<DeploymentMetricsChunk>>,
    pub node_metrics: Option<Vec<NodeMetricsChunk>>,
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyncCounts {
    pub created: u32,
    pub released: u32,
    pub conflicts: u32,
}
#[derive(Debug, Default)]
pub struct WorkRequest {
    pub limit: u32,
    pub exclude: Vec<ChunkRef>,
}
#[derive(Debug, Default)]
pub struct Counts {
    pub chunks: u32,
    pub size_bytes: u64,
}
impl Counts {
    fn add(&mut self, n: u64) {
        self.chunks += 1;
        self.size_bytes += n;
    }
}
#[derive(Debug, Default)]
pub struct Totals {
    pub local: Counts,
    pub archived: Counts,
    pub pending: Counts,
    pub last_archived_at: Option<i64>,
}
#[derive(Debug, Default)]
pub struct Summary {
    pub enabled: bool,
    pub nodes: BTreeMap<u64, BTreeMap<Kind, Totals>>,
}

impl Engine {
    pub fn archive_version(&self) -> Result<Option<PositiveU32>> {
        let Some(config) = self.latest_view::<SystemConfig>(1)? else {
            return Ok(None);
        };
        let value = config.value.unwrap();
        let hidden = value.redacted();
        let settings = hidden.settings();
        let view::ClusterSettingsArchiveView::ArchiveOn(on) = settings.archive() else {
            return Ok(None);
        };
        let enabled = matches!(on.store(), view::ArchiveOnStoreView::S3Target(_))
            || match settings.host() {
                Host::ManagedHost(_) => true,
                Host::SelfHosted(h) => {
                    matches!(h.backup(), view::SelfHostedBackupView::BackupOn(_))
                }
            };
        Ok(enabled.then_some(config.metadata.authorship.version))
    }

    pub fn sync_chunks(&mut self, now: i64, node: u64, inv: Inventory) -> Result<SyncCounts> {
        let (first, last) = (inv.from_day, inv.to_day);
        if first > last
            || inv.logs.as_ref().map_or(0, Vec::len)
                + inv.deployment_metrics.as_ref().map_or(0, Vec::len)
                + inv.node_metrics.as_ref().map_or(0, Vec::len)
                > INVENTORY_CHUNKS
        {
            return Err(Error::Request("invalid inventory range or count"));
        }
        let covers = |s| match s {
            LOG_CHUNK => inv.logs.is_some(),
            DEPLOYMENT_METRICS => inv.deployment_metrics.is_some(),
            NODE_METRICS => inv.node_metrics.is_some(),
            _ => unreachable!(),
        };
        let kinds = [LOG_CHUNK, DEPLOYMENT_METRICS, NODE_METRICS]
            .into_iter()
            .filter(|&s| covers(s))
            .collect::<BTreeSet<_>>();
        let mut listed = BTreeMap::new();
        for chunk in inv
            .logs
            .into_iter()
            .flatten()
            .map(Chunk::Log)
            .chain(
                inv.deployment_metrics
                    .into_iter()
                    .flatten()
                    .map(Chunk::Deployment),
            )
            .chain(inv.node_metrics.into_iter().flatten().map(Chunk::Node))
        {
            chunk.validate(first, last)?;
            let identity = chunk.identity();
            hold(
                listed.insert(identity, chunk).is_none(),
                match identity.0 {
                    Kind::Log => &law::REPORTED_LOG_CHUNK_LOG_CHUNK_FILE,
                    Kind::DeploymentMetrics => {
                        &law::REPORTED_DEPLOYMENT_METRICS_CHUNK_DEPLOYMENT_METRICS_CHUNK_FILE
                    }
                    Kind::NodeMetrics => &law::REPORTED_NODE_METRICS_CHUNK_NODE_METRICS_CHUNK_FILE,
                },
            )?;
        }
        self.write(now, |w| {
            resources::member_status(w.view().require_view::<Node>(node)?.unredacted().status())?;
            let mut counts = SyncCounts::default();
            let mut changes = Vec::new();
            let mut freed = [0; 3];
            for (s, id) in w.view().laws().reports.in_days(node, first, last) {
                if !kinds.contains(&s) {
                    continue;
                }
                let mut old = Chunk::from_entity(w.current_entity(s, id)?.unwrap());
                if let Some(mut chunk) = listed.remove(&old.identity()) {
                    chunk.assign(id, node);
                    if old.digest() == chunk.digest() && old.size() == chunk.size() {
                        if !old.location().local {
                            old.location_mut().local = true;
                            changes.push(w.put(old.into_entity())?);
                        }
                        continue;
                    }
                    if old.location().archive.is_none() {
                        changes.push(w.put(chunk.into_entity())?);
                        counts.created += 1;
                        continue;
                    }
                    counts.conflicts += 1;
                }
                if !old.location().local {
                    continue;
                }
                if old.location().archive.is_some() {
                    old.location_mut().local = false;
                    changes.push(w.put(old.into_entity())?);
                } else {
                    changes.push(w.delete(old.reference().kind.entity(), id)?);
                    freed[old.reference().kind as usize] += 1;
                }
                counts.released += 1;
            }
            let mut ids = BTreeMap::new();
            let mut added = [0; 3];
            for ((kind, ..), mut chunk) in listed {
                let next = ids
                    .entry(kind)
                    .or_insert_with(|| w.next_id(kind.entity() as u32));
                chunk.assign(*next, node);
                *next = next
                    .checked_add(1)
                    .ok_or(Error::Exhausted("chunk id exhausted"))?;
                changes.push(Mutation::Create(chunk.into_entity()));
                added[kind as usize] += 1;
                counts.created += 1;
            }
            for (kind, law) in [
                (Kind::Log, &law::REPORTED_LOG_CHUNK_UNARCHIVED_PER_NODE),
                (
                    Kind::DeploymentMetrics,
                    &law::REPORTED_DEPLOYMENT_METRICS_CHUNK_UNARCHIVED_PER_NODE,
                ),
                (
                    Kind::NodeMetrics,
                    &law::REPORTED_NODE_METRICS_CHUNK_UNARCHIVED_PER_NODE,
                ),
            ] {
                if added[kind as usize] == 0 {
                    continue;
                }
                let view = w.view();
                let held = view.laws().reports.unarchived(node, kind.entity() as u32);
                hold(
                    held - freed[kind as usize] + added[kind as usize] <= UNARCHIVED_PER_NODE,
                    law,
                )?;
            }
            if !changes.is_empty() {
                let delta = w.prepare_changes(changes)?;
                w.apply(w.leader_header(system::RECONCILE_CHUNKS), None, delta)?;
            }
            Ok(counts)
        })
    }

    pub fn upload_candidates(&self, node: u64, request: WorkRequest) -> Result<Vec<Chunk>> {
        self.require_member(node)?;
        let skip: BTreeSet<_> = request.exclude.into_iter().collect();
        let limit = if request.limit == 0 {
            16
        } else {
            request.limit.min(64)
        };
        let mut rows = Vec::new();
        for (s, id) in self.indexes().laws.reports.pending(node) {
            let chunk = Chunk::from_entity(self.previous(s, id)?.to_entity());
            if !skip.contains(&chunk.reference()) {
                rows.push(chunk);
                if rows.len() == limit as usize {
                    break;
                }
            }
        }
        Ok(rows)
    }

    pub fn reported_uploads(&self, node: u64, refs: Vec<ChunkRef>) -> Result<Vec<Chunk>> {
        self.require_member(node)?;
        if refs.len() > REPORTED_UPLOADS {
            return Err(Error::Request("too many reported uploads"));
        }
        let mut rows = vec![];
        for r in refs.into_iter().collect::<BTreeSet<_>>() {
            let s = r.kind.entity() as u32;
            if self.indexes().entities.live(s, r.id) {
                let c = Chunk::from_entity(self.previous(s, r.id)?.to_entity());
                if c.node() == node {
                    rows.push(c)
                }
            }
        }
        Ok(rows)
    }

    /// The worker pool may have checked an older version of the object.
    pub fn mark_archived(
        &mut self,
        now: i64,
        node: u64,
        settings_version: PositiveU32,
        verified: Vec<Chunk>,
    ) -> Result<u32> {
        self.write(now, |w| {
            resources::member_status(w.view().require_view::<Node>(node)?.unredacted().status())?;
            let mut changes = vec![];
            let mut count = 0;
            // A settings write may have redirected the store during the asynchronous check.
            if w.latest_view::<SystemConfig>(1)?
                .unwrap()
                .metadata
                .authorship
                .version
                != settings_version
            {
                return Ok(0);
            }
            for expected in verified {
                let r = expected.reference();
                let Some(e) = w.current_entity(r.kind.entity() as u32, r.id)? else {
                    continue;
                };
                let mut current = Chunk::from_entity(e);
                if current.node() != node
                    || current.identity() != expected.identity()
                    || current.digest() != expected.digest()
                    || current.size() != expected.size()
                {
                    continue;
                }
                count += 1;
                if current.location().archive.is_none() {
                    current.location_mut().archive = Some(ChunkArchive { settings_version });
                    changes.push(w.put(current.into_entity())?);
                }
            }
            if !changes.is_empty() {
                let delta = w.prepare_changes(changes)?;
                w.apply(w.leader_header(system::ARCHIVE_CHUNKS), None, delta)?;
            }
            Ok(count)
        })
    }

    pub fn archive_status(&self, caller: Caller, now: i64) -> Result<Summary> {
        if !self
            .permissions(caller, now)?
            .cluster(AuthzClusterPermission::View)
        {
            return Err(Error::Denied);
        }
        let mut summary = Summary {
            enabled: self.archive_version()?.is_some(),
            ..Summary::default()
        };
        for s in [LOG_CHUNK, DEPLOYMENT_METRICS, NODE_METRICS] {
            for id in self.live(s) {
                let chunk = Chunk::from_entity(self.previous(s, id)?.to_entity());
                let totals = summary
                    .nodes
                    .entry(chunk.node())
                    .or_default()
                    .entry(chunk.reference().kind)
                    .or_default();
                if chunk.location().local {
                    totals.local.add(chunk.size())
                }
                if chunk.location().archive.is_some() {
                    totals.archived.add(chunk.size());
                    // Local copies can disappear and return after archival.
                    let at = match s {
                        LOG_CHUNK => self.archived_at::<LogChunk>(id)?,
                        DEPLOYMENT_METRICS => self.archived_at::<DeploymentMetricsChunk>(id)?,
                        NODE_METRICS => self.archived_at::<NodeMetricsChunk>(id)?,
                        _ => unreachable!(),
                    };
                    totals.last_archived_at = totals.last_archived_at.max(Some(at));
                } else {
                    totals.pending.add(chunk.size())
                }
            }
        }
        Ok(summary)
    }
    fn archived_at<T: crate::EntityRecord>(&self, id: u64) -> Result<i64> {
        let first = self.history::<T>(id)?.into_iter().find_map(|row| {
            let chunk = Chunk::from_entity(row.value?.into());
            chunk
                .location()
                .archive
                .as_ref()
                .map(|_| row.metadata.acceptance.time)
        });
        Ok(first.unwrap())
    }
}
