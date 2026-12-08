// The software of a node as the Nodes page states it: a release of the agent
// and a release of the proxy, each with the hash of its binary for the
// architecture of the node, read from the releases the primary lists.

// releaseHash is the SHA-256 of the binary of release for architecture, or
// undefined when the release states none.
export const releaseHash = (release, architecture) =>
    (release?.binaries || []).find(binary => Number(binary.architecture) === Number(architecture))?.sha256;

// nextSoftware is the software of a node with the parts chosen moved to
// release, and the other parts as the node holds them. It returns null when
// the release states no hash for the architecture of the node, since a write
// of another version is refused without one.
export function nextSoftware(software, architecture, release, {agent = true, net = true} = {}) {
    const sha256 = releaseHash(release, architecture);
    if (!sha256) return null;
    const moved = () => ({version: release.version, sha256});
    return {
        agent: agent ? moved() : {...software?.agent},
        net: net ? moved() : {...software?.net},
    };
}

// softwareProgress is how a machine stands against the versions it is to
// run. It waits until the node is told those versions and the latest status
// the node stated is of the version of the node the tree holds: the node
// states a status once its agent and its proxy each have an outcome. It is
// then failed when the status lists a failure of either, and done otherwise.
export function softwareProgress(machine, wanted) {
    if (!machine.settled || machine.agentWanted !== wanted.agent || machine.netWanted !== wanted.net) return {state: 'waiting', detail: ''};
    if (machine.agentFailure != null) return {state: 'failed', detail: machine.agentFailure || 'the agent failed to install the release'};
    if (machine.proxyFailure != null) return {state: 'failed', detail: machine.proxyFailure || 'the proxy does not run'};
    return {state: 'done', detail: ''};
}

// upgradeOrder is the members a rollout walks: the workers by name, and the
// primary last, so a release that breaks a node stops before the primary.
export const upgradeOrder = (machines) => (machines || [])
    .filter(machine => !machine.evicted)
    .sort((a, b) => (a.isPrimary - b.isPrimary) || (a.name || '').localeCompare(b.name || '') || a.id - b.id);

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
