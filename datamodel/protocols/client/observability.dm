import "entities/reported"

type ArchiveCounts {
    chunks@1: u32
    size_bytes@2: u64
}

type ArchiveKind {
    local@1: ArchiveCounts
    archived@2: ArchiveCounts
    pending@3: ArchiveCounts
    last_archived_at@4: ?i64
}

type ArchiveSummary {
    enabled@1: bool
    nodes@2: []type NodeArchive {
        node_id@1: u64
        logs@2: ArchiveKind
        deployment_metrics@3: ArchiveKind
        node_metrics@4: ArchiveKind
    }
}

type Run {
    instance_id@1: u64
    run@2: u32
}

type Report {
    deployment@1: DeploymentVersion
    node_id@2: u64
    instance_ordinal@3: u32
    run@4: u32
    started_at@5: i64
    stopped_at@6: ?i64
    exit_code@7: ?i32
    log_lines@8: []string
    warnings@9: []string
    status@10: reported.InstanceStatus.RunnerStatus.RunningStatus
    crash_reason@11: ?reported.InstanceStatus.RunnerStatus.CrashReason
}

type WorkloadFilter {
    deployment_id@1: ?u64
    node_id@2: ?u64
    version@3: ?u32
    instance_id@4: ?u64
    run@5: ?u32
    component@6: ?enum NodeComponent { Agent@1 | Net@2 }
}

type TimeRange {
    start@1: ?i64
    end@2: ?i64
}

type LogQuery {
    scope@1: WorkloadFilter
    time@2: TimeRange
    filters@3: []type Filter {
        field@1: string
        operator@2: string
        values@3: []string
        text@4: bool
    }
    limit@4: u32
    histogram_buckets@5: u32
    include_raw@6: bool
    newest_first@7: bool
    /// Absent for callers that require an ordinary Result.
    accept_compression@8: ?Compression
}

enum Compression { Gzip@1 }

/// The encoded Result of this operation, compressed as a single stream.
type CompressedPayload {
    algorithm@1: Compression
    uncompressed_size@2: u32
    data@3: bytes
}

type LogResults {
    records@1: []type LogRecord {
        time@1: i64
        level@2: string
        message@3: string
        fields@4: map<string, string>
        raw@5: ?bytes
        version@6: u32
        stream@7: i32
        ordinal@8: u32
        run@9: u32
        node_id@10: u64
        seq@11: u64
    }
    stats@2: type Stats {
        start@1: i64
        end@2: i64
        scanned@3: u64
        matched@4: u64
        sampled@5: u64
        truncated@6: bool
        took_ms@7: u32
    }
    histogram@3: ?type Histogram {
        start@1: i64
        bucket_ms@2: u64
        counts_by_level@3: map<string, []u64>
    }
    fields@4: []type FieldStats {
        name@1: string
        coverage@2: f64
        distinct@3: u64
        top@4: map<string, u64>
        other@5: u64
    }
    warnings@5: []string
}

type MetricsQuery {
    scope@1: oneof {
        WorkloadFilter@1
        type Nodes {
            node_id@1: ?u64
        }@2
    }
    mode@2: oneof {
        type Latest {
        }@1
        type Range {
            time@1: TimeRange
            step_ms@2: u64
        }@2
    }
    fields@3: []string
}

type MetricSource {
    node_id@1: u64
    instance@2: ?type Instance {
        deployment@1: DeploymentVersion
        id@2: u64
        ordinal@3: u32
        run@4: u32
    }
}

type MetricResults {
    data@1: oneof {
        type Latest {
            samples@1: []type Sample {
                source@1: MetricSource
                time@2: i64
                terminal@3: bool
                counters@4: map<string, i64>
                gauges@5: map<string, f64>
                rates_per_second@6: map<string, f64>
            }
            volumes@2: []type Volume {
                deployment_id@1: u64
                node_id@2: u64
                time@3: i64
                size_bytes@4: u64
                inodes@5: u64
                walk_ms@6: u32
            }
        }@1
        type Range {
            start@1: i64
            step_ms@2: u64
            buckets@3: u32
            series@4: []type Series {
                source@1: MetricSource
                field@2: string
                kind@3: i32
                values@4: []?f64
            }
            scanned_rows@5: u64
            took_ms@6: u32
        }@2
    }
    warnings@2: []string
}

protocol Client@1 {
    /// Return the state of the archive of logs and metrics for each node.
    operation ArchiveStatus@36 {
        messages {
            Request@1: Empty
            Result@2: ArchiveSummary
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_view@1 {
                prose "Reading the state of the archive requires cluster.view."
            }
        }
    }

    /// Search the logs of a deployment, or of a component of a node, in a time
    /// range. Each field of the scope narrows the search. Return at most
    /// limit records, with the statistics of the search. A request that
    /// accepts a compression may be answered with CompressedResult, the
    /// encoded LogResults compressed.
    operation DeploymentLogs@37 {
        messages {
            Request@1: LogQuery
            Result@2: LogResults
            Refused@3: Failure
            CompressedResult@4: CompressedPayload
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.CompressedResult -> end
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            view_logs@1 {
                prose "Reading the logs of a Deployment requires deployment.view_logs on it, live or deleted. Reading the logs of a component of a node requires node.view_logs, and the node is a member."
            }
        }
    }

    /// Return the report of one run of an instance: its times, its exit, its
    /// log lines and its warnings.
    operation RunReport@38 {
        messages {
            Request@1: Run
            Result@2: Report
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            view_logs@1 {
                prose "Reading the run report of an Instance requires deployment.view_logs on its Deployment, live or deleted."
            }
        }
    }

    /// Deliver preparation output in order. Failed may follow a partial result.
    operation PrepareOutput@39 {
        messages {
            Request@1: DeploymentVersion
            Chunk@2: bytes
            Finished@3: Empty
            Failed@4: Failure
        }

        transitions {
            start on client.Request -> Streaming
            Streaming on server.Chunk -> Streaming
            Streaming on server.Finished -> end
            Streaming on server.Failed -> end
        }

        laws access {
            view_logs@1 {
                prose "Reading the build output of a Deployment requires deployment.view_logs on it, live or deleted."
            }
        }
    }

    /// Return the requested mode for workload or node metrics. An absent sample
    /// in a range represents a gap.
    operation Metrics@40 {
        messages {
            Request@1: MetricsQuery
            Result@2: MetricResults
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            view_logs@1 {
                prose "Reading the metrics of nodes requires node.view_logs, and each node read is a member. Reading the metrics of a workload requires deployment.view_logs on its Deployment, live or deleted."
            }
        }
    }
}
