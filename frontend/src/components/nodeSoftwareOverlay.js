import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {moveNodeSoftware} from "../state/write.js";
import {machinesS} from "../state/deployments.js";
import {refreshIcon} from "../lib/icons.js";
import {nextSoftware, releaseHash, softwareProgress, upgradeOrder} from "../lib/nodeSoftware.js";
import {spinnerButton} from "./spinnerbutton.js";

const {button, div, input, label, option, p, select, span, table, thead, tbody, tr, th, td} = van.tags;

const POLL_INTERVAL_MS = 1000;
// An agent fetches a binary and restarts; a proxy builds and starts its
// image.
const CONVERGENCE_TIMEOUT_MS = 10 * 60 * 1000;

const sleep = (ms) => new Promise(resolve => setTimeout(resolve, ms));

// nodeSoftwareOverlay moves the software of the nodes to a release of
// OpenDeploy. The browser walks the nodes chosen one at a time, workers
// first and the primary last: it states the software of a node, waits until
// the node states it runs it, and stops at the first failure, so a broken
// release never reaches the nodes after it.
export function nodeSoftwareOverlay(onClose) {
    const nodes = upgradeOrder(machinesS.rawVal);
    const releases = van.state([]);
    const loading = van.state(false);
    const target = van.state('');
    const parts = {agent: van.state(true), net: van.state(true)};
    const chosen = new Map(nodes.map(node => [node.id, van.state(true)]));
    const phase = new Map(nodes.map(node => [node.id, van.state({state: 'idle', detail: ''})]));
    const versionError = van.state('');
    const updateError = van.state('');
    const running = van.state(false);
    const finished = van.state(false);
    const aborted = {val: false};

    const release = () => releases.val.find(r => r.version === target.val);

    const loadReleases = async () => {
        loading.val = true;
        versionError.val = '';
        try {
            const response = await capi.postV1Releases({});
            releases.val = response.releases || [];
            if (!releases.val.some(r => r.version === target.val)) target.val = releases.val[0]?.version || '';
        } catch (error) {
            releases.val = [];
            versionError.val = error?.message || 'Loading the releases failed.';
        } finally {
            loading.val = false;
        }
    };

    const live = (id) => (machinesS.rawVal || []).find(machine => machine.id === id);

    const waitFor = async (id, wanted) => {
        const deadline = Date.now() + CONVERGENCE_TIMEOUT_MS;
        while (Date.now() < deadline) {
            if (aborted.val) return {state: 'failed', detail: 'cancelled'};
            const machine = live(id);
            if (machine) {
                const progress = softwareProgress(machine, wanted);
                if (progress.state !== 'waiting') return progress;
            }
            await sleep(POLL_INTERVAL_MS);
        }
        return {state: 'failed', detail: 'the node did not state the release in time'};
    };

    const runUpgrade = async () => {
        if (running.val) return;
        const picked = release();
        const which = {agent: parts.agent.val, net: parts.net.val};
        updateError.val = '';
        running.val = true;
        try {
            for (const node of nodes) {
                if (aborted.val) break;
                const step = phase.get(node.id);
                if (!chosen.get(node.id).val) {
                    step.val = {state: 'skipped', detail: 'not chosen'};
                    continue;
                }
                const machine = live(node.id) || node;
                const wanted = {
                    agent: which.agent ? picked.version : machine.agentWanted,
                    net: which.net ? picked.version : machine.netWanted,
                };
                if (machine.agentWanted === wanted.agent && machine.netWanted === wanted.net
                    && softwareProgress(machine, wanted).state === 'done') {
                    step.val = {state: 'skipped', detail: 'runs this release'};
                    continue;
                }
                step.val = {state: 'updating', detail: ''};
                try {
                    await moveNodeSoftware(node.id, entity => nextSoftware(entity.software, entity.reported?.architecture, picked, which));
                } catch (error) {
                    step.val = {state: 'failed', detail: error?.message || 'the write failed'};
                    updateError.val = `Upgrade halted: the write of ${node.name} failed.`;
                    return;
                }
                step.val = {state: 'waiting', detail: ''};
                const result = await waitFor(node.id, wanted);
                if (result.state !== 'done') {
                    step.val = result;
                    updateError.val = `Upgrade halted: ${node.name} did not reach ${picked.version} (${result.detail}).`;
                    return;
                }
                step.val = {state: 'done', detail: ''};
            }
        } finally {
            running.val = false;
            finished.val = true;
        }
    };

    const close = () => {
        aborted.val = true;
        onClose();
    };

    const missingHash = () => {
        const picked = release();
        if (!picked) return [];
        return nodes.filter(node => chosen.get(node.id).val && !releaseHash(picked, node.architecture)).map(node => node.name);
    };

    const phaseCell = (node) => () => {
        const {state, detail} = phase.get(node.id).val;
        switch (state) {
            case 'idle':
                return span({class: 'text-gray-500'}, running.val ? 'pending' : '-');
            case 'skipped':
                return span({class: 'text-gray-400'}, detail);
            case 'updating':
            case 'waiting':
                return span({class: 'inline-flex items-center gap-2 text-blue-300'},
                    span({class: 'w-[1em] h-[1em] border-[0.15em] border-gray-500/30 border-t-blue-300 rounded-full animate-spin'}),
                    state === 'updating' ? 'writing' : 'waiting for node');
            case 'done':
                return span({class: 'text-green-300'}, 'done');
            default:
                return span({class: 'text-red-400'}, detail || 'failed');
        }
    };

    const nodeRow = (node) => tr(
        {class: 'border-b border-gray-800 slate:border-line graphite:border-line last:border-0', 'data-testid': `node-software-row-${node.name}`},
        td({class: 'py-2 pl-3 pr-2'}, input({
            type: 'checkbox',
            'data-testid': `node-software-select-${node.name}`,
            checked: () => chosen.get(node.id).val,
            disabled: () => running.val || finished.val,
            onchange: event => { chosen.get(node.id).val = event.target.checked; },
        })),
        td({class: 'py-2 px-2 text-sm text-gray-200 whitespace-nowrap'},
            span({class: 'inline-flex items-center gap-1.5'}, node.name || node.identifier,
                node.isPrimary ? span({class: 'text-[10px] uppercase tracking-wide text-gray-500'}, 'primary') : '')),
        td({class: 'py-2 px-2 text-sm font-mono text-gray-300 whitespace-nowrap'}, () => live(node.id)?.agentVersion || '-'),
        td({class: 'py-2 px-2 text-sm font-mono text-gray-300 whitespace-nowrap'}, () => live(node.id)?.netVersion || '-'),
        td({class: 'py-2 pl-2 pr-3 text-xs whitespace-nowrap', 'data-testid': `node-software-status-${node.name}`}, phaseCell(node)),
    );

    const partToggle = (key, text) => label({class: 'flex items-center gap-2 text-xs text-gray-300 cursor-pointer'},
        input({
            type: 'checkbox',
            'data-testid': `node-software-${key}`,
            checked: () => parts[key].val,
            disabled: () => running.val || finished.val,
            onchange: event => { parts[key].val = event.target.checked; },
        }),
        span(text));

    const versionSelect = () => () => select({
        class: 'dep-field h-8 min-w-0 flex-1 px-2 rounded-sm text-gray-100 border border-gray-700 focus:outline-none focus:ring-1 focus:ring-brand',
        'data-testid': 'node-software-version',
        disabled: running.val || finished.val || loading.val || releases.val.length === 0,
        onchange: event => { target.val = event.target.value; },
    },
        option({value: '', disabled: true, selected: !target.val},
            loading.val ? 'Loading releases...' : (releases.val.length ? 'Select a release...' : 'No releases loaded')),
        ...releases.val.map(r => option({value: r.version, selected: r.version === target.val}, releaseLabel(r))));

    const submitButton = spinnerButton('Upgrade', runUpgrade, 'btn-primary text-sm py-1.5 px-4', 'button',
        () => loading.val || finished.val || !release() || (!parts.agent.val && !parts.net.val)
            || !nodes.some(node => chosen.get(node.id).val) || missingHash().length > 0);

    void loadReleases();

    const dialog = div(
        {
            class: 'dep-dialog classic:rounded-lg classic:border-gray-600 shadow-[0_28px_90px_rgba(0,0,0,0.5)]',
            'data-testid': 'node-software-dialog',
            role: 'dialog',
            'aria-modal': 'true',
            'aria-label': 'Upgrade the OpenDeploy version of the nodes',
            style: 'width: 880px; max-width: 100%; max-height: 88vh;',
        },
        div({class: 'app-scroll min-w-0 overflow-auto px-3 py-3.5'},
            div({class: 'flex flex-col gap-3'},
                div({class: 'flex w-full items-center text-left'},
                    span({class: 'text-xs font-semibold tracking-wide text-blue-300 whitespace-nowrap'}, 'Upgrade the OpenDeploy version of the nodes'),
                    span({class: 'ml-3 h-px flex-1 bg-gradient-to-r from-gray-600/80 to-transparent'})),
                p({class: 'text-xs text-gray-400'},
                    'The nodes are upgraded one at a time in the order below, the primary last. ' +
                    'The rollout waits for each node to state it runs the release, and stops if a node fails.'),
                div({class: 'flex items-center gap-3'},
                    versionSelect(),
                    partToggle('agent', 'Agent'),
                    partToggle('net', 'Proxy'),
                    button({
                        class: 'inline-flex h-8 items-center justify-center gap-1.5 px-3 rounded-lg text-xs text-gray-300 bg-gray-800 slate:bg-field graphite:bg-transparent border border-gray-600 slate:border-gray-700 hover:bg-gray-700 disabled:opacity-50 disabled:cursor-not-allowed transition-colors cursor-pointer',
                        disabled: () => loading.val || running.val || finished.val,
                        onclick: loadReleases,
                        type: 'button',
                        title: 'Refresh the releases',
                    }, refreshIcon({size: 12}), 'Refresh')),
                table({class: 'w-full table-fixed text-left text-sm'},
                    thead(tr({class: 'dep-dialog-head classic:bg-transparent'},
                        th({class: 'py-2 pl-3 pr-2 font-medium', style: 'width:2.5rem'}, ''),
                        th({class: 'py-2 px-2 font-medium'}, 'Node'),
                        th({class: 'py-2 px-2 font-medium', style: 'width:8rem'}, 'Agent'),
                        th({class: 'py-2 px-2 font-medium', style: 'width:8rem'}, 'Proxy'),
                        th({class: 'py-2 pl-2 pr-3 font-medium', style: 'width:14rem'}, 'Status'))),
                    tbody(...nodes.map(nodeRow))),
                () => missingHash().length
                    ? p({class: 'text-xs text-amber-300'}, `The release states no hash for the architecture of ${missingHash().join(', ')}.`)
                    : '',
                () => versionError.val || updateError.val
                    ? p({class: 'text-xs text-red-400', 'data-testid': 'node-software-error'}, versionError.val || updateError.val)
                    : '',
                () => finished.val && !updateError.val
                    ? p({class: 'text-xs text-green-300', 'data-testid': 'node-software-complete'}, 'Upgrade complete.')
                    : '')),
        div({class: 'dep-dialog-foot flex shrink-0 items-center justify-end gap-3 px-4 py-2.5'},
            button({
                class: 'text-sm text-gray-400 hover:text-gray-200 slate:hover:bg-white/5 graphite:hover:bg-white/5 rounded-md cursor-pointer px-3 py-1.5',
                onclick: close,
                type: 'button',
            }, () => finished.val ? 'Close' : (running.val ? 'Stop and close' : 'Cancel')),
            () => finished.val ? '' : submitButton),
    );

    // No backdrop-click dismissal: a stray click must not stop a rollout.
    return div(
        div({class: 'fixed inset-0 bg-black/60 z-40'}),
        div({class: 'fixed inset-0 z-50 flex items-center justify-center p-4 md:p-8 pointer-events-none'},
            div({class: 'pointer-events-auto max-w-full', onclick: event => event.stopPropagation()}, dialog)),
    );
}

function releaseLabel(release) {
    const date = release.time instanceof Date && release.time.getTime() > 0 ? release.time.toISOString().substring(0, 10) : '';
    const text = (release.label || '').substring(0, 40);
    return [release.version, date, text].filter(Boolean).join('  ·  ');
}
