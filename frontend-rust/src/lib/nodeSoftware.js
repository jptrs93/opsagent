import {reconcileFailureText} from './reconcileFailure.js';

export const KEEP = 'keep', SAME = 'same';

const sameBytes = (a, b) => !!a && !!b && a.length === b.length && a.every((byte, i) => byte === b[i]);

// nextRelease is what a write states of a node: its release, which is the
// agent and its reconciler, and the proxy release of a node that runs
// containers. release is a release or KEEP. proxy is a release, KEEP, or
// SAME for no proxy release: the node then runs the proxy of the release it
// runs. KEEP takes what the node states now. time is the time of the write.
// A node installs a stated release whose time is later than the time of an
// install made on the machine, so the release is stated with the time of
// the write when it is another release than the node states, or when the
// node runs an install made on the machine. The result is null when a
// release has no checksum for the architecture of the node.
export function nextRelease(machine, release, proxy, time) {
    const binaries = of => of.binaries.find(binary => binary.architecture === machine.architecture);
    let stated = machine.release;
    if (release !== KEEP) {
        const pair = binaries(release);
        if (!pair?.sha256 || !pair.reconcilerSha256) return null;
        const same = stated && stated.version === release.version
            && sameBytes(stated.agentSha256, pair.sha256) && sameBytes(stated.reconcilerSha256, pair.reconcilerSha256);
        if (!same || machine.externalTime != null) {
            stated = {version: release.version, agentSha256: pair.sha256, reconcilerSha256: pair.reconcilerSha256, time};
        }
    }
    if (!machine.containers) return {release: stated};
    if (proxy === SAME) return {release: stated};
    if (proxy === KEEP) return {release: stated, proxy: machine.proxy};
    const sha256 = binaries(proxy)?.reconcilerSha256;
    return sha256 ? {release: stated, proxy: {version: proxy.version, sha256}} : null;
}

// wantedOf is the versions a statement of nextRelease names, '' for a part
// it leaves out.
export const wantedOf = stated => ({release: stated.release?.version || '', proxy: stated.proxy?.version || ''});

// The node states the outcome once it runs the release and, when it runs
// containers, the proxy: the proxy release, or the proxy of the release it
// runs when none is stated. A status of an earlier version of the node does
// not complete the step. A node that keeps an install made on the machine
// has nothing left to do for its release, which is the state held.
export function releaseProgress(machine, wanted) {
    if (machine.agentWanted !== wanted.release || machine.proxyWanted !== wanted.proxy) return {state: 'waiting', detail: ''};
    if (machine.agentFailure != null) return {state: 'failed', detail: reconcileFailureText('release', machine.agentFailure)};
    if (machine.proxyFailure != null) return {state: 'failed', detail: reconcileFailureText('proxy', machine.proxyFailure)};
    const release = machine.held || !wanted.release || machine.agentVersion === wanted.release;
    const proxy = !machine.containers || machine.netVersion === (wanted.proxy || machine.agentVersion);
    if (!machine.settled || !release || !proxy) return {state: 'waiting', detail: ''};
    return {state: machine.held ? 'held' : 'done', detail: ''};
}

// Every node runs the agent, so every member can be told a release. The
// node that hosts the cluster restarts the cluster with its agent, so it is
// last, after the standby.
const upgradeRank = machine => machine.isLeader ? 2 : machine.isStandby ? 1 : 0;
export const upgradeOrder = (machines) => (machines || [])
    .filter(machine => !machine.evicted)
    .sort((a, b) => upgradeRank(a) - upgradeRank(b) || (a.name || '').localeCompare(b.name || '') || a.id - b.id);

// nvidiaLine is the NVIDIA software a machine reported, or '' when it reported
// none. A machine states the driver it has loaded and the toolkit it found.
export function nvidiaLine(driver, toolkit) {
    if (!driver && !toolkit) return "";
    return `driver ${driver || "not loaded"}, container toolkit ${toolkit || "not found"}`;
}

// runtimeLine is the container runtimes a machine reported with the version
// of each, or '' when it reported none.
export const runtimeLine = versions => [versions?.containerd && `containerd ${versions.containerd}`, versions?.runc && `runc ${versions.runc}`]
    .filter(Boolean).join(' · ');

// softwareLine is the version a machine runs of a part, with the version it
// is to run when that is another.
export function softwareLine(running, wanted) {
    if (!wanted || wanted === running) return running || '-';
    return `${running || '-'} → ${wanted}`;
}

// releaseLine is the release a machine runs. An install made on the machine
// is named, with the release the cluster states when the node keeps the
// install over it.
export function releaseLine(machine) {
    if (machine.externalTime == null) return softwareLine(machine.agentVersion, machine.agentWanted);
    if (!machine.held) return `${softwareLine(machine.agentVersion, machine.agentWanted)}, installed on the machine`;
    if (machine.agentWanted === machine.agentVersion) return `${machine.agentVersion}, installed on the machine`;
    return `${machine.agentVersion}, installed on the machine after ${machine.agentWanted} was stated`;
}

// proxyLine is the proxy a machine runs, '-' for a node that runs no
// containers. A node that states no proxy release runs the proxy of the
// release it runs.
export function proxyLine(machine) {
    if (!machine.containers) return '-';
    return softwareLine(machine.netVersion, machine.proxyWanted || machine.agentVersion);
}
