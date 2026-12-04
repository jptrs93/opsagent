// State page fixture: the State page of the app (src/pages/state.js) inside
// the real sidebar, over an in-memory cluster of a chosen size that writes a
// block every few seconds. Run from frontend/ with `pnpm run dev:state-page`.
// The floating panel switches the dataset, the viewer and the clock; it
// persists in the URL hash. The fixture hands the page its stats directly:
// in the app they are built from the state stream (src/lib/stateStats.js).
// The Replication tab reads the backup status and the nodes from their
// stores and requests the archive status, so the fixture fills all three.
import "/src/state/theme.js";
import van from "vanjs-core";
import {capi} from "/src/capi/index.js";
import {sidebar} from "/src/components/sidebar.js";
import {accountS} from "/src/state/account.js";
import {backupStatusS, deploymentsStreamS, machinesS} from "/src/state/deployments.js";
import {DATASETS, archiveStatusOf, backupStatusOf, createCluster, statsOf, syncBackup, writeBlock} from "./mock.js";
import {statePage} from "/src/pages/state.js";

const {button, div, label, option, p, select, span} = van.tags;

const DEFAULTS = {data: "typical", viewer: "admin", live: "on", every: "3", backup: "on"};
const VIEWERS = {admin: "cluster admin", user: "user (not admin)"};
const INTERVALS = ["1", "3", "10"];

const fromHash = () => {
    const params = new URLSearchParams(window.location.hash.slice(1));
    const state = {...DEFAULTS};
    for (const key of Object.keys(DEFAULTS)) if (params.has(key)) state[key] = params.get(key);
    return state;
};

const initial = fromHash();
const dataset = van.state(DATASETS.includes(initial.data) ? initial.data : DEFAULTS.data);
const viewer = van.state(VIEWERS[initial.viewer] ? initial.viewer : DEFAULTS.viewer);
const live = van.state(initial.live !== "off");
const every = van.state(INTERVALS.includes(initial.every) ? initial.every : DEFAULTS.every);
const BACKUPS = {on: "on", stalled: "stalled", off: "off"};
const backup = van.state(BACKUPS[initial.backup] ? initial.backup : "on");
const panelOpen = van.state(window.innerWidth >= 900);
const generation = van.state(0);

van.derive(() => {
    const params = new URLSearchParams();
    if (dataset.val !== DEFAULTS.data) params.set("data", dataset.val);
    if (viewer.val !== DEFAULTS.viewer) params.set("viewer", viewer.val);
    if (!live.val) params.set("live", "off");
    if (every.val !== DEFAULTS.every) params.set("every", every.val);
    if (backup.val !== "on") params.set("backup", backup.val);
    history.replaceState(null, "", `#${params.toString()}`);
});

// --- the cluster and its clock ------------------------------------------------------

const isAdmin = () => viewer.val === "admin";

// The stats the app builds from the block frames and the count leaves a
// cluster admin is sent. Any other viewer has none.
const statsS = van.state(null);
const publish = () => {
    statsS.val = isAdmin() ? statsOf(cluster) : null;
    backupStatusS.val = backupStatusOf(cluster);
    machinesS.val = cluster.nodes.map((n) => ({id: n.id, name: n.name, evicted: n.evicted}));
};
capi.postV1ArchiveStatus = async () => archiveStatusOf(cluster);

let cluster = createCluster(dataset.val);
cluster.backupMode = backup.val;
setInterval(() => { syncBackup(cluster); publish(); }, 5000);
let clock = null;
const block = () => { writeBlock(cluster); publish(); };
const restartClock = () => {
    clearInterval(clock);
    if (live.val) clock = setInterval(block, Number(every.val) * 1000);
};

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const connect = () => { statsS.val = null; setTimeout(publish, 150); };
capi.postV1GlobalEventStream = async function* (_, {signal} = {}) {
    while (!signal?.aborted) {
        yield {heartbeat: true};
        await sleep(3000);
    }
    throw new DOMException("aborted", "AbortError");
};

// --- the shell ------------------------------------------------------------------------

const shell = () => {
    accountS.val = {id: 1, name: "joss", email: "", hasPassword: true, status: 1, clusterAdmin: isAdmin(), passkeys: []};
    deploymentsStreamS.val = {...deploymentsStreamS.rawVal, status: "connected"};
    const activePage = van.state("state");
    return div(
        {class: "h-dvh min-h-dvh w-dvw flex overflow-hidden"},
        sidebar(activePage),
        div({class: "h-full flex-1 min-w-0 min-h-0 overflow-hidden"},
            () => activePage.val === "state"
                ? statePage({isAdmin: () => Boolean(accountS.val?.clusterAdmin), statsS})
                : div({class: "page items-center justify-center text-xs text-gray-500"}, "Only the State page is part of this fixture.")),
    );
};

const reset = () => {
    cluster = createCluster(dataset.val);
    cluster.backupMode = backup.val;
    restartClock();
    generation.val++;
    connect();
};

// --- the panel ------------------------------------------------------------------------

const row = (text, control) => label({class: "flex items-center justify-between gap-2 text-gray-300"}, text, control);
const choice = (state, options, onchange) => select({
    class: "input w-28 py-0.5 text-xs", onchange: (e) => { state.val = e.target.value; onchange(); },
}, ...Object.entries(options).map(([value, text]) => option({value, selected: () => state.val === value}, text)));

const chrome = div(
    {class: "fixed bottom-2 right-2 z-[80] w-[14rem] rounded-lg border border-gray-700 bg-gray-900/95 text-xs shadow-xl shadow-black/50 backdrop-blur"},
    div({class: "flex items-center justify-between border-b border-gray-800 px-3 py-2"},
        span({class: "font-medium text-gray-200"}, "Fixture"),
        button({type: "button", class: "text-gray-400 hover:text-gray-100 cursor-pointer", onclick: () => { panelOpen.val = !panelOpen.val; }},
            () => panelOpen.val ? "Hide" : "Show")),
    () => !panelOpen.val ? "" : div({class: "flex flex-col gap-2 px-2.5 py-2"},
        row("Data", choice(dataset, Object.fromEntries(DATASETS.map((d) => [d, d])), reset)),
        row("Viewer", choice(viewer, VIEWERS, () => { generation.val++; connect(); })),
        row("Backup", choice(backup, BACKUPS, () => { cluster.backupMode = backup.val; publish(); })),
        row("Blocks", choice(every, Object.fromEntries(INTERVALS.map((s) => [s, `every ${s}s`])), restartClock)),
        div({class: "flex items-center gap-2"},
            button({type: "button", class: "cluster-btn", onclick: () => { live.val = !live.val; restartClock(); }},
                () => live.val ? "Stop the clock" : "Start the clock"),
            button({type: "button", class: "cluster-btn", title: "Write one block now", onclick: block}, "+1 block")),
        p({class: "text-[10px] leading-snug text-gray-600"},
            "The clock writes blocks into the in-memory cluster; each reaches the page as a frame of the state stream.")),
);

van.add(document.body,
    () => { generation.val; return shell(); },
    chrome,
);

restartClock();
connect();
window.__fixture = {get cluster() { return cluster; }};
