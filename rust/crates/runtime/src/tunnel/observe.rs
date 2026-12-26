use super::*;
use crate::observability as o;
use datamodel::entities::core::{DeploymentRef, PositiveU32};

pub(super) fn deployment(v: p::DeploymentVersion) -> DeploymentRef {
    DeploymentRef {
        deployment_id: v.deployment_id,
        version: PositiveU32(v.version),
    }
}

fn version(v: DeploymentRef) -> p::DeploymentVersion {
    p::DeploymentVersion {
        deployment_id: v.deployment_id,
        version: v.version.0,
    }
}

fn filter(v: p::WorkloadFilter) -> o::WorkloadFilter {
    o::WorkloadFilter {
        deployment_id: v.deployment_id,
        node_id: v.node_id,
        version: v.version,
        instance_id: v.instance_id,
        run: v.run,
        component: v.component.map(|c| match c {
            p::NodeComponent::Agent => o::Component::Agent,
            p::NodeComponent::Net => o::Component::Net,
        }),
    }
}
fn scope(v: o::WorkloadFilter) -> p::WorkloadFilter {
    p::WorkloadFilter {
        deployment_id: v.deployment_id,
        node_id: v.node_id,
        version: v.version,
        instance_id: v.instance_id,
        run: v.run,
        component: v.component.map(|c| match c {
            o::Component::Agent => p::NodeComponent::Agent,
            o::Component::Net => p::NodeComponent::Net,
        }),
    }
}
pub(super) fn logs(v: p::LogQuery) -> o::LogQuery {
    o::LogQuery {
        scope: filter(v.scope),
        time: o::TimeRange {
            start: v.time.start,
            end: v.time.end,
        },
        filters: v.filters,
        limit: v.limit,
        histogram_buckets: v.histogram_buckets,
        include_raw: v.include_raw,
        newest_first: v.newest_first,
        accept_compression: v.accept_compression,
    }
}
pub(super) fn metrics(v: p::MetricsQuery) -> o::MetricsQuery {
    o::MetricsQuery {
        scope: match v.scope {
            p::MetricsQueryScope::WorkloadFilter(f) => o::Scope::Workload(filter(f)),
            p::MetricsQueryScope::Nodes(n) => o::Scope::Nodes(n.node_id),
        },
        mode: match v.mode {
            p::MetricsQueryMode::Latest(_) => o::Mode::Latest,
            p::MetricsQueryMode::Range(r) => o::Mode::Range {
                time: o::TimeRange {
                    start: r.time.start,
                    end: r.time.end,
                },
                step_ms: r.step_ms,
            },
        },
        fields: v.fields,
    }
}
pub(super) fn query(v: NodeQuery) -> M {
    match v {
        NodeQuery::Transfer(v) => m::TransferCustody::Request(v).into(),
        NodeQuery::Contribute(v) => m::Contribute::Request(v).into(),
        NodeQuery::Rewrap(v) => m::RewrapCustody::Request(*v).into(),
        NodeQuery::PrepareOutput(d) => m::ClusterPrepareOutput::Request(version(d)).into(),
        NodeQuery::QueryLogs(q) => m::QueryLogs::Request(p::LogQuery {
            scope: scope(q.scope),
            time: p::TimeRange {
                start: q.time.start,
                end: q.time.end,
            },
            filters: q.filters,
            limit: q.limit,
            histogram_buckets: q.histogram_buckets,
            include_raw: q.include_raw,
            newest_first: q.newest_first,
            accept_compression: q.accept_compression,
        })
        .into(),
        NodeQuery::QueryMetrics(q) => m::QueryMetrics::Request(p::MetricsQuery {
            scope: match q.scope {
                o::Scope::Workload(f) => p::MetricsQueryScope::WorkloadFilter(scope(f)),
                o::Scope::Nodes(node_id) => p::MetricsQueryScope::Nodes(p::Nodes { node_id }),
            },
            mode: match q.mode {
                o::Mode::Latest => p::MetricsQueryMode::Latest(p::MetricsQueryLatest {}),
                o::Mode::Range { time, step_ms } => {
                    p::MetricsQueryMode::Range(p::MetricsQueryRange {
                        time: p::TimeRange {
                            start: time.start,
                            end: time.end,
                        },
                        step_ms,
                    })
                }
            },
            fields: q.fields,
        })
        .into(),
    }
}
pub(super) fn report(r: o::Report) -> p::Report {
    p::Report {
        deployment: version(r.deployment),
        node_id: r.node_id,
        instance_ordinal: r.instance_ordinal,
        run: r.run,
        started_at: r.started_at,
        stopped_at: r.stopped_at,
        exit_code: r.exit_code,
        log_lines: r.log_lines,
        warnings: r.warnings,
        status: r.status,
        crash_reason: r.crash_reason,
    }
}
