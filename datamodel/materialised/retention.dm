/// Membership of minimum materialised state after a System.Prune block.
/// Apply the rules of the protocol version governing the block. Scheduling
/// a prune is a primary decision. Its effect is reproducible from the log.
laws global retention@G1 {
    explicit_prune@1 {
        prose "Only System.Prune removes retained versions. Use the preceding SystemConfig.settings.retention and the prune block's time. A change of policy alone removes nothing and cannot restore a removed version. Before provisioning keep everything."
    }
    age@2 {
        prose "Forever never qualifies. Days qualifies when block time minus the start time is at least days times 86400000 milliseconds. Use mathematical integers without wraparound. Acceptance means the time of the block that committed a version. Never consult a local clock."
    }
    configuration@3 {
        prose "For every core type except Instance and ControlWrite, keep the current live version. ControlWrite keeps every version under its own retention law. Test superseded versions against configuration from acceptance of their immediate successor, including a delete. Test a deletion record from its own acceptance. Keep the deletion record while any version of that entity survives."
    }
    instances@4 {
        prose "Keep every version of an Instance until Finalized. Test the whole history together against instances from acceptance of Finalized."
    }
    statuses@5 {
        prose "For NodeObservedStatus, NodeReportedStatus and InstanceStatus test superseded versions against statuses from acceptance of the immediate successor. Keep the latest node status of each kind and the latest status of an unfinished instance. Test the last status of a finalized instance from the later of finalization and acceptance of that status. Never expose an older status as current."
    }
    chunks@6 {
        prose "Test each LogChunk against logs and each NodeMetricsChunk and DeploymentMetricsChunk against metrics. Test all versions of one chunk together from max_time of the last non-deleted value, in epoch milliseconds. Copying or moving a chunk does not restart its age."
    }
    dependencies@7 {
        prose "Start with versions that fail the age test or must be kept. Repeatedly add their required dependencies until the set stops growing. Keep exactly this set. A pin from a version removed in this prune does not by itself delay removal. Historical IDs alone do not pin records."
    }
    pins@8 {
        prose "A surviving InstanceStatus requires its Instance. A surviving Instance requires the exact deployment version it names. Follow every SecretRef, PlainValueRef and AssetRef, including those in retained deployments, ingress configurations, settings and issued ACME attempts. Keep the AssetContent of each retained Asset and the SystemConfig version named by each retained AssetArchive or ChunkArchive."
    }
    keys@9 {
        prose "Preserve the CustodialKey, CustodianContribution, recovery and GuardKey coverage required by the key retention laws for every retained Secret version. Pruning grants no access, revives no retired pair and changes no active role or root."
    }
    result@10 {
        prose "Remove all other versions in both partitions at this block. Increment each type's pruned.versions by the number removed and pruned.entities once for each ID losing its last version. Preserve allocation counters and version numbers. Commit the resulting roots even when neither set changed."
    }
}
