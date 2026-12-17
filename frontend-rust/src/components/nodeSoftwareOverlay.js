import van from "vanjs-core";
import {api} from "../browser/index.js";
import {moveNodeRelease} from "../state/write.js";
import {machinesS} from "../state/deployments.js";
import {refreshIcon} from "../lib/icons.js";
import {KEEP, SAME, nextRelease, proxyLine, releaseLine, releaseProgress, upgradeOrder, wantedOf} from "../lib/nodeSoftware.js";
import {spinnerButton} from "./spinnerbutton.js";

const {button, div, input, option, p, select, span, table, thead, tbody, tr, th, td} = van.tags;

const POLL_INTERVAL_MS = 1000;
const CONVERGENCE_TIMEOUT_MS = 10 * 60 * 1000;
const sleep = (ms) => new Promise(resolve => setTimeout(resolve, ms));

// Each write states the release of one node and, when it runs containers,
// its proxy release, with the time of the write. Wait for the node to state
// the outcome before moving on to the next selected machine.
export function nodeSoftwareOverlay(onClose) {
    const nodes = upgradeOrder(machinesS.rawVal);
    const releases = van.state([]);
    const loading = van.state(false);
    const target = van.state('');
    const proxyTarget = van.state(SAME);
    const chosen = new Map(nodes.map(node => [node.id, van.state(true)]));
    const phase = new Map(nodes.map(node => [node.id, van.state({state: 'idle', detail: ''})]));
    const versionError = van.state('');
    const updateError = van.state('');
    const running = van.state(false);
    const finished = van.state(false);
    const aborted = {val: false};

    const choice = (value) => value === KEEP || value === SAME ? value : releases.val.find(r => r.version === value);
    const statedFor = (machine) => nextRelease(machine, choice(target.val), choice(proxyTarget.val), Date.now());

    const loadReleases = async () => {
        loading.val = true;
        versionError.val = '';
        try {
            const response = await api.releases({});
            releases.val = response.releases || [];
            if (!choice(target.val)) target.val = releases.val[0]?.version || '';
            if (!choice(proxyTarget.val)) proxyTarget.val = SAME;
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
                const progress = releaseProgress(machine, wanted);
                if (progress.state !== 'waiting') return progress;
            }
            await sleep(POLL_INTERVAL_MS);
        }
        return {state: 'failed', detail: 'the node did not state the release in time'};
    };

    const runUpgrade = async () => {
        if (running.val) return;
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
                const stated = statedFor(machine);
                const wanted = wantedOf(stated);
                if (releaseProgress(machine, wanted).state === 'done') {
                    step.val = {state: 'skipped', detail: 'runs this release'};
                    continue;
                }
                step.val = {state: 'updating', detail: ''};
                try {
                    await moveNodeRelease(node.id, stated);
                } catch (error) {
                    step.val = {state: 'failed', detail: error?.message || 'the write failed'};
                    updateError.val = `Upgrade halted: the write of ${node.name} failed.`;
                    return;
                }
                step.val = {state: 'waiting', detail: ''};
                const result = await waitFor(node.id, wanted);
                if (result.state === 'failed') {
                    step.val = result;
                    updateError.val = `Upgrade halted: ${node.name} did not reach the release it was told (${result.detail}).`;
                    return;
                }
                step.val = result;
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

    const unstated = () => {
        if (!choice(target.val)) return [];
        return nodes.filter(node => chosen.get(node.id).val && !statedFor(live(node.id) || node))
            .map(node => node.name);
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
            case 'held':
                return span({class: 'text-amber-300'}, 'keeps the install made on the machine');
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
        td({class: 'py-2 px-2 text-sm font-mono text-gray-300 whitespace-nowrap', 'data-testid': `node-software-worker-${node.name}`},
            () => releaseLine(live(node.id) || node)),
        td({class: 'py-2 px-2 text-sm font-mono text-gray-300 whitespace-nowrap', 'data-testid': `node-software-proxy-${node.name}`},
            () => proxyLine(live(node.id) || node)),
        td({class: 'py-2 pl-2 pr-3 text-xs whitespace-nowrap', 'data-testid': `node-software-status-${node.name}`}, phaseCell(node)),
    );

    const releaseSelect = (chosenS, testid, fixed) => () => select({
        class: 'dep-field h-8 min-w-0 flex-1 px-2 rounded-sm text-gray-100 border border-gray-700 focus:outline-none focus:ring-1 focus:ring-brand',
        'data-testid': testid,
        disabled: running.val || finished.val || loading.val,
        onchange: event => { chosenS.val = event.target.value; },
    },
        option({value: '', disabled: true, selected: !chosenS.val},
            loading.val ? 'Loading releases...' : (releases.val.length ? 'Select a release...' : 'No releases loaded')),
        ...fixed.map(([value, label]) => option({value, selected: value === chosenS.val}, label)),
        ...releases.val.map(r => option({value: r.version, selected: r.version === chosenS.val}, releaseLabel(r))));

    const submitButton = spinnerButton('Upgrade', runUpgrade, 'btn-primary text-sm py-1.5 px-4', 'button',
        () => loading.val || finished.val || !choice(target.val)
            || !nodes.some(node => chosen.get(node.id).val) || unstated().length > 0);

    submitButton.dataset.testid = 'node-software-submit';
    void loadReleases();

    const dialog = div(
        {
            class: 'dep-dialog classic:rounded-lg classic:border-gray-600 shadow-[0_28px_90px_rgba(0,0,0,0.5)]',
            'data-testid': 'node-software-dialog',
            role: 'dialog',
            'aria-modal': 'true',
            'aria-label': 'Upgrade nodes',
            style: 'width: 880px; max-width: 100%; max-height: 88vh;',
        },
        div({class: 'app-scroll min-w-0 overflow-auto px-3 py-3.5'},
            div({class: 'flex flex-col gap-3'},
                div({class: 'flex w-full items-center text-left'},
                    span({class: 'text-xs font-semibold tracking-wide text-blue-300 whitespace-nowrap'}, 'Upgrade nodes'),
                    span({class: 'ml-3 h-px flex-1 bg-gradient-to-r from-gray-600/80 to-transparent'})),
                p({class: 'text-xs text-gray-400'},
                    'The release is the agent and its reconciler, which a node installs together. A node that runs containers also has a proxy release, set apart from it: a change of the proxy alone leaves the agent running. A node that was installed by hand moves to the release stated here, because this statement is the later one. The node that hosts the cluster restarts the cluster when its release changes, so it is last. The next node waits for the previous one to state its outcome. Closing this dialog stops further requests.'),
                div({class: 'flex items-center gap-3'},
                    span({class: 'w-12 text-xs text-gray-400'}, 'Release'),
                    releaseSelect(target, 'node-software-version', [[KEEP, 'Keep the release of each node']]),
                    button({
                        class: 'inline-flex h-8 items-center justify-center gap-1.5 px-3 rounded-lg text-xs text-gray-300 bg-gray-800 slate:bg-field graphite:bg-transparent border border-gray-600 slate:border-gray-700 hover:bg-gray-700 disabled:opacity-50 disabled:cursor-not-allowed transition-colors cursor-pointer',
                        disabled: () => loading.val || running.val || finished.val,
                        onclick: loadReleases,
                        type: 'button',
                        title: 'Refresh the releases',
                    }, refreshIcon({size: 12}), 'Refresh')),
                div({class: 'flex items-center gap-3'},
                    span({class: 'w-12 text-xs text-gray-400'}, 'Proxy'),
                    releaseSelect(proxyTarget, 'node-software-proxy-version',
                        [[SAME, 'The proxy of the release a node runs'], [KEEP, 'Keep the proxy release of each node']])),
                table({class: 'w-full table-fixed text-left text-sm'},
                    thead(tr({class: 'dep-dialog-head classic:bg-transparent'},
                        th({class: 'py-2 pl-3 pr-2 font-medium', style: 'width:2.5rem'}, ''),
                        th({class: 'py-2 px-2 font-medium'}, 'Node'),
                        th({class: 'py-2 px-2 font-medium', style: 'width:10rem'}, 'Release'),
                        th({class: 'py-2 px-2 font-medium', style: 'width:10rem'}, 'Proxy'),
                        th({class: 'py-2 pl-2 pr-3 font-medium', style: 'width:14rem'}, 'Status'))),
                    tbody(...nodes.map(nodeRow))),
                () => unstated().length
                    ? p({class: 'text-xs text-amber-300', 'data-testid': 'node-software-unstated'},
                        `No release can be stated for ${unstated().join(', ')}: a release has no checksum for the architecture of the node.`)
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
