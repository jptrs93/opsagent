// A worker and its child are a single release with two independent hashes.
export function nextSoftware(architecture, release) {
    const pair = release?.binaries.find(binary => binary.architecture === architecture);
    if (!pair?.sha256 || !pair.reconcilerSha256) return null;
    return {
        agent: {version: release.version, sha256: pair.sha256},
        reconciler: {version: release.version, sha256: pair.reconcilerSha256},
    };
}

// Only the restarted worker can acknowledge the installed version. An
// unrelated reconciliation of the proxy does not complete this step.
export function softwareProgress(machine, version) {
    if (machine.agentWanted !== version || machine.reconcilerWanted !== version) return {state: 'waiting', detail: ''};
    if (machine.agentFailure != null) return {state: 'failed', detail: machine.agentFailure || 'Worker upgrade failed'};
    return {state: machine.agentVersion === version ? 'done' : 'waiting', detail: ''};
}

export const upgradeOrder = (machines) => (machines || [])
    .filter(machine => !machine.evicted && !machine.isPrimary && !machine.isStandby)
    .sort((a, b) => (a.name || '').localeCompare(b.name || '') || a.id - b.id);

// nvidiaLine is the NVIDIA software a machine reported, or '' when it reported
// none. A machine states the driver it has loaded and the toolkit it found.
export function nvidiaLine(driver, toolkit) {
    if (!driver && !toolkit) return "";
    return `driver ${driver || "not loaded"}, container toolkit ${toolkit || "not found"}`;
}

// softwareLine is the version a machine runs of a part, with the version it
// is to run when that is another.
export function softwareLine(running, wanted) {
    if (!wanted || wanted === running) return running || '-';
    return `${running || '-'} → ${wanted}`;
}
