//! Browser requests and the independent primary-initiated cluster exchanges.
use crate::{ConnectionId, ExchangeId, Reply};
use datamodel::{
    entities::core::DeploymentRef,
    operation_id::{client, cluster},
};
pub use engine::observability::{Component, Report, WorkloadFilter};
use engine::{Caller, Engine, Error, Result};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, Debug)]
pub struct TimeRange {
    pub start: Option<i64>,
    pub end: Option<i64>,
}
impl TimeRange {
    fn validate(self) -> Result<()> {
        if self.start.zip(self.end).is_some_and(|(a, b)| a > b) {
            return Err(Error::Request("invalid time range"));
        }
        Ok(())
    }
}

pub use datamodel::protocols::{
    FieldStats, Filter, Histogram, LogRecord, LogResults, MetricResults,
    MetricResultsData as MetricData, MetricResultsLatest as Latest, MetricResultsRange as Range,
    MetricSource, MetricSourceInstance as Instance, Sample, Series, Stats, Volume,
};
pub use datamodel::views::protocols::{CompressedPayloadView, LogResultsView, MetricResultsView};
use datamodel::views::{
    Buffer, Items, Joined, Listed,
    protocols::{MetricResultsDataView as MetricDataView, MetricResultsRangeView as RangeView},
};

#[derive(Clone, Debug, Default)]
pub struct LogQuery {
    pub scope: WorkloadFilter,
    pub time: TimeRange,
    pub filters: Vec<Filter>,
    pub limit: u32,
    pub histogram_buckets: u32,
    pub include_raw: bool,
    pub newest_first: bool,
    pub accept_compression: Option<datamodel::protocols::Compression>,
}

#[derive(Clone, Copy, Debug)]
pub enum Scope {
    Workload(WorkloadFilter),
    Nodes(Option<u64>),
}
#[derive(Clone, Copy, Debug)]
pub enum Mode {
    Latest,
    Range { time: TimeRange, step_ms: u64 },
}
#[derive(Clone, Debug)]
pub struct MetricsQuery {
    pub scope: Scope,
    pub mode: Mode,
    pub fields: Vec<String>,
}
#[derive(Debug)]
pub enum Observation {
    DeploymentLogs(LogQuery),
    RunReport { instance_id: u64, run: u32 },
    PrepareOutput(DeploymentRef),
    Metrics(MetricsQuery),
}
#[derive(Debug, Clone)]
pub enum NodeQuery {
    Transfer(Box<datamodel::protocols::TransferRequest>),
    Contribute(Box<datamodel::protocols::ContributionRequest>),
    Rewrap(Box<datamodel::protocols::RewrapRequest>),
    QueryLogs(LogQuery),
    QueryMetrics(MetricsQuery),
    PrepareOutput(DeploymentRef),
}
#[derive(Debug)]
pub enum NodeReply {
    Transfer(datamodel::protocols::CustodyTransfer),
    Contribution(datamodel::protocols::ReleaseContribution),
    Rewrap(Box<datamodel::protocols::ProposedWrite>),
    Logs(LogResultsView),
    CompressedLogs(CompressedPayloadView),
    Metrics(MetricResultsView),
    Chunk(Buffer),
    Finished,
    Failed,
}

#[derive(Debug)]
pub enum ServerRequest {
    Open {
        connection: ConnectionId,
        id: ExchangeId,
        query: NodeQuery,
    },
    Cancel {
        connection: ConnectionId,
        id: ExchangeId,
    },
    Answer {
        connection: ConnectionId,
        id: ExchangeId,
        result:
            std::result::Result<datamodel::protocols::NodeReceipt, datamodel::wire::OperationError>,
    },
}

impl NodeQuery {
    pub fn operation_id(&self) -> u32 {
        match self {
            Self::Contribute(_) => cluster::CONTRIBUTE,
            Self::Transfer(..) => cluster::TRANSFER_CUSTODY,
            Self::Rewrap(_) => cluster::REWRAP_CUSTODY,
            Self::QueryLogs(_) => cluster::QUERY_LOGS,
            Self::QueryMetrics(_) => cluster::QUERY_METRICS,
            Self::PrepareOutput(_) => cluster::PREPARE_OUTPUT,
        }
    }
}

/// State held by the calling application. Only the query crosses to
/// another member, so a donor never receives the requester's offset.
#[derive(Debug)]
pub(super) enum Completion {
    Direct,
    Report(Report),
    Acquisition(datamodel::protocols::AcquireRequest),
}

#[derive(Debug)]
pub struct Plan {
    pub(super) nodes: Vec<u64>,
    pub(super) query: NodeQuery,
    pub(super) completion: Completion,
}

impl Observation {
    pub fn operation_id(&self) -> u32 {
        match self {
            Self::DeploymentLogs(_) => client::DEPLOYMENT_LOGS,
            Self::RunReport { .. } => client::RUN_REPORT,
            Self::PrepareOutput(_) => client::PREPARE_OUTPUT,
            Self::Metrics(_) => client::METRICS,
        }
    }

    pub(super) fn resolve(self, engine: &Engine, caller: Caller, now: i64) -> Result<Reply> {
        let mut completion = Completion::Direct;
        let (nodes, query) = match self {
            Self::DeploymentLogs(q) => {
                q.time.validate()?;
                let nodes =
                    engine.workload_nodes(&engine.permissions(caller, now)?, q.scope, false)?;
                (nodes, NodeQuery::QueryLogs(q))
            }
            Self::PrepareOutput(pin) => {
                let scope = WorkloadFilter {
                    deployment_id: Some(pin.deployment_id),
                    version: Some(pin.version.0),
                    ..Default::default()
                };
                let nodes =
                    engine.workload_nodes(&engine.permissions(caller, now)?, scope, false)?;
                (nodes, NodeQuery::PrepareOutput(pin))
            }
            Self::Metrics(mut q) => {
                if let Mode::Range { time, .. } = &mut q.mode {
                    time.end.get_or_insert(now);
                    time.validate()?;
                }
                let p = engine.permissions(caller, now)?;
                let nodes = match q.scope {
                    Scope::Nodes(node) => engine.observable_nodes(&p, node)?,
                    Scope::Workload(scope) => engine.workload_nodes(&p, scope, true)?,
                };
                (nodes, NodeQuery::QueryMetrics(q))
            }
            Self::RunReport { instance_id, run } => {
                let r = engine.run_report(caller, now, instance_id, run)?;
                let Some(end) = r.stopped_at else {
                    return Ok(Reply::RunReport(Box::new(r)));
                };
                let query = LogQuery {
                    scope: WorkloadFilter {
                        deployment_id: Some(r.deployment.deployment_id),
                        version: Some(r.deployment.version.0),
                        node_id: Some(r.node_id),
                        instance_id: Some(instance_id),
                        run: Some(run),
                        component: None,
                    },
                    time: TimeRange {
                        start: Some(r.started_at.saturating_sub(60_000)),
                        end: Some(end.saturating_add(60_000)),
                    },
                    limit: 20,
                    include_raw: true,
                    newest_first: true,
                    ..Default::default()
                };
                let nodes = vec![r.node_id];
                completion = Completion::Report(r);
                (nodes, NodeQuery::QueryLogs(query))
            }
        };
        Ok(Reply::Plan(Box::new(Plan {
            nodes,
            query,
            completion,
        })))
    }
}

impl Plan {
    pub(super) fn finish(self, replies: BTreeMap<u64, NodeReply>) -> Result<Reply> {
        if let NodeQuery::QueryMetrics(q) = self.query {
            return combine(q.mode, replies).map(Reply::Metrics);
        }
        let result = replies.into_values().next().unwrap();
        if let Completion::Report(mut r) = self.completion {
            if let NodeReply::Logs(rows) = result {
                r.warnings.extend(rows.warnings().map(String::from));
                let lines = rows.records().take(20).map(|row| {
                    let line = match row.raw().filter(|v| !v.is_empty()) {
                        Some(bytes) => String::from_utf8_lossy(bytes),
                        None => row.message().into(),
                    };
                    line.trim_end_matches(['\r', '\n']).to_owned()
                });
                r.log_lines
                    .extend(lines.collect::<Vec<_>>().into_iter().rev());
            } else {
                r.warnings
                    .push(format!("logs unavailable on node {}", r.node_id));
            }
            return Ok(Reply::RunReport(Box::new(r)));
        }
        match (self.query, result) {
            (NodeQuery::QueryLogs(_), NodeReply::Logs(rows)) => Ok(Reply::DeploymentLogs(rows)),
            (NodeQuery::QueryLogs(q), NodeReply::CompressedLogs(payload))
                if q.accept_compression == Some(payload.algorithm()) =>
            {
                Ok(Reply::CompressedDeploymentLogs(payload))
            }
            (NodeQuery::PrepareOutput(_), NodeReply::Finished) => Ok(Reply::Done),
            _ => Err(Error::Unavailable),
        }
    }
}

enum Warning<'a> {
    Stated(String),
    Reported(Items<'a, String>),
}

// Merge in node order. Never place samples from different time grids in the same bucket.
fn combine(mode: Mode, replies: BTreeMap<u64, NodeReply>) -> Result<MetricResultsView> {
    let mut first = None;
    let mut latest = vec![];
    let mut ranges = vec![];
    let mut warnings = vec![];
    for (node, result) in &replies {
        let NodeReply::Metrics(rows) = result else {
            warnings.push(Warning::Stated(format!(
                "metrics unavailable on node {node}"
            )));
            continue;
        };
        match (rows.data(), mode) {
            (MetricDataView::Latest(v), Mode::Latest) if ranges.is_empty() => latest.push(v),
            (MetricDataView::Range(v), Mode::Range { .. })
                if latest.is_empty()
                    && ranges.first().is_none_or(|out: &RangeView<&[u8]>| {
                        (out.start(), out.step_ms(), out.buckets())
                            == (v.start(), v.step_ms(), v.buckets())
                    }) =>
            {
                ranges.push(v)
            }
            _ => {
                warnings.push(Warning::Stated(format!(
                    "incompatible metrics on node {node}"
                )));
                warnings.push(Warning::Reported(rows.warnings()));
                continue;
            }
        }
        first.get_or_insert(rows);
        warnings.push(Warning::Reported(rows.warnings()));
    }
    let first = first.ok_or(Error::Unavailable)?;
    if let [Warning::Reported(_)] = warnings.as_slice() {
        return Ok(first.clone());
    }
    let warnings = Listed(
        warnings
            .into_iter()
            .flat_map(|w| -> Box<dyn Iterator<Item = String>> {
                match w {
                    Warning::Stated(text) => Box::new(std::iter::once(text)),
                    Warning::Reported(texts) => Box::new(texts.map(String::from)),
                }
            }),
    );
    let merged = if let Some(out) = ranges.first() {
        let scanned = ranges.iter().map(|v| v.scanned_rows());
        let range = out.with(|e| {
            e.series(Joined(ranges.iter().map(|v| v.series())));
            e.scanned_rows(scanned.fold(0u64, u64::saturating_add));
            e.took_ms(ranges.iter().map(|v| v.took_ms()).max().unwrap_or(0));
        })?;
        first.with(|e| {
            e.data(MetricDataView::Range(range.as_ref()));
            e.warnings(warnings);
        })?
    } else {
        let out = latest.first().expect("a first result of either mode");
        let samples = out.with(|e| {
            e.samples(Joined(latest.iter().map(|v| v.samples())));
            e.volumes(Joined(latest.iter().map(|v| v.volumes())));
        })?;
        first.with(|e| {
            e.data(MetricDataView::Latest(samples.as_ref()));
            e.warnings(warnings);
        })?
    };
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_merge_preserves_gaps_and_reports_incompatible_sources() -> Result<()> {
        let reply = |node_id, step_ms| {
            NodeReply::Metrics(datamodel::views::of(&MetricResults {
                data: MetricData::Range(Range {
                    start: 0,
                    step_ms,
                    buckets: 2,
                    series: vec![Series {
                        source: MetricSource {
                            node_id,
                            instance: None,
                        },
                        field: "cpu".into(),
                        kind: 1,
                        values: vec![None, Some(0.2)],
                    }],
                    scanned_rows: 5,
                    took_ms: node_id as u32,
                }),
                warnings: vec![],
            }))
        };
        let mode = Mode::Range {
            time: TimeRange {
                start: Some(0),
                end: Some(20),
            },
            step_ms: 10,
        };
        let results = combine(
            mode,
            BTreeMap::from([(2, reply(2, 10)), (1, reply(1, 10)), (3, reply(3, 20))]),
        )?
        .to_owned_record()?;
        let MetricData::Range(data) = results.data else {
            panic!()
        };
        assert_eq!(data.series.len(), 2);
        assert_eq!(data.series[0].source.node_id, 1);
        assert_eq!(data.series[1].values, [None, Some(0.2)]);
        assert_eq!((data.scanned_rows, data.took_ms), (10, 2));
        assert_eq!(results.warnings.len(), 1);
        Ok(())
    }
}
