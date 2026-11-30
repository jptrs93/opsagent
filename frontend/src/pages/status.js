import van from "vanjs-core";
import {
    caretRightIcon, checkIcon, chevronDownIcon, closeIcon, copyIcon, editIcon,
    plusIcon, searchIcon,
} from "../lib/icons.js";
import {deploymentsS, deploymentsStreamS, machinesS, spacesS} from "../state/deployments.js";
import {deploymentHistoryPanel} from "../components/deploymentHistory.js";
import {deploymentNetworkPolicies} from "../components/networkPolicySummary.js";
import {openDeployGroupUpdateOverlay} from "../components/openDeployGroupUpdateOverlay.js";
import {prepareOutputOverlay} from "../components/prepareOutputOverlay.js";
import {runReportOverlay} from "../components/runReportOverlay.js";
import {exportConfigOverlay} from "../components/exportConfigOverlay.js";
import {deploymentOverlay} from "../components/deploymentJsonOverlay.js";
import {deletedDeploymentsOverlay} from "../components/deletedDeploymentsOverlay.js";
import {spaceMoveOverlay} from "../components/spaceMoveOverlay.js";
import {deletedLine, deletedTag} from "../components/deletedDeployment.js";
import {formatDeploymentLabel, restartDeploymentOverlay, restartDeploymentPayload} from "../components/restartDeploymentOverlay.js";
import {capi} from "../capi/index.js";
import {nodeDisplayName} from "../lib/machines.js";
import {containerWorkload, deploymentDeleted, deploymentId as deploymentIdOf, deploymentMeta, deploymentSeq, deploymentWorkload, isSelfDeployment, placementNodeId, desiredRunning} from "../lib/deployment.js";
import {deploymentUsages} from "../lib/referenceUsage.js";
import {resolveUserDisplayName} from "../lib/users.js";
import {preparerPhase} from "../lib/preparerStatus.js";
import {crashReasonText} from "../lib/crashReason.js";
import {formatDateTime} from "../lib/date.js";
import {deletedDeploymentItem} from "../lib/deletedDeployment.js";
import {spaceDot, spacesFilter} from "../components/spacesFilter.js";

const { div, h2, p, button, input, label: labelTag, a, table, thead, tbody, tr, th, td, span, colgroup, col } = van.tags;

const INSPECTOR_WIDTH_KEY = 'opsagent_status_inspector_width';
const HIDDEN_SPACES_KEY = 'opsagent_status_hidden_spaces';
const HIDDEN_STATES_KEY = 'opsagent_status_hidden_states';
const SHOW_OPENDEPLOY_KEY = 'opsagent_show_opendeploy';
const OPENDEPLOY_SPACE_ID = 0;
const STATUS_NO_DEPLOYMENT = 1;
const STATUS_RUNNING = 2;
const STATUS_STOPPED = 3;
const STATUS_STARTING = 4;
const openDeployRepo = 'github.com/jptrs93/opsagent';

const isOpenDeployDeployment = deployment => {
    const name = deployment?.name || deployment?.name || '';
    const spaceId = Number(deployment?.spaceId ?? deployment?.spaceId ?? -1);
    return spaceId === OPENDEPLOY_SPACE_ID && (name === 'opendeploy' || name === 'opendeploy-net');
};

// makeSystemGroups collapses the per-node system deployment rows into one
// merged group row per name. Members are ordered secondaries first (by node
// name), primary last — the same order the group upgrade overlay walks.
const makeSystemGroups = (rows, machines) => {
    const byName = new Map();
    const rest = [];
    for (const row of rows) {
        if (isOpenDeployDeployment(row)) {
            if (!byName.has(row.name)) byName.set(row.name, []);
            byName.get(row.name).push(row);
        } else {
            rest.push(row);
        }
    }
    const isPrimaryNode = (nodeId) => (machines || []).some(machine => machine.isPrimary && Number(machine.id) === Number(nodeId));
    // opendeploy-net first, opendeploy last, matching the pre-group sort that
    // kept the agent's own deployment at the bottom of the table.
    const groups = ['opendeploy-net', 'opendeploy'].flatMap(name => {
        const members = byName.get(name);
        if (!members?.length) return [];
        const sorted = [...members]
            .map(member => ({...member, isPrimaryNode: isPrimaryNode(member.nodeId)}))
            .sort((a, b) => (a.isPrimaryNode - b.isPrimaryNode)
                || (a.node || '').localeCompare(b.node || '')
                || (a.id - b.id));
        return [{
            isSystemGroup: true,
            id: sorted[0].id,
            name,
            spaceId: OPENDEPLOY_SPACE_ID,
            spaceName: sorted[0].spaceName,
            members: sorted,
        }];
    });
    return {rest, groups};
};

function loadInspectorWidth() {
    try {
        const v = parseFloat(localStorage.getItem(INSPECTOR_WIDTH_KEY));
        if (v >= 340 && v <= 760) return v;
    } catch {}
    return 448;
}

function saveInspectorWidth(px) {
    try { localStorage.setItem(INSPECTOR_WIDTH_KEY, String(px)); } catch {}
}

function loadHiddenSpaces() {
    try {
        const raw = localStorage.getItem(HIDDEN_SPACES_KEY);
        if (raw) return new Set(JSON.parse(raw).map(Number));
        if (localStorage.getItem(SHOW_OPENDEPLOY_KEY) === 'true') return new Set();
    } catch {}
    return new Set([OPENDEPLOY_SPACE_ID]);
}

function saveHiddenSpaces(set) {
    try { localStorage.setItem(HIDDEN_SPACES_KEY, JSON.stringify([...set])); } catch {}
}

// The state filter keys off the deployment's desired state (the running flag
// in its config), not what the runner currently reports: a crashed or
// starting deployment that is meant to run belongs with the running ones.
// Stopped deployments are hidden by default.
const RUN_STATES = [
    {key: 'running', label: 'Running', dot: 'bg-green-500'},
    {key: 'stopped', label: 'Stopped', dot: 'bg-gray-500'},
];
const DEFAULT_HIDDEN_STATES = new Set(['stopped']);
const rowRunState = (row) => (row.isSystemGroup || row.runnerType === 'opendeploy' || row.desiredRunning) ? 'running' : 'stopped';

function loadHiddenStates() {
    try {
        const raw = localStorage.getItem(HIDDEN_STATES_KEY);
        if (raw) return new Set(JSON.parse(raw).map(String));
    } catch {}
    return new Set(DEFAULT_HIDDEN_STATES);
}

function saveHiddenStates(set) {
    try { localStorage.setItem(HIDDEN_STATES_KEY, JSON.stringify([...set])); } catch {}
}

// addressReferrers lists deployments whose env vars resolve the address of
// deploymentId — the same references the server refuses deletion over. Env
// address refs are fully visible client-side, so the dialog can warn before
// the delete is even attempted.
const addressReferrers = (deploymentId) =>
    deploymentUsages(deploymentsS.val, spacesS.val, machinesS.val, (candidate) => {
        const envVars = containerWorkload(candidate?.config)?.runtime?.envVars || {};
        return Object.values(envVars).some(
            (envVar) => Number(envVar?.value?.address?.deploymentId || 0) === Number(deploymentId),
        );
    });

const volumeReferrers = (deploymentId) =>
    deploymentUsages(deploymentsS.val, spacesS.val, machinesS.val, (candidate) => {
        const mounts = containerWorkload(candidate?.config)?.runtime?.crossDeploymentMounts || [];
        return mounts.some((mount) => Number(mount?.deploymentId || 0) === Number(deploymentId));
    });

const deleteReferrerWarning = (testId, what, referrers) => referrers.length === 0 ? '' : div(
    {class: "text-sm text-amber-400 flex flex-col gap-1", "data-testid": testId},
    p(`Deletion will fail: its ${what} by ${referrers.length === 1 ? 'this deployment' : 'these deployments'}:`),
    ...referrers.map((ref) => p({class: "pl-4"}, `${ref.space} / ${ref.node} / ${ref.name}`)),
);

function deleteDeploymentOverlay(deploymentRow, close) {
    const saving = van.state(false);
    const error = van.state('');
    const label = formatDeploymentLabel(deploymentRow);
    const referrers = addressReferrers(deploymentRow.id);
    const mounters = volumeReferrers(deploymentRow.id);

    const confirmDelete = async () => {
        if (saving.val) return;
        error.val = '';
        saving.val = true;
        try {
            await capi.postV1DeploymentsDelete({
                deploymentId: deploymentRow.id,
                expectedSeq: Number(deploymentRow.seq || 0),
            });
            close();
        } catch (e) {
            error.val = e?.message || 'Deleting deployment failed.';
        } finally {
            saving.val = false;
        }
    };

    return div(
        {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4", "data-testid": "deployment-delete-overlay"},
        div(
            {class: "card w-full max-w-md flex flex-col gap-4 shadow-2xl"},
            h2({class: "text-base font-semibold"}, "Delete deployment"),
            p({class: "text-sm text-gray-300"}, `Are you sure you want to delete ${label}? This removes it from the deployment list.`),
            p({class: "text-sm text-gray-300", "data-testid": "deployment-delete-volume-warning"}, "Its data volume on the node is deleted permanently. This cannot be undone."),
            deleteReferrerWarning("deployment-delete-referrers", "address is referenced", referrers),
            deleteReferrerWarning("deployment-delete-volume-referrers", "volume is mounted", mounters),
            () => error.val ? p({class: "text-sm text-red-400"}, error.val) : '',
            div({class: "flex items-center justify-end gap-2"},
                button({
                    type: "button",
                    class: "dep-btn text-xs px-3 py-1",
                    disabled: () => saving.val,
                    onclick: close,
                }, "Cancel"),
                button({
                    type: "button",
                    class: "dep-btn dep-btn-danger text-xs px-3 py-1",
                    disabled: () => saving.val,
                    onclick: confirmDelete,
                }, () => saving.val ? "Deleting..." : "Delete"),
            ),
        ),
    );
}

function resetNixStoreOverlay(deploymentRow, close) {
    const saving = van.state(false);
    const error = van.state('');
    const done = van.state(false);
    const repo = deploymentRow.repo || '';

    const confirmReset = async () => {
        if (saving.val) return;
        error.val = '';
        saving.val = true;
        try {
            await capi.postV1NixStoreReset({repo});
            done.val = true;
        } catch (e) {
            error.val = e?.message || 'Requesting the store reset failed.';
        } finally {
            saving.val = false;
        }
    };

    return div(
        {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4", "data-testid": "nix-store-reset-overlay"},
        div(
            {class: "card w-full max-w-md flex flex-col gap-4 shadow-2xl"},
            h2({class: "text-base font-semibold"}, "Reset Nix build store"),
            p({class: "text-sm text-gray-300"}, `Every node discards its Nix build store for ${repo} and reseeds it before the next build. The next build of each deployment from this repository fetches every dependency again.`),
            () => error.val ? p({class: "text-sm text-red-400"}, error.val) : '',
            () => done.val ? p({class: "text-sm text-green-400", "data-testid": "nix-store-reset-done"}, "Reset requested.") : '',
            div({class: "flex items-center justify-end gap-2"},
                button({
                    type: "button",
                    class: "dep-btn text-xs px-3 py-1",
                    disabled: () => saving.val,
                    onclick: close,
                }, () => done.val ? "Close" : "Cancel"),
                () => done.val ? '' : button({
                    type: "button",
                    class: "dep-btn dep-btn-danger text-xs px-3 py-1",
                    "data-testid": "nix-store-reset-confirm",
                    disabled: () => saving.val,
                    onclick: confirmReset,
                }, () => saving.val ? "Requesting..." : "Reset store"),
            ),
        ),
    );
}

function revertDeploymentTargetVersionOverlay(deploymentId, historyConfig, getCurrentConfig, close) {
    const saving = van.state(false);
    const error = van.state('');
    const targetVersion = deploymentWorkload(historyConfig)?.version || '';
    const historyVersion = Number(deploymentMeta(historyConfig).version || 0);
    const currentConfig = getCurrentConfig();
    const currentNodeId = placementNodeId(currentConfig);
    const label = currentConfig
        ? formatDeploymentLabel({
            id: deploymentId,
            spaceName: `space ${currentConfig.deployment?.spaceId ?? 0}`,
            node: currentNodeId ? nodeDisplayName(currentNodeId, machinesS.val) : '',
            name: currentConfig.deployment?.name || '',
        })
        : `#${deploymentId}`;

    const confirmRevert = async () => {
        if (saving.val) return;
        error.val = '';
        if (!targetVersion) {
            error.val = 'This history entry does not contain a target version.';
            return;
        }
        const current = getCurrentConfig();
        if (!current) {
            error.val = 'Deployment no longer exists.';
            return;
        }
        saving.val = true;
        try {
            const request = {
                deploymentId,
                expectedSeq: deploymentSeq(current),
            };
            // A spec update carries the version inside the container spec and
            // leaves the running flag alone; a version-only update would also
            // start the deployment.
            const spec = structuredClone(current.deployment?.spec || {});
            const container = spec.workload?.value?.container;
            if (container) {
                container.version = targetVersion;
                request.update = {spec: {spec}};
            } else {
                request.update = {versionOnly: {targetVersion}};
            }
            await capi.postV1DeploymentsUpdate(request);
            close();
        } catch (e) {
            error.val = e?.message || 'Reverting target version failed.';
        } finally {
            saving.val = false;
        }
    };

    return div(
        {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4", "data-testid": "deployment-revert-target-overlay"},
        div(
            {class: "card w-full max-w-lg flex flex-col gap-4 shadow-2xl"},
            h2({class: "text-base font-semibold"}, "Revert target version"),
            p({class: "text-sm text-gray-300"}, `Revert ${label} to the target version from config v${historyVersion}?`),
            p({class: "text-xs text-gray-400"}, "This only changes the desired target version and preserves the deployment's current running or stopped state."),
            div(
                {class: "rounded-lg border border-gray-700 bg-gray-950/60 slate:bg-code graphite:bg-code px-3 py-2 font-mono text-xs text-blue-200 slate:text-asset graphite:text-gray-200 break-all"},
                targetVersion || 'No target version',
            ),
            () => error.val ? p({class: "text-sm text-red-400"}, error.val) : '',
            div({class: "flex items-center justify-end gap-2"},
                button({
                    type: "button",
                    class: "dep-btn text-xs px-3 py-1",
                    disabled: () => saving.val,
                    onclick: close,
                }, "Cancel"),
                button({
                    type: "button",
                    class: "dep-btn dep-btn-blue text-xs px-3 py-1",
                    disabled: () => saving.val || !targetVersion,
                    onclick: confirmRevert,
                }, () => saving.val ? "Reverting..." : "Revert target"),
            ),
        ),
    );
}

const deploymentSourceView = (config) => {
    if (isOpenDeployDeployment(config?.deployment)) {
        return {variant: 'githubRelease', repo: openDeployRepo};
    }
    const source = deploymentWorkload(config)?.source?.value || {};
    if (source.nixImageBuild) {
        return {variant: 'nixImageBuild', repo: source.nixImageBuild.repo || ''};
    }
    if (source.remoteImage) {
        return {variant: 'containerImage', repo: source.remoteImage.image || ''};
    }
    return {variant: '', repo: ''};
};

// mapDeploymentsToView keeps one table row per desired deployment while
// preserving an oldest-first view of every non-final instance.
const mapDeploymentsToView = (deployments, spaces, machines) => {
    if (!Array.isArray(deployments)) return [];
    const spaceNames = new Map((spaces || []).map(space => [space.id, space.name]));
    const machinesByNodeId = new Map((machines || [])
        .filter(machine => Number(machine.id || 0))
        .map(machine => [Number(machine.id), machine]));

    return deployments.filter(d => deploymentIdOf(d.config) && !deploymentDeleted(d.config))
        .map((d) => deploymentRowView(d, spaceNames, machines, machinesByNodeId));
};

const deploymentRowView = (d, spaceNames, machines, machinesByNodeId) => {
    const id = deploymentIdOf(d.config);
    const meta = deploymentMeta(d.config);
    const instanceId = d.instance?.id || 0;
    const identity = {spaceId: d.config.deployment?.spaceId, name: d.config.deployment?.name};
    const spec = d.config.deployment?.spec || {};
    const workload = deploymentWorkload(d.config) || {};
    const runner = d.status?.runner || {};
    const prep = d.status?.preparer || {};
    const {variant, repo} = deploymentSourceView(d.config);

    const runnerType = isSelfDeployment(d.config) ? 'opendeploy' : 'container';
    const spaceId = identity.spaceId || 0;
    const nodeId = placementNodeId(d.config);
    const node = nodeDisplayName(nodeId, machines);
    const nodeMissing = Boolean(nodeId) && !machinesByNodeId.has(nodeId);
    const neverStarted = !d.instance && !desiredRunning(d.config);
    const existingStatus = runner.status || (neverStarted ? STATUS_STOPPED : 0);
    const uiExistingStatus = nodeMissing && existingStatus === STATUS_RUNNING ? 0 : existingStatus;
    const systemDeployment = isOpenDeployDeployment({spaceId, name: identity.name});
    const instances = (d.instances || []).map((state) => {
        const instance = state.instance || {};
        const instanceRunner = state.status?.runner || {};
        const instancePrep = state.status?.preparer || {};
        const pinnedVersion = deploymentWorkload(state.config)?.version || '';
        const instanceNodeId = Number(instance.nodeId || nodeId);
        const instanceNodeMissing = Boolean(instanceNodeId) && !machinesByNodeId.has(instanceNodeId);
        const instanceStatus = instanceRunner.status || 0;
        const sourceView = deploymentSourceView(state.config);
        return {
            instanceId: instance.id || 0,
            deploymentVersion: Number(instance.deployment?.version || 0),
            deploymentSpecVersion: Number(state.config?.meta?.specVersion || 0),
            node: nodeDisplayName(instanceNodeId, machines),
            runnerPresent: Boolean(state.status?.runner),
            existingStatus: instanceNodeMissing && instanceStatus === STATUS_RUNNING ? 0 : instanceStatus,
            existingVersion: instanceRunner.runningVersion || pinnedVersion,
            deployedVersion: workload.version || '',
            numberOfRestarts: instanceRunner.numberOfRestarts || 0,
            crashReason: Number(instanceRunner.crashReason || 0),
            lastRestartAt: instanceRunner.lastRestartAt,
            preparer: instancePrep,
            // The instance's own pinned config is what its preparer worked
            // on, so a rollover shows each instance against its own version.
            prepareVersion: pinnedVersion || workload.version || '',
            targetState: instance.state || 0,
            nodeMissing: instanceNodeMissing,
            ...sourceView,
        };
    });

    return {
        id,
        instanceId,
        name: identity.name || '',
        node,
        nodeId,
        spaceId,
        spaceName: spaceNames.get(spaceId) || `space ${spaceId}`,
        variant,
        repo,
        runnerType,
        runnerPresent: Boolean(d.status?.runner),
        existingStatus: uiExistingStatus,
        canDelete: systemDeployment
            ? nodeMissing
            : uiExistingStatus === STATUS_STOPPED || (nodeMissing && uiExistingStatus === 0),
        nodeMissing,
        existingVersion: runner.runningVersion || '',
        numberOfRestarts: runner.numberOfRestarts || 0,
        crashReason: Number(runner.crashReason || 0),
        lastRestartAt: runner.lastRestartAt,
        deployedBy: Number(meta.updatedActor || 0),
        deployedAt: new Date(Number(meta.updatedTime || 0)),
        createdAt: new Date(Number(meta.createdTime || 0)),
        hasNetworking: Boolean(spec.networking),
        deployedVersion: workload.version || '',
        desiredRunning: desiredRunning(d.config),
        preparer: prep,
        prepareVersion: deploymentWorkload(d.pinnedConfig)?.version || workload.version || '',
        currentVersion: Number(meta.specVersion || 0),
        version: Number(meta.version || 0),
        seq: deploymentSeq(d.config),
        targetState: d.instance?.state || 0,
        instances,
    };
};

// The meta of a deleted record is the delete's, so deployedAt and deployedBy
// read as the time and the author of the delete.
const deletedRowView = (item, spaces, machines) => ({
    ...deploymentRowView(
        item,
        new Map((spaces || []).map(space => [space.id, space.name])),
        machines,
        new Map((machines || []).filter(machine => Number(machine.id || 0)).map(machine => [Number(machine.id), machine]))),
    deleted: true,
    canDelete: false,
});

const findRawConfig = (id) => {
    const all = deploymentsS.rawVal;
    if (!Array.isArray(all)) return null;
    for (const d of all) {
        if (deploymentIdOf(d.config) === Number(id)) return d.config;
    }
    return null;
};

const shortVersion = (v) => (v.length > 7 && /^[0-9a-f]+$/i.test(v) ? v.slice(0, 7) : v);

const dnsLabel = (s) => {
    const cleaned = String(s || '').trim().toLowerCase().replaceAll('_', '-')
        .replace(/[^a-z0-9-]/g, '').replace(/-+/g, '-').replace(/^-+|-+$/g, '');
    return cleaned || 'deployment';
};
const deploymentDnsName = (name, spaceId) => `${dnsLabel(name)}.space-${spaceId}.internal`;

const STATUS_ORDER = ['Running', 'Starting', 'Preparing', 'Stopped', 'Crashed', 'Prepare failed', 'Unknown', 'No Deployment', 'No existing deployment'];
const STATUS_TONE = {
    'Running': 'ok',
    'Starting': 'warn',
    'Preparing': 'busy',
    'Stopped': 'off',
    'Crashed': 'err',
    'Prepare failed': 'err',
    'Unknown': 'off',
    'No Deployment': 'none',
    'No existing deployment': 'absent',
};
const existingStatusNames = {0: 'Unknown', 1: 'No Deployment', 2: 'Running', 3: 'Stopped', 4: 'Starting', 5: 'Crashed'};
const preRunnerNames = {progress: 'Preparing', ready: 'Starting', failed: 'Prepare failed'};

const instanceStatusView = (member, instance) => {
    const hasExisting = instance.existingStatus !== STATUS_NO_DEPLOYMENT;
    const preRunner = !instance.runnerPresent ? preparerPhase(instance.preparer) : null;
    const nodeMissing = instance.nodeMissing ?? member.nodeMissing;
    let label;
    if (preRunner) label = preRunnerNames[preRunner.tone];
    else if (!hasExisting) label = 'No existing deployment';
    else if (nodeMissing && instance.existingStatus === 0) label = 'Unknown';
    else label = existingStatusNames[instance.existingStatus] || 'Unknown';
    const note = label === 'Crashed' ? crashReasonText(instance.crashReason) : '';
    return {
        label,
        note,
        tone: `dep-st-${STATUS_TONE[label] || STATUS_TONE.Unknown}`,
        hasRunOutput: hasExisting && instance.runnerPresent,
        runOutputTitle: note ? `${note} Click to view the run output.` : "View run output",
    };
};

const subInstances = (row) => row.isSystemGroup
    ? row.members.flatMap((member) => {
        const instances = member.instances?.length > 0 ? member.instances : [member];
        return instances.map((instance, index) => ({
            member,
            instance,
            node: member.node,
            isPrimaryNode: Boolean(member.isPrimaryNode),
            testSuffix: `${row.name}-${member.node}${instances.length > 1 ? `-${instance.instanceId || index + 1}` : ''}`,
        }));
    })
    : (row.instances?.length > 0 ? row.instances : [row]).map((instance, index) => ({
        member: row,
        instance,
        node: instance.node || row.node,
        isPrimaryNode: false,
        testSuffix: `${row.name}-${instance.instanceId || index + 1}`,
    }));

const groupSubs = (subs, keyFn) => {
    const out = [];
    const index = new Map();
    for (const sub of subs) {
        const key = keyFn(sub);
        if (!index.has(key)) {
            index.set(key, out.length);
            out.push({key, count: 0, first: sub});
        }
        out[index.get(key)].count++;
    }
    return out;
};

const versionHref = (member, instance) => {
    const version = instance.existingVersion || '';
    if (!version) return '';
    const variant = instance.variant || member.variant;
    const repo = instance.repo || member.repo;
    if (variant === 'nixImageBuild' && repo) return `https://${repo}/commit/${version}`;
    if (variant === 'githubRelease' && repo) return `https://${repo}/releases/tag/${version}`;
    return '';
};

const versionNode = (member, instance, text, extraClass = '') => {
    const version = instance.existingVersion || '';
    if (!version) return span({class: `text-gray-500 ${extraClass}`}, 'none');
    const desired = instance.deployedVersion || member.deployedVersion || '';
    const mismatched = Boolean(desired) && version !== desired;
    const color = mismatched ? 'dep-ver-drift' : 'dep-ver';
    const title = mismatched ? `Instance ${version}; desired ${desired}` : version;
    const href = versionHref(member, instance);
    const cls = `font-mono ${color} truncate min-w-0 ${extraClass}`;
    if (href) {
        return a({
            class: `${cls} dep-ver`,
            href,
            target: "_blank",
            rel: "noopener noreferrer",
            title,
            onclick: (e) => e.stopPropagation(),
        }, text);
    }
    return span({class: cls, title}, text);
};

const preparePhaseView = (instance) => preparerPhase(instance.preparer);

const spaceLabelOf = (space) => space?.name || `space ${space?.id ?? 0}`;

const UI_CHAR_PX = 6.7;
const MONO_CHAR_PX = 6.4;
const SEP_PX = 12;
const DOT_PX = 10;
const CELL_PAD_PX = 22;

const COLUMN_DEFS = [
    {key: "deployment", label: "Deployment", width: 160, min: 100},
    {key: "nodes", label: "Nodes", width: 120, min: 70},
    {key: "status", label: "Status", width: 200, min: 90},
    {key: "version", label: "Version", width: 192, min: 90},
    {key: "prepare", label: "Prepare", width: 176, min: 90},
    {key: "restarts", label: "Restarts", width: 128, min: 60},
    {key: "deployedBy", label: "Deployed by", width: 96, min: 60},
    {key: "deployedAt", label: "Deployed at", width: 152, min: 90},
    {key: "edit", label: "", width: 42, min: 42},
];

const INSPECTOR_MIN = 340;
const INSPECTOR_MAX = 760;

const miniTh = (text, extra = "") => th({class: `dep-mini-th ${extra}`}, text);
const miniTd = (attrs, ...children) => td({...attrs, class: `dep-mini-td ${attrs.class || ''}`}, ...children);

// The page owns no deployment editor: hooks.onUpdate(row, rawConfig) opens
// the editor for ordinary deployment rows (system group rows keep their own
// overlay), and hooks.onCreate(opts) opens a create editor for every create
// path: Add deployment, Fork, and forking a deleted deployment.
// opts carries sourceDeploymentRow, sourceDeployment, and retainIdentity.
// hooks.onOpenMetrics({deploymentId, name, spaceId, deleted}) opens the Metrics
// page on a deleted deployment; onOpenLogs(id, {deleted}) does so for Logs.
// hooks.onMoved(oldId, newId) tells the page that a move to another space
// replaced one deployment with its clone.
export function statusPage(onOpenLogs = () => {}, hooks = {}) {
    if (typeof hooks.onUpdate !== 'function' || typeof hooks.onCreate !== 'function') {
        throw new Error('statusPage requires onUpdate and onCreate hooks');
    }
    const overlayNode = van.state('');
    const search = van.state('');
    const selectedRowId = van.state(null);
    const inspectorTab = van.state('details');
    const historyMemberId = van.state(0);
    const hiddenSpaces = van.state(loadHiddenSpaces());
    const hiddenStates = van.state(loadHiddenStates());
    const collapsedSpaces = van.state(new Set());
    const openMenu = van.state(null);
    const inspectorWidth = van.state(loadInspectorWidth());
    const colWidths = van.state(Object.fromEntries(COLUMN_DEFS.map((c) => [c.key, c.width])));

    const deletedOpen = van.state(null);

    let historyCache = {key: '', node: null};

    const select = (rowId) => {
        if (selectedRowId.val !== rowId || deletedOpen.val) {
            inspectorTab.val = 'details';
            historyMemberId.val = 0;
            historyCache = {key: '', node: null};
        }
        deletedOpen.val = null;
        selectedRowId.val = rowId;
    };

    const closeInspector = () => {
        selectedRowId.val = null;
        deletedOpen.val = null;
    };

    const openDeleted = (record) => {
        const deploymentId = deploymentIdOf(record);
        const historyS = van.state(null);
        let pending = null;
        const load = () => {
            pending ||= capi.postV1DeploymentsHistory({deploymentId});
            return pending;
        };
        load().then((history) => { historyS.val = history; }).catch(() => {});
        inspectorTab.val = 'details';
        historyMemberId.val = 0;
        historyCache = {key: '', node: null};
        selectedRowId.val = null;
        deletedOpen.val = {record, historyS, load};
    };

    const closeOverlay = () => { overlayNode.val = ''; };
    const openCreate = (opts = {}) => hooks.onCreate(opts);

    const deletedRecordOf = (deploymentRow) => deploymentRow.deleted ? deletedOpen.rawVal?.record || null : null;

    const onShowRunOutput = (deploymentRow) => {
        const deleted = deletedRecordOf(deploymentRow);
        return deleted ? onOpenLogs(deploymentRow.id, {deleted}) : onOpenLogs(deploymentRow.id);
    };
    const onShowMetrics = (deploymentRow) => hooks.onOpenMetrics?.({
        deploymentId: deploymentRow.id,
        name: deploymentRow.name,
        spaceId: deploymentRow.spaceId,
        deleted: deletedRecordOf(deploymentRow),
    });
    const onShowPrepareOutput = (deploymentRow) => {
        overlayNode.val = prepareOutputOverlay(deploymentRow.id, formatDeploymentLabel(deploymentRow), closeOverlay);
    };

    const onShowRunReport = (member, instance) => {
        const runCount = (instance.numberOfRestarts || 0) + 1;
        const inProgress = instance.existingStatus === STATUS_RUNNING || instance.existingStatus === STATUS_STARTING;
        const run = inProgress && runCount > 1 ? runCount - 1 : runCount;
        const open = member.deleted ? deletedOpen.rawVal : null;
        overlayNode.val = runReportOverlay({
            deploymentId: member.id,
            version: instance.deploymentSpecVersion || member.currentVersion || 0,
            preselect: instance.instanceId ? {instanceId: instance.instanceId, run} : null,
            ...(open ? {
                name: member.name,
                instanceStates: deletedDeploymentItem(open.record, open.historyS.rawVal).allInstances,
            } : {}),
        }, closeOverlay);
    };

    const onUpdate = (deploymentRow) => {
        if (deploymentRow.isSystemGroup) {
            overlayNode.val = openDeployGroupUpdateOverlay(deploymentRow, closeOverlay);
            return;
        }
        hooks.onUpdate(deploymentRow, findRawConfig(deploymentRow.id));
    };

    // The deleted deployment released its identity tuple, so its fork keeps
    // the name, space, and node prefilled. If a new deployment has since
    // claimed the tuple, create rejects it and the form reports the conflict.
    const forkDeleted = (record) => openCreate({sourceDeployment: record, retainIdentity: true});

    const onFork = (deploymentRow) => {
        const deleted = deletedRecordOf(deploymentRow);
        if (deleted) {
            forkDeleted(deleted);
            return;
        }
        const rawConfig = findRawConfig(deploymentRow.id);
        if (!rawConfig) return;
        openCreate({
            sourceDeploymentRow: deploymentRow,
            sourceDeployment: rawConfig,
        });
    };

    const onViewConfig = (deploymentRow) => {
        overlayNode.val = deploymentOverlay(deploymentRow, closeOverlay, deletedRecordOf(deploymentRow));
    };

    const onResetNixStore = (deploymentRow) => {
        overlayNode.val = resetNixStoreOverlay(deploymentRow, closeOverlay);
    };
    const onDelete = (deploymentRow) => {
        if (!deploymentRow.canDelete && deploymentRow.existingStatus !== STATUS_STOPPED) return;
        overlayNode.val = deleteDeploymentOverlay(deploymentRow, closeOverlay);
    };
    // The editor of a moved deployment reopens on the clone once the stream
    // has delivered it. The open runs after the derive, so the editor's own
    // reads are not taken as its dependencies.
    const movedEditorId = van.state(0);
    van.derive(() => {
        const id = movedEditorId.val;
        if (!id) return;
        const item = (deploymentsS.val || []).find((d) => deploymentIdOf(d.config) === id && !deploymentDeleted(d.config));
        if (!item) return;
        setTimeout(() => {
            if (movedEditorId.rawVal !== id) return;
            movedEditorId.val = 0;
            const [row] = mapDeploymentsToView([item], spacesS.rawVal, machinesS.rawVal);
            if (row) hooks.onUpdate(row, item.config, {activate: false});
        }, 0);
    });

    // The clone is stopped and in another space, so the filters that would
    // hide its row are opened before the inspector follows it.
    const showMoved = (newId, spaceId) => {
        if (hiddenSpaces.val.has(Number(spaceId))) {
            const next = new Set(hiddenSpaces.val);
            next.delete(Number(spaceId));
            hiddenSpaces.val = next;
            saveHiddenSpaces(next);
        }
        if (hiddenStates.val.has('stopped')) {
            const next = new Set(hiddenStates.val);
            next.delete('stopped');
            setHiddenStates(next);
        }
        select(newId);
    };
    const onMove = (deploymentRow) => {
        if (deploymentRow.isSystemGroup || deploymentRow.spaceId === OPENDEPLOY_SPACE_ID) return;
        overlayNode.val = spaceMoveOverlay({
            kind: "deployment",
            id: deploymentRow.id,
            name: deploymentRow.name,
            spaceId: deploymentRow.spaceId,
            expectedSeq: Number(deploymentRow.seq || 0),
            onMoved: (newId, destination) => {
                const hadEditor = hooks.onMoved?.(deploymentRow.id, newId);
                if (!newId) {
                    closeInspector();
                    return;
                }
                showMoved(newId, destination.spaceId);
                if (hadEditor) movedEditorId.val = newId;
            },
            onClose: closeOverlay,
        });
    };
    const onRestart = (deploymentRow) => {
        if (!deploymentRow.desiredRunning || deploymentRow.isSystemGroup) return;
        overlayNode.val = restartDeploymentOverlay({
            deploymentRow,
            rawConfig: findRawConfig(deploymentRow.id),
            restart: () => capi.postV1DeploymentsUpdate(restartDeploymentPayload(deploymentRow)),
            close: closeOverlay,
        });
    };

    const onRevertHistoryTargetVersion = (deploymentId, historyConfig) => {
        overlayNode.val = revertDeploymentTargetVersionOverlay(
            deploymentId,
            historyConfig,
            () => findRawConfig(deploymentId),
            closeOverlay,
        );
    };

    const openCreateOverlay = () => openCreate();

    const openExportOverlay = () => {
        overlayNode.val = exportConfigOverlay(closeOverlay);
    };

    const openDeletedDeploymentsOverlay = () => {
        overlayNode.val = deletedDeploymentsOverlay({
            onOpen: (record) => {
                closeOverlay();
                openDeleted(record);
            },
            onFork: (record) => {
                closeOverlay();
                forkDeleted(record);
            },
            onClose: closeOverlay,
        });
    };

    const rowSearchValues = (row) => [
        row.name,
        row.node,
        row.spaceName,
        row.repo,
        row.runnerType,
        row.existingVersion,
        row.deployedVersion,
        ...(row.instances || []).map(instance => instance.existingVersion),
    ];

    const filterDeployments = (rows) => {
        const query = search.val.trim().toLowerCase();
        if (!query) return rows;
        return rows.filter(row => {
            const values = row.isSystemGroup
                ? [row.name, row.spaceName, ...row.members.flatMap(rowSearchValues)]
                : rowSearchValues(row);
            return values.some(value => String(value || '').toLowerCase().includes(query));
        });
    };

    const deploymentViewS = van.derive(() => {
        const allRows = mapDeploymentsToView(deploymentsS.val, spacesS.val, machinesS.val);
        const spaceRows = allRows.filter(row => !hiddenSpaces.val.has(Number(row.spaceId)));
        const visibleRows = spaceRows.filter(row => !hiddenStates.val.has(rowRunState(row)));
        const {rest, groups} = makeSystemGroups(visibleRows, machinesS.val);
        const filtered = filterDeployments([...rest, ...groups]);

        if (deploymentsStreamS.val.status !== 'connected' && allRows.length === 0) {
            return {message: deploymentsStreamS.val.sentence, rows: []};
        }
        if (allRows.length === 0) {
            return {message: 'No deployments configured. Create a deployment config first.', rows: []};
        }
        if (spaceRows.length === 0) {
            return {message: 'No deployments in the selected spaces. Adjust the spaces filter to display them.', rows: []};
        }
        if (visibleRows.length === 0) {
            return {message: 'No deployments in the selected states. Adjust the state filter to display them.', rows: []};
        }
        if (filtered.length === 0) {
            return {message: 'No deployments match your search.', rows: []};
        }

        const groupRank = (row) => row.isSystemGroup ? (row.name === 'opendeploy' ? 2 : 1) : 0;
        const rows = [...filtered].sort((a, b) => (a.spaceId === 0) - (b.spaceId === 0)
            || (a.spaceId - b.spaceId)
            || (groupRank(a) - groupRank(b))
            || (a.name || '').localeCompare(b.name || '')
            || (a.node || '').localeCompare(b.node || '')
            || (a.id - b.id));
        return {message: '', rows};
    });

    const orderedSpaces = () => [...(spacesS.val || [])]
        .sort((a, b) => ((a.id === 0) - (b.id === 0)) || (a.id - b.id));

    const visibleSpaces = () => orderedSpaces().filter((s) => !hiddenSpaces.val.has(Number(s.id)));

    const visibleStates = () => RUN_STATES.filter((s) => !hiddenStates.val.has(s.key));
    const statesDirty = () => hiddenStates.val.size !== DEFAULT_HIDDEN_STATES.size
        || [...hiddenStates.val].some((key) => !DEFAULT_HIDDEN_STATES.has(key));
    const stateDot = (state) => span({class: `inline-block w-[7px] h-[7px] rounded-full flex-none ${state.dot}`});

    const toggleCollapsed = (spaceId) => {
        const next = new Set(collapsedSpaces.val);
        next.has(spaceId) ? next.delete(spaceId) : next.add(spaceId);
        collapsedSpaces.val = next;
    };

    const usablePx = (key) => (colWidths.rawVal[key] ?? 0) - CELL_PAD_PX;

    const oneLineFits = (labels, charPx, perGroupPx, usable) =>
        labels.reduce((w, l) => w + l.length * charPx + perGroupPx, 0)
            + (labels.length - 1) * SEP_PX <= usable;

    const countLabel = (group, total) => (total > 1 ? `${group.count} ${group.key}` : group.key);

    const oneLineCell = (parts, title) => div(
        {class: "flex items-center gap-1 overflow-hidden whitespace-nowrap", title},
        ...parts.flatMap((part, i) => [i > 0 ? span({class: "text-gray-600"}, "·") : "", ...part]));

    const stackedCell = (lines) => div({class: "flex flex-col gap-px py-px"}, ...lines);

    const statusCell = (row) => {
        const subs = subInstances(row);
        const total = subs.length;
        const groups = groupSubs(subs, (s) => instanceStatusView(s.member, s.instance).label)
            .sort((a, b) => STATUS_ORDER.indexOf(a.key) - STATUS_ORDER.indexOf(b.key));
        const labels = groups.map((g) => countLabel(g, total));
        const groupSpan = (g, i, stacked) => {
            const view = instanceStatusView(g.first.member, g.first.instance);
            const attrs = {
                class: `flex items-center ${stacked ? 'gap-1.5' : 'gap-1'} min-w-0 ${view.tone}` +
                    (view.hasRunOutput ? ' cursor-pointer hover:brightness-125' : ''),
            };
            if (!row.isSystemGroup && total === 1) attrs["data-testid"] = `deployment-runner-status-${row.name}`;
            if (view.hasRunOutput) {
                attrs.title = view.runOutputTitle;
                attrs.onclick = (e) => { e.stopPropagation(); onShowRunOutput(g.first.member); };
            } else if (view.note) {
                attrs.title = view.note;
            }
            return span(attrs,
                span({class: "dep-dot"}),
                span({class: "truncate"}, labels[i]));
        };
        if (oneLineFits(labels, UI_CHAR_PX, DOT_PX, usablePx("status"))) {
            return oneLineCell(groups.map((g, i) => [groupSpan(g, i, false)]), labels.join(" · "));
        }
        return stackedCell(groups.map((g, i) => groupSpan(g, i, true)));
    };

    const versionCell = (row) => {
        const subs = subInstances(row);
        const total = subs.length;
        const groups = groupSubs(subs, (s) => s.instance.existingVersion || '');
        const labels = groups.map((g) => {
            const short = g.key ? shortVersion(g.key) : 'none';
            return total > 1 ? `${short} ×${g.count}` : short;
        });
        const line = (g, i) => versionNode(g.first.member, g.first.instance, labels[i]);
        if (oneLineFits(labels, MONO_CHAR_PX, 0, usablePx("version"))) {
            return oneLineCell(groups.map((g, i) => [line(g, i)]), labels.join(" · "));
        }
        return stackedCell(groups.map(line));
    };

    const prepareCell = (row) => {
        const subs = subInstances(row);
        const total = subs.length;
        const groups = groupSubs(subs, (s) => preparePhaseView(s.instance)?.label || '-');
        const labels = groups.map((g) => countLabel(g, total));
        const line = (g, i) => {
            const phase = preparePhaseView(g.first.instance);
            const testID = !row.isSystemGroup && i === 0 ? `deployment-prepare-status-${row.name}` : undefined;
            if (!phase) {
                return span({class: "text-gray-500", ...(testID ? {"data-testid": testID} : {})}, '-');
            }
            const version = g.first.instance.prepareVersion || '';
            return button({
                type: "button",
                class: `dep-prep dep-prep-${phase.tone} hover:brightness-125 cursor-pointer p-0 truncate text-left min-w-0`,
                title: `${version ? shortVersion(version) + ' ' : ''}${phase.label} — view prepare output`,
                ...(testID ? {"data-testid": testID} : {}),
                onclick: (e) => { e.stopPropagation(); onShowPrepareOutput(g.first.member); },
            }, labels[i]);
        };
        if (oneLineFits(labels, UI_CHAR_PX, 0, usablePx("prepare"))) {
            return oneLineCell(groups.map((g, i) => [line(g, i)]), labels.join(" · "));
        }
        return stackedCell(groups.map(line));
    };

    const nodesCell = (row) => {
        const nodes = [...new Set(subInstances(row).map((s) => s.node).filter(Boolean))];
        if (nodes.length === 0) return span({class: "text-gray-500"}, '-');
        return nodes.length === 1
            ? span({class: "dep-nodes"}, nodes[0])
            : span({class: "dep-nodes", title: nodes.join(", ")}, `${nodes.length} nodes`);
    };

    const restartsCell = (row) => {
        const subs = subInstances(row);
        const total = subs.reduce((n, s) => n + (s.instance.numberOfRestarts || 0), 0);
        const last = subs
            .map((s) => s.instance.lastRestartAt)
            .filter((t) => t instanceof Date && t.getTime() > 0)
            .sort((a, b) => b - a)[0];
        return div({class: "flex items-baseline gap-1.5 overflow-hidden whitespace-nowrap"},
            total > 0
                ? button({
                    type: "button",
                    class: "dep-hot cursor-pointer p-0",
                    title: "View run report",
                    "data-testid": `deployment-restarts-open-${row.name}`,
                    onclick: (e) => {
                        e.stopPropagation();
                        const target = subs
                            .filter((s) => (s.instance.numberOfRestarts || 0) > 0)
                            .sort((a, b) => (b.instance.lastRestartAt?.getTime?.() || 0) - (a.instance.lastRestartAt?.getTime?.() || 0))[0];
                        if (target) onShowRunReport(target.member, target.instance);
                    },
                }, String(total))
                : span({class: "text-gray-500"}, String(total)),
            last ? span({class: "truncate text-[11px] text-gray-500"}, formatDateTime(last, "")) : "");
    };

    const latestAudit = (row) => {
        if (!row.isSystemGroup) return {by: row.deployedBy, at: row.deployedAt};
        const newest = [...row.members].sort((a, b) =>
            (b.deployedAt instanceof Date ? b.deployedAt.getTime() : 0) - (a.deployedAt instanceof Date ? a.deployedAt.getTime() : 0))[0];
        return {by: newest?.deployedBy || 0, at: newest?.deployedAt};
    };

    const deploymentRow = (row) => {
        const audit = latestAudit(row);
        return tr(
            {
                class: () => `dep-row ${selectedRowId.val === row.id ? "dep-row-selected" : ""}`,
                onclick: () => select(row.id),
                "data-testid": `deployment-row-${row.name}`,
                "data-deployment-id": String(row.id),
                "data-space-id": String(row.spaceId),
            },
            td({class: `dep-td whitespace-nowrap`},
                span({class: "dep-name"}, row.name || `#${row.id}`)),
            td({class: `dep-td whitespace-nowrap`}, nodesCell(row)),
            td({class: "dep-td"}, statusCell(row)),
            td({class: "dep-td"}, versionCell(row)),
            td({class: "dep-td"}, prepareCell(row)),
            td({class: "dep-td", "data-testid": `deployment-restarts-${row.name}`}, restartsCell(row)),
            td({class: `dep-td whitespace-nowrap text-gray-400`}, () => resolveUserDisplayName(audit.by) || 'unknown'),
            td({class: `dep-td whitespace-nowrap text-gray-500`, title: formatDateTime(audit.at, "")},
                formatDateTime(audit.at, "-")),
            td({class: `dep-td px-1 text-right whitespace-nowrap`},
                button({
                    type: "button",
                    title: `Update ${row.name}`,
                    "aria-label": "Update",
                    class: () => "inline-flex h-6 w-6 items-center justify-center rounded text-gray-500 hover:text-gray-100 " +
                        "hover:bg-white/10 transition-opacity cursor-pointer " +
                        (selectedRowId.val === row.id ? "opacity-100" : "opacity-40 hover:opacity-100"),
                    onclick: (e) => {
                        e.stopPropagation();
                        onUpdate(row);
                    },
                }, editIcon({class: "w-3.5 h-3.5"}))),
        );
    };

    const spaceBandRow = (space, count, collapsed) => tr(
        {class: "dep-band band-bg", onclick: () => toggleCollapsed(space.id)},
        td({colSpan: COLUMN_DEFS.length},
            div({class: "band-label"},
                button({
                    type: "button",
                    "aria-label": collapsed ? `Expand ${spaceLabelOf(space)}` : `Collapse ${spaceLabelOf(space)}`,
                    class: "flex h-4 w-4 flex-none items-center justify-center rounded-sm text-gray-500 hover:text-gray-100 hover:bg-white/10 cursor-pointer",
                    onclick: (e) => { e.stopPropagation(); toggleCollapsed(space.id); },
                }, caretRightIcon({class: `w-[11px] h-[11px] transition-transform ${collapsed ? "" : "rotate-90"}`})),
                spaceDot(space.id),
                span({class: "band-title"}, spaceLabelOf(space)),
                span({class: "band-count"}, String(count)),
                span({class: "band-rule"}))),
    );

    const fitColumns = (avail, keepKey = null) => {
        if (avail < 200) return;
        const widths = {...colWidths.rawVal};
        const total = () => COLUMN_DEFS.reduce((sum, c) => sum + widths[c.key], 0);
        let growable = COLUMN_DEFS.filter((c) => c.key !== "edit" && c.key !== keepKey);
        for (let pass = 0; pass < 3; pass++) {
            const free = avail - total();
            if (!growable.length || Math.abs(free) < 1) break;
            const share = free / growable.length;
            for (const c of growable) widths[c.key] = Math.max(c.min, Math.round(widths[c.key] + share));
            if (free < 0) growable = growable.filter((c) => widths[c.key] > c.min);
        }
        const rem = avail - total();
        const catchAll = growable[0];
        if (catchAll && rem !== 0) widths[catchAll.key] = Math.max(catchAll.min, widths[catchAll.key] + rem);
        if (COLUMN_DEFS.some((c) => widths[c.key] !== colWidths.rawVal[c.key])) colWidths.val = widths;
    };

    const startColResize = (event, colKey, min) => {
        event.preventDefault();
        event.stopPropagation();
        const tableEl = event.target.closest("table");
        const colEl = tableEl?.querySelector(`col[data-col="${colKey}"]`);
        const startX = event.clientX;
        const startW = colWidths.rawVal[colKey];
        const startTotal = COLUMN_DEFS.reduce((sum, c) => sum + colWidths.rawVal[c.key], 0);
        let width = startW;
        const move = (ev) => {
            width = Math.max(min, startW + (ev.clientX - startX));
            if (colEl) colEl.style.width = `${width}px`;
            if (tableEl) tableEl.style.width = `${startTotal + (width - startW)}px`;
        };
        const up = () => {
            document.removeEventListener("mousemove", move);
            document.removeEventListener("mouseup", up);
            document.body.classList.remove("resizing");
            colWidths.val = {...colWidths.rawVal, [colKey]: width};
            fitColumns(tableScroll.clientWidth, colKey);
        };
        document.addEventListener("mousemove", move);
        document.addEventListener("mouseup", up);
        document.body.classList.add("resizing");
    };

    const nudgeColWidth = (event, colKey, min) => {
        if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
        event.preventDefault();
        const step = event.shiftKey ? 48 : 16;
        const current = colWidths.rawVal[colKey];
        colWidths.val = {...colWidths.rawVal, [colKey]: Math.max(min, current + (event.key === "ArrowRight" ? step : -step))};
        fitColumns(tableScroll.clientWidth, colKey);
    };

    const headerCell = (c, isLast) => {
        const grip = isLast ? "" : span({
            class: "colgrip",
            tabindex: "0",
            role: "separator",
            "aria-orientation": "vertical",
            "aria-label": `Resize ${c.label || "actions"} column`,
            onclick: (e) => e.stopPropagation(),
            onmousedown: (e) => startColResize(e, c.key, c.min),
            onkeydown: (e) => nudgeColWidth(e, c.key, c.min),
        });
        return th({class: "dep-th col-head"}, c.label, grip);
    };

    const deploymentTable = () => {
        const view = deploymentViewS.val;
        if (view.message) {
            return div({class: "p-6 text-sm text-gray-400"}, view.message);
        }
        const bySpace = new Map();
        for (const row of view.rows) {
            if (!bySpace.has(row.spaceId)) bySpace.set(row.spaceId, []);
            bySpace.get(row.spaceId).push(row);
        }
        const rows = visibleSpaces().flatMap((space) => {
            const members = bySpace.get(space.id) || [];
            if (!members.length) return [];
            const collapsed = collapsedSpaces.val.has(space.id);
            return [
                spaceBandRow(space, members.length, collapsed),
                ...(collapsed ? [] : members.map(deploymentRow)),
            ];
        });
        const widths = colWidths.val;
        const totalWidth = COLUMN_DEFS.reduce((sum, c) => sum + widths[c.key], 0);
        return table(
            {class: "table-fixed border-separate border-spacing-0 text-sm", style: `width:${totalWidth}px`},
            colgroup(...COLUMN_DEFS.map((c) => col({"data-col": c.key, style: `width:${widths[c.key]}px`}))),
            thead(tr(...COLUMN_DEFS.map((c, i) => headerCell(c, i === COLUMN_DEFS.length - 1)))),
            tbody(...rows),
        );
    };

    const filterButton = ({menu, label, ariaLabel, testid}) => button({
        type: "button",
        ...(testid ? {"data-testid": testid} : {}),
        "aria-haspopup": "true",
        "aria-expanded": () => String(openMenu.val === menu),
        "aria-label": ariaLabel,
        class: "dep-filter",
        onclick: (e) => {
            e.stopPropagation();
            openMenu.val = openMenu.val === menu ? null : menu;
        },
    }, () => span({class: "inline-flex items-center gap-1.5"}, ...label()));

    const menuShell = (...children) => div({
        class: "menu dep-menu",
        onclick: (e) => e.stopPropagation(),
    }, ...children);

    const menuRow = (attrs, onclick, ...children) => button({
        type: "button",
        ...attrs,
        class: "menu-item",
        onclick,
    }, ...children);

    const menuCheck = (on) => checkIcon({class: `w-3.5 h-3.5 flex-none text-brand ${on ? "" : "invisible"}`});

    const spaceFilter = spacesFilter({
        hiddenS: hiddenSpaces,
        spaces: orderedSpaces,
        defaultHidden: new Set([OPENDEPLOY_SPACE_ID]),
        onChange: saveHiddenSpaces,
        buttonClass: "dep-filter",
        testid: "deployments-space-filter",
    });

    const setHiddenStates = (next) => {
        hiddenStates.val = next;
        saveHiddenStates(next);
    };

    const statesMenu = () => menuShell(
        ...RUN_STATES.map((state) => menuRow(
            {
                "data-testid": `state-filter-row-${state.key}`,
                role: "menuitemcheckbox",
                "aria-checked": String(!hiddenStates.val.has(state.key)),
            },
            () => {
                const next = new Set(hiddenStates.val);
                next.has(state.key) ? next.delete(state.key) : next.add(state.key);
                setHiddenStates(next);
            },
            menuCheck(!hiddenStates.val.has(state.key)),
            stateDot(state),
            span(state.label),
        )),
        ...(statesDirty() ? [
            div({class: "my-1 border-t border-gray-700"}),
            menuRow({}, () => setHiddenStates(new Set(DEFAULT_HIDDEN_STATES)),
                closeIcon({class: "w-3.5 h-3.5 flex-none text-brand"}), "Reset to default"),
        ] : []),
    );

    const statesLabel = () => {
        const shown = visibleStates();
        if (shown.length === 0) return 'No states';
        return shown.map((s) => s.label).join(', ');
    };

    const toolbar = () => div(
        {class: "page-toolbar dep-page-toolbar gap-2 classic:py-2"},
        div({class: "relative"},
            searchIcon({class: "pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-gray-500"}),
            input({
                class: "text-input search-input search-input-iconed toolbar-input",
                type: "search",
                placeholder: "Search deployments",
                "aria-label": "Search deployments",
                value: search,
                oninput: (e) => { search.val = e.target.value; },
            })),
        spaceFilter,
        span({class: "relative inline-flex"},
            filterButton({
                menu: "states",
                testid: "state-filter",
                ariaLabel: "Filter states",
                label: () => [
                    span({class: "inline-flex items-center gap-1"}, ...visibleStates().map(stateDot)),
                    statesLabel(),
                    chevronDownIcon({class: "w-3 h-3"}),
                ],
            }),
            () => openMenu.val === "states" ? statesMenu() : ""),
        button({
            type: "button",
            "data-testid": "deleted-deployments-button",
            class: "toolbar-button",
            title: "Deleted deployments, with their history, logs and metrics",
            onclick: openDeletedDeploymentsOverlay,
        }, "Deleted deployments"),
        div({class: "flex-1"}),
        button({
            type: "button",
            class: "toolbar-button",
            onclick: openExportOverlay,
        }, "Export"),
        button({
            type: "button",
            "data-testid": "add-deployment-button",
            class: "toolbar-button dep-add",
            onclick: openCreateOverlay,
        }, plusIcon({class: "w-3.5 h-3.5"}), "Add deployment"),
    );

    const copyButton = (text, what) => {
        const done = van.state(false);
        return button({
            type: "button",
            title: `Copy ${what}`,
            "aria-label": `Copy ${what}`,
            class: "inline-flex h-5 w-5 flex-none items-center justify-center rounded text-gray-500 hover:text-gray-100 hover:bg-white/10 transition-colors cursor-pointer",
            onclick: async (e) => {
                e.stopPropagation();
                try { await navigator.clipboard.writeText(text); } catch {}
                done.val = true;
                setTimeout(() => { done.val = false; }, 1200);
            },
        }, () => done.val ? checkIcon({class: "w-3 h-3 text-green-400"}) : copyIcon({class: "w-3 h-3"}));
    };

    const factRow = (label, ...value) => tr(th({class: "dep-fact-th", scope: "row"}, label), td({class: "dep-fact-td"}, ...value));

    const factsTable = (row) => {
        const nodes = [...new Set(subInstances(row).map((s) => s.node).filter(Boolean))];
        const dns = deploymentDnsName(row.name, row.spaceId);
        return table({class: "w-full border-collapse"},
            tbody(
                factRow("Deployment", span({class: "font-mono text-gray-100"}, row.name)),
                factRow("Space", span({class: "inline-flex items-center gap-1.5 font-mono"},
                    spaceDot(row.spaceId), row.spaceName)),
                factRow("Nodes", span({class: "font-mono"}, nodes.join(", ") || '-')),
                ...(row.isSystemGroup ? [] : [
                    factRow("Created", formatDateTime(row.createdAt, "-")),
                    factRow(row.deleted ? "Deleted" : "Deployed", div({class: "flex items-center gap-1.5"},
                        span(formatDateTime(row.deployedAt, "-")),
                        span({class: "text-gray-600"}, "·"),
                        span(() => resolveUserDisplayName(row.deployedBy) || 'unknown'))),
                    factRow("Target", row.deployedVersion
                        ? span({class: "font-mono", title: row.deployedVersion}, shortVersion(row.deployedVersion))
                        : span({class: "text-gray-500"}, '-')),
                    ...(row.hasNetworking && !row.deleted ? [
                        factRow("DNS name", div({class: "flex items-center gap-1.5 min-w-0"},
                            span({class: "truncate font-mono"}, dns),
                            copyButton(dns, "DNS name"))),
                    ] : []),
                ]),
            ));
    };

    const instancesTable = (row) => {
        const subs = subInstances(row);
        return table(
            {class: "w-full table-fixed border-collapse text-xs"},
            colgroup(
                col({style: "width:2.6rem"}),
                col({style: "width:5.4rem"}),
                col({style: "width:5.2rem"}),
                col(),
                col({style: "width:6.6rem"}),
                col({style: "width:2.2rem"}),
            ),
            thead(tr(miniTh("Id"), miniTh("Node"), miniTh("Status"), miniTh("Version"), miniTh("Prepare"), miniTh("Rst", "text-right"))),
            tbody(...subs.map((sub) => {
                const view = instanceStatusView(sub.member, sub.instance);
                const phase = preparePhaseView(sub.instance);
                return tr(
                    {class: "dep-mini-row"},
                    miniTd({class: "font-mono text-gray-500"}, String(sub.instance.instanceId || '-')),
                    miniTd({class: "font-mono text-gray-300"},
                        span({class: "flex items-center gap-1.5 min-w-0"},
                            span({class: "truncate"}, sub.node || '-'),
                            sub.isPrimaryNode ? span({class: "text-[9px] uppercase tracking-wide text-gray-500"}, 'primary') : '')),
                    miniTd({},
                        span({
                            class: `flex items-center gap-1.5 ${view.tone}` +
                                (view.hasRunOutput ? ' cursor-pointer hover:brightness-125' : ''),
                            "data-testid": `deployment-runner-status-${sub.testSuffix}`,
                            ...(view.hasRunOutput ? {
                                title: view.runOutputTitle,
                                onclick: () => onShowRunOutput(sub.member),
                            } : view.note ? {title: view.note} : {}),
                        },
                            span({class: "dep-dot"}),
                            span({class: "truncate"}, view.label))),
                    miniTd({"data-testid": `deployment-version-${sub.testSuffix}`},
                        versionNode(sub.member, sub.instance, sub.instance.existingVersion ? shortVersion(sub.instance.existingVersion) : 'none')),
                    miniTd({},
                        phase && row.deleted
                            ? span({
                                class: `dep-prep dep-prep-${phase.tone} truncate`,
                                "data-testid": `deployment-prepare-status-${sub.testSuffix}`,
                            }, phase.label)
                            : phase
                            ? button({
                                type: "button",
                                class: `dep-prep dep-prep-${phase.tone} hover:brightness-125 cursor-pointer p-0 truncate text-left min-w-0`,
                                "data-testid": `deployment-prepare-status-${sub.testSuffix}`,
                                title: `${sub.instance.prepareVersion ? shortVersion(sub.instance.prepareVersion) + ' ' : ''}${phase.label} — view prepare output`,
                                onclick: () => onShowPrepareOutput(sub.member),
                            }, phase.label)
                            : span({class: "text-gray-500", "data-testid": `deployment-prepare-status-${sub.testSuffix}`}, '-')),
                    miniTd({class: "text-right tabular-nums"},
                        (sub.instance.numberOfRestarts || 0) > 0
                            ? button({
                                type: "button",
                                class: "dep-hot cursor-pointer p-0 tabular-nums",
                                title: "View run report",
                                "data-testid": `instance-rst-open-${sub.testSuffix}`,
                                onclick: () => onShowRunReport(sub.member, sub.instance),
                            }, String(sub.instance.numberOfRestarts))
                            : span({class: "text-gray-600"}, String(sub.instance.numberOfRestarts || 0))),
                );
            })),
        );
    };

    const crashNotes = (row) => {
        const notes = subInstances(row)
            .map((sub) => ({sub, note: instanceStatusView(sub.member, sub.instance).note}))
            .filter((entry) => entry.note);
        if (notes.length === 0) return '';
        return div({class: "flex flex-col gap-1 px-1 pt-2"},
            ...notes.map(({sub, note}) => p({class: "dep-st-err text-[11px] leading-snug", "data-testid": `deployment-crash-reason-${sub.testSuffix}`},
                span({class: "font-mono text-gray-500"}, `#${sub.instance.instanceId || '-'} `),
                note)));
    };

    const sectionLabel = (text, first = false) => p({class: `dep-section ${first ? "" : "dep-section-break"}`}, text);

    const inspectorActionButton = (text, onclick, cls = "", testid = "") => button({
        type: "button",
        class: `dep-btn text-xs px-2.5 py-1.5 whitespace-nowrap ${cls}`,
        ...(testid ? {"data-testid": testid} : {}),
        onclick,
    }, text);

    const deletedDetailsTab = (row, open) => [
        div({class: "app-scroll flex-1 min-h-0 overflow-y-auto"},
            sectionLabel("Overview", true),
            factsTable(row),
            sectionLabel(`Last instances · ${row.instances.length}`),
            div({class: "px-2 pb-2"},
                row.instances.length > 0
                    ? [instancesTable(row), crashNotes(row)]
                    : p({class: "px-1 py-1 text-xs text-gray-500", "data-testid": "deleted-deployment-no-instances"},
                        open.historyS.val ? "No instance ran." : "Loading..."))),
        div({class: "dep-hr flex flex-none flex-wrap gap-1.5 border-t px-3 py-2.5"},
            inspectorActionButton("Logs", () => onShowRunOutput(row), "dep-btn-primary", "deleted-deployment-logs"),
            ...(hooks.onOpenMetrics ? [inspectorActionButton("Metrics", () => onShowMetrics(row), "", "deleted-deployment-metrics")] : []),
            inspectorActionButton("View config", () => onViewConfig(row), "", "deleted-deployment-config"),
            inspectorActionButton("Fork", () => onFork(row), "", "deleted-deployment-fork")),
    ];

    const detailsTab = (row) => [
        div({class: "app-scroll flex-1 min-h-0 overflow-y-auto"},
            sectionLabel("Overview", true),
            factsTable(row),
            sectionLabel(`Instances · ${subInstances(row).length}`),
            div({class: "px-2 pb-2"}, instancesTable(row), crashNotes(row)),
            ...(row.isSystemGroup ? [] : [
                sectionLabel("Network policies"),
                div({class: "px-2 pb-2"}, deploymentNetworkPolicies(row.id, row.spaceId)),
            ])),
        div({class: "dep-hr flex flex-none flex-wrap gap-1.5 border-t px-3 py-2.5"},
            inspectorActionButton("Update", () => onUpdate(row), "dep-btn-primary"),
            ...(row.isSystemGroup ? [] : [
                ...(row.desiredRunning ? [inspectorActionButton("Restart", () => onRestart(row))] : []),
                inspectorActionButton("Fork", () => onFork(row)),
                inspectorActionButton("View config", () => onViewConfig(row)),
                inspectorActionButton("Prepare output", () => onShowPrepareOutput(row)),
                ...(row.variant === 'nixImageBuild' && row.repo ? [
                    inspectorActionButton("Reset build store", () => onResetNixStore(row)),
                ] : []),
                ...(row.spaceId === OPENDEPLOY_SPACE_ID ? [] : [
                    inspectorActionButton("Move", () => onMove(row), "", "deployment-move"),
                ]),
                ...(row.canDelete ? [
                    inspectorActionButton("Delete", () => onDelete(row), "dep-btn-delete"),
                ] : []),
            ])),
    ];

    const historyPanelFor = (deploymentId) => {
        const key = String(deploymentId);
        if (historyCache.key !== key) {
            historyCache = {key, node: deploymentHistoryPanel(deploymentId, onRevertHistoryTargetVersion)};
        }
        return historyCache.node;
    };

    const deletedHistoryTab = (row, open) => {
        const key = `deleted-${row.id}`;
        if (historyCache.key !== key) {
            historyCache = {key, node: deploymentHistoryPanel(row.id, () => {}, {readOnly: true, load: open.load})};
        }
        return [historyCache.node];
    };

    const historyTab = (row) => {
        if (!row.isSystemGroup) return [historyPanelFor(row.id)];
        const memberId = row.members.some((m) => m.id === historyMemberId.val)
            ? historyMemberId.val
            : row.members[0].id;
        return [
            div({class: "dep-hr flex flex-none flex-wrap items-center gap-1 border-b px-2 py-1.5"},
                ...row.members.map((member) => button({
                    type: "button",
                    class: `rounded px-2 py-0.5 text-[11px] cursor-pointer transition-colors ${member.id === memberId
                        ? "bg-gray-700 text-gray-100"
                        : "text-gray-500 hover:text-gray-200 hover:bg-gray-800"}`,
                    onclick: () => { historyMemberId.val = member.id; },
                }, member.node || `#${member.id}`))),
            historyPanelFor(memberId),
        ];
    };

    const inspectorTabButton = (key, text) => button({
        type: "button",
        class: () => "flex-1 border-b-2 px-3 py-2 text-xs font-medium transition-colors cursor-pointer " +
            (inspectorTab.val === key
                ? "border-brand text-gray-100"
                : "border-transparent text-gray-500 hover:text-gray-300"),
        onclick: () => { inspectorTab.val = key; },
    }, text);

    const startInspectorResize = (event) => {
        event.preventDefault();
        event.stopPropagation();
        const pane = event.target.parentElement;
        const startX = event.clientX;
        const startW = inspectorWidth.rawVal;
        let width = startW;
        const move = (ev) => {
            width = Math.min(INSPECTOR_MAX, Math.max(INSPECTOR_MIN, startW - (ev.clientX - startX)));
            if (pane) pane.style.width = `${width}px`;
        };
        const up = () => {
            document.removeEventListener("mousemove", move);
            document.removeEventListener("mouseup", up);
            document.body.classList.remove("resizing");
            inspectorWidth.val = width;
            saveInspectorWidth(width);
        };
        document.addEventListener("mousemove", move);
        document.addEventListener("mouseup", up);
        document.body.classList.add("resizing");
    };

    const inspector = () => {
        const open = deletedOpen.val;
        const row = open
            ? deletedRowView(deletedDeploymentItem(open.record, open.historyS.val), spacesS.val, machinesS.val)
            : deploymentViewS.val.rows.find((r) => r.id === selectedRowId.val);
        if (!row) return '';
        const tabContent = open
            ? (inspectorTab.val === "history" ? deletedHistoryTab(row, open) : deletedDetailsTab(row, open))
            : (inspectorTab.val === "history" ? historyTab(row) : detailsTab(row));
        return div(
            {
                class: "dep-inspector",
                style: `width:${inspectorWidth.rawVal}px`,
                "data-testid": open ? "deleted-deployment-inspector" : "deployment-inspector",
                "data-deployment-id": String(row.id),
                "data-space-id": String(row.spaceId),
            },
            button({
                type: "button",
                class: "vgrip",
                "aria-label": "Resize inspector",
                onmousedown: startInspectorResize,
            }),
            div({class: "dep-hr flex flex-none items-center gap-2 border-b py-2.5 pl-3 pr-2"},
                span({class: "min-w-0 truncate font-mono text-sm text-white slate:font-sans slate:font-semibold"}, row.name),
                span({class: "inline-flex items-center gap-1.5 font-mono text-[11px] text-gray-400"},
                    spaceDot(row.spaceId), row.spaceName),
                open ? deletedTag() : '',
                div({class: "flex-1"}),
                button({
                    type: "button",
                    title: "Close inspector",
                    "aria-label": "Close inspector",
                    class: "inline-flex h-6 w-6 flex-none items-center justify-center rounded text-gray-500 hover:text-gray-100 hover:bg-white/10 transition-colors cursor-pointer",
                    onclick: closeInspector,
                }, closeIcon({class: "w-3.5 h-3.5"}))),
            open
                ? p({class: "dep-hr flex-none border-b px-3 py-1.5 text-[11px] text-gray-400", "data-testid": "deleted-deployment-line"},
                    () => `This deployment was ${deletedLine(open.record)}. It cannot be changed or started.`)
                : '',
            div({class: "dep-hr flex flex-none border-b"},
                inspectorTabButton("details", "Details"),
                inspectorTabButton("history", "History")),
            div({class: "flex min-h-0 flex-1 flex-col"}, ...tabContent),
        );
    };

    const tableScroll = div({class: "app-scroll flex-1 min-h-0 overflow-auto"}, deploymentTable);

    const root = div(
        {class: "flex h-full min-h-0 flex-col bg-surface"},
        div({class: "flex min-h-0 flex-1"},
            div({class: "flex min-h-0 min-w-0 flex-1 flex-col"}, toolbar(), tableScroll),
            inspector),
        () => openMenu.val ? div({class: "fixed inset-0 z-20", onclick: () => { openMenu.val = null; }}) : "",
        () => overlayNode.val || '',
    );

    new ResizeObserver(() => fitColumns(tableScroll.clientWidth)).observe(tableScroll);

    return root;
}
