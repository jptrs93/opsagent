// The State page, for a cluster admin, in two tabs. Breakdown is the head of
// the write log as tiles, and a bar for each entity table of the core and
// reported streams, split by the prune class of its rows, with the part the
// cluster is reconciled against drawn solid. A versioned entity and its
// versions are one pair. It makes no request: it reads `statsS`, which
// lib/stateStats.js builds from the block frames and the count leaves of the
// state stream. Replication is pages/replication.js.
import van from "vanjs-core";
import {checkIcon, chevronDownIcon} from "../lib/icons.js";
import {activateOnKey, anchoredMenu, menuTrigger, roveFocus} from "../components/selectMenu.js";
import {age, barLength, formatCompact, formatCount, percent, splitBar} from "../lib/stateBars.js";
import {fmtSize} from "../lib/assetExplorer.js";
import {tabButton, tabPanel, tabStrip} from "../components/tabs.js";
import {replicationDot, replicationPanel} from "./replication.js";

const {button, div, input, label, p, span} = van.tags;

const NAME_W = 220;
const PAIR_INDENT = 16;
const CHAR_W = 6.6;

// Accent of each top branch of a tree.
const ACCENTS = {
    cluster: "#60a5fa",
    spaces: "#2dd4bf",
    users: "#a78bfa",
    sessions: "#f0a43a",
    node_observed_statuses: "#60a5fa",
    node_reported_statuses: "#818cf8",
};
const accentOf = (t) => ACCENTS[t.branch] || "#8791a1";

const BREAKDOWN = "breakdown";
const REPLICATION = "replication";

// The tables of the core tree that Hide minor tables leaves out.
const MINOR = new Set(["system_config", "nix_store_resets", "acme_issuance_attempts", "user_invites", "user_recoveries", "vault_directories", "asset_directories"]);

const TREES = [
    {id: "core", label: "Core", hint: "Every entity of the core stream, the sessions included"},
    {id: "reported", label: "Reported", hint: "The statuses and the chunk records the nodes report"},
];

// What the bars count: every row, the rows that are not deleted, or the rows
// that are reconciling.
const SCOPES = [
    {id: "all", label: "All state", hint: "Every entity that was written: history, what the cluster does not reconcile against, and state that has been deleted."},
    {id: "live", label: "All non deleted", hint: "Every entity but state that has been deleted."},
    {id: "reconciling", label: "Reconciling only", hint: "Everything which the cluster is currently actively reconciling against."},
];
const inScope = (scope, st) => scope === "all" || (scope === "live" ? st.tone !== "bad" : st.tone === "main");
const scoped = (scope, t) => {
    const states = t.states.filter((st) => inScope(scope, st));
    return {...t, states, entities: states.reduce((sum, st) => sum + st.count, 0)};
};

// The states that are reconciling.
const isReconciling = (st) => st.tone === "main";
const reconcilingOf = (t) => t.states.filter(isReconciling).reduce((sum, st) => sum + st.count, 0);

export function statePage({isAdmin = () => false, statsS}) {
    const scale = van.state("linear");
    const shown = van.state(new Set(TREES.map((t) => t.id)));
    const scope = van.state("all");
    const hideMinor = van.state(true);
    const activeTab = van.state(BREAKDOWN);
    const now = van.state(Date.now());
    const box = van.state({w: 900, h: 520});

    // The tables the last block wrote flash once, when a frame moves the
    // block on; the first frame flashes nothing.
    let lastSeq = 0;
    const overview = van.derive(() => {
        const data = statsS.val;
        if (!data) return {data: null, changed: new Set()};
        const changed = new Set(lastSeq && data.head.blockSeq > lastSeq ? data.changedTables : []);
        lastSeq = data.head.blockSeq;
        return {data, changed};
    });

    const tablesOf = (data, tree) => data.tables[tree];
    const allTables = (data) => TREES.flatMap((t) => data.tables[t.id]);
    const sumRows = (tables) => tables.reduce((sum, t) => sum + t.entities, 0);
    const reconcilingIn = (tables) => tables.reduce((sum, t) => sum + reconcilingOf(t), 0);

    // --- header -------------------------------------------------------------------

    const tile = (label, value, sub, {tone = "", title = "", testId = ""} = {}) => div(
        {class: "cluster-tile", title, "data-testid": testId},
        span({class: "col-head classic:text-[10px]"}, label),
        span({class: `cluster-tone font-mono text-sm ${tone ? "" : "text-gray-200"}`, "data-tone": tone}, value),
        span({class: "truncate text-[11px] text-gray-500", title: sub}, sub));

    const header = () => {
        const {data} = overview.val;
        if (!data) return div({class: "px-3 py-3 text-xs text-gray-500"}, "Waiting for the state stream...");
        const coreRows = sumRows(data.tables.core);
        const reportedRows = sumRows(data.tables.reported);
        const rows = coreRows + reportedRows;
        const reconciling = reconcilingIn(allTables(data));
        const head = data.head;
        const idle = now.val - head.lastBlockTime > 60_000;
        return div({class: "flex flex-col gap-3 px-3 py-3", "data-testid": "state-header"},
            div({class: "grid grid-cols-2 gap-2 md:grid-cols-3 xl:grid-cols-6"},
                tile("Block", `#${formatCount(head.blockSeq)}`, "the last block of the log", {testId: "state-tile-block"}),
                tile("Last block", age(head.lastBlockTime, now.val), new Date(head.lastBlockTime).toLocaleString(),
                    {tone: idle ? "off" : "", testId: "state-tile-last"}),
                tile("Write seq", `${formatCount(head.writeSeq.core)} · ${formatCount(head.writeSeq.reported)}`, "core · reported",
                    {title: "write_seq of the last event of the core stream and of the reported stream", testId: "state-tile-write-seq"}),
                tile("Entities", formatCount(rows), `core ${formatCompact(coreRows)} · reported ${formatCompact(reportedRows)}`,
                    {title: "Rows of the entity tables: every entity that is not pruned", testId: "state-tile-entities"}),
                tile("Reconciling", formatCount(reconciling), `core ${formatCompact(reconcilingIn(data.tables.core))} · reported ${formatCompact(reconcilingIn(data.tables.reported))} · ${percent(reconciling, rows)}`,
                    {title: "Rows the cluster is reconciled against: what the node projections are derived from, and the current statuses the scheduler reads", testId: "state-tile-reconciling"}),
                tile("Log size", fmtSize(head.logBytes), `uncompressed · ${fmtSize(Math.round(head.logBytes / Math.max(1, head.blockSeq)))} a block`,
                    {title: "The bytes of every block of the write log, each as a record of a block file before compression", testId: "state-tile-log-size"})),
        );
    };

    // --- toolbar ------------------------------------------------------------------

    const seg = (state, value, text, attrs = {}) => button({
        type: "button", class: "st-seg-btn", "aria-pressed": () => String(state.val === value),
        onclick: () => { state.val = value; }, ...attrs,
    }, text);

    // A checkbox for each tree. The last tree shown cannot be cleared, so the
    // chart is never empty.
    const rowsIn = (tree) => overview.val.data ? formatCompact(sumRows(tablesOf(overview.val.data, tree))) : "";
    const treeBox = (t) => label({class: "st-check", title: t.hint, "data-testid": `state-trees-${t.id}`},
        input({
            type: "checkbox",
            checked: () => shown.val.has(t.id),
            disabled: () => shown.val.has(t.id) && shown.val.size === 1,
            onchange: (e) => {
                const next = new Set(shown.rawVal);
                e.target.checked ? next.add(t.id) : next.delete(t.id);
                shown.val = next;
            },
        }),
        t.label,
        span({class: "tab-count"}, () => rowsIn(t.id)));

    const scopeMenu = (() => {
        const menu = anchoredMenu({width: 300});
        let popoverEl = null;
        const choose = (id) => {
            menu.close({refocus: true});
            scope.val = id;
        };
        const row = (o) => div({
            role: "menuitemradio",
            "aria-checked": () => String(scope.val === o.id),
            tabindex: 0,
            "data-nav": "",
            "data-testid": `state-scope-row-${o.id}`,
            class: "menu-item select-menu-row items-start",
            onclick: () => choose(o.id),
            onkeydown: activateOnKey(() => choose(o.id)),
        },
        span({class: () => `select-menu-check mt-px ${scope.val === o.id ? "" : "invisible"}`}, checkIcon({class: "h-3.5 w-3.5"})),
        div({class: "flex min-w-0 flex-col gap-0.5"},
            span({class: "text-gray-100"}, o.label),
            span({class: "text-[11px] leading-snug text-gray-500"}, o.hint)));
        const popover = () => {
            const at = menu.anchor.val;
            if (!at) return "";
            popoverEl = div({
                class: "select-menu", style: `${menu.style(at)};width:300px`, "data-testid": "state-scope-menu",
                onkeydown: (e) => {
                    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); menu.close({refocus: true}); }
                    if (e.key === "ArrowDown") { e.preventDefault(); roveFocus(popoverEl, 1); }
                    if (e.key === "ArrowUp") { e.preventDefault(); roveFocus(popoverEl, -1); }
                },
            }, div({role: "menu", "aria-label": "What the bars count", class: "select-menu-list"}, ...SCOPES.map(row)));
            setTimeout(() => popoverEl?.querySelector('[aria-checked="true"]')?.focus(), 0);
            return popoverEl;
        };
        const trigger = menuTrigger(menu, {
            class: "metrics-control", "data-testid": "state-scope", "aria-label": "What the bars count",
            title: () => SCOPES.find((o) => o.id === scope.val).hint,
        }, span({class: "flex items-center gap-1.5 whitespace-nowrap"},
            () => span(SCOPES.find((o) => o.id === scope.val).label),
            chevronDownIcon({class: "h-3 w-3 flex-none opacity-60"})));
        const root = span({class: "relative inline-flex"}, trigger, popover);
        menu.attach(root, trigger);
        return root;
    })();

    const toolbar = () => div({class: "page-toolbar cluster-toolbar gap-3 border-t border-gray-800 px-3 py-1.5 slate:border-line graphite:border-line"},
        div({class: "flex items-center gap-4", role: "group", "aria-label": "Trees"}, ...TREES.map(treeBox)),
        div({class: "flex-1"}),
        div({class: "st-seg", role: "group", "aria-label": "Scale"},
            seg(scale, "linear", "Linear", {"data-testid": "state-scale-linear", title: "Bar length in proportion to the count"}),
            seg(scale, "log", "Log", {"data-testid": "state-scale-log", title: "Bar length by the order of magnitude, so the small tables show"})),
        span({class: "h-4 w-px bg-gray-700 slate:bg-line graphite:bg-line"}),
        scopeMenu,
        span({class: "h-4 w-px bg-gray-700 slate:bg-line graphite:bg-line"}),
        label({class: "st-check", "data-testid": "state-hide-minor", title: `Leaves out the small bookkeeping tables of the core tree: ${[...MINOR].join(", ")}`},
            input({type: "checkbox", checked: () => hideMinor.val, onchange: (e) => { hideMinor.val = e.target.checked; }}),
            "Hide minor tables"));

    // --- bars ---------------------------------------------------------------------

    const stateDot = (st, t) => span({class: "st-dot", "data-tone": st.tone, style: `--st-accent:${accentOf(t)}`});

    // The label of a bar: the count, and the count of each state when the
    // rows are in more than one.
    const breakdownOf = (t) => t.states.length > 1 ? t.states : [];
    const labelWidth = (t) => {
        const chars = formatCount(t.entities).length + breakdownOf(t).reduce((sum, st) => sum + 5 + formatCompact(st.count).length + st.label.length, 0);
        return chars * CHAR_W + breakdownOf(t).length * 4 + 14;
    };

    const barRow = (t, {max, trackW, pairPart = ""}) => {
        const key = `${t.stream}/${t.key}`;
        const w = barLength(t.entities, max, trackW, scale.val);
        const widths = splitBar(t.states, w);
        const labelW = labelWidth(t);
        const inside = labelW <= w || w + 6 + labelW > trackW;
        const label = span({class: `st-bar-label ${inside ? "st-bar-label-in" : ""}`, style: inside ? "" : `left:${w + 6}px`},
            span({class: "font-medium text-gray-100"}, formatCount(t.entities)),
            ...breakdownOf(t).map((st) => span({class: "inline-flex items-center gap-1 text-gray-300"},
                span({class: "text-gray-500"}, "·"), stateDot(st, t), `${formatCompact(st.count)} ${st.label}`)));
        const behind = overview.val.data.head.blockSeq - t.lastBlock;
        const title = [
            `${t.stream} / ${t.key} (${t.type})`,
            `${formatCount(t.entities)} rows${t.states.map((st) => `\n  ${st.label}: ${formatCount(st.count)} (${percent(st.count, t.entities)})`).join("")}`,
            t.lastBlock ? `Last written at block ${formatCount(t.lastBlock)}, ${behind === 0 ? "the last block" : `${formatCount(behind)} blocks ago`}` : "Nothing written",
            t.note,
        ].filter(Boolean).join("\n\n");
        return div({
            class: "st-bar-row",
            "data-pair": pairPart,
            "data-changed": String(overview.val.changed.has(key)),
            "data-empty": String(!t.entities),
            "data-testid": `state-bar-${key}`,
            title,
        },
        span({class: "st-bar-name", style: `width:${NAME_W}px`},
            pairPart === "versions"
                ? span({class: "st-pair-elbow", style: `width:${PAIR_INDENT}px`})
                : span({class: "h-2 w-2 flex-none rounded-sm", style: `background:${accentOf(t)}`}),
            span({class: "min-w-0 truncate"}, t.key)),
        div({class: "st-bar-track", style: `width:${trackW}px;--st-accent:${accentOf(t)}`},
            div({class: "st-bar-fill", style: `width:${w}px`},
                ...t.states.map((st, i) => span({class: "st-bar-part", "data-tone": st.tone, style: `width:${widths[i]}px`}))),
            t.entities ? label : span({class: "st-bar-label", style: "left:0"}, span({class: "text-gray-600"}, "0"))));
    };

    // A versioned entity and the table of its versions go together, ordered
    // by the larger of the two.
    const groupsOf = (tables) => {
        const versionsOf = new Map(tables.filter((t) => t.versionsOf).map((t) => [t.versionsOf, t]));
        return tables.filter((t) => !t.versionsOf)
            .map((t) => versionsOf.has(t.key) ? [t, versionsOf.get(t.key)] : [t])
            .sort((a, b) => Math.max(...b.map((t) => t.entities)) - Math.max(...a.map((t) => t.entities)) || a[0].key.localeCompare(b[0].key));
    };

    const section = (tree, everyTable, trackW) => {
        const sc = scope.val;
        const allOfTree = hideMinor.val && tree.id === "core" ? everyTable.filter((t) => !MINOR.has(t.key)) : everyTable;
        const minor = everyTable.length - allOfTree.length;
        const reconciling = reconcilingIn(allOfTree);
        const filtered = allOfTree.map((t) => scoped(sc, t));
        const tables = sc === "reconciling" ? filtered.filter((t) => t.entities) : filtered;
        const hidden = filtered.length - tables.length;
        const total = sumRows(tables);
        const max = Math.max(1, ...tables.map((t) => t.entities));
        return div({class: "flex flex-col", "data-testid": `state-bars-${tree.id}`},
            div({class: "flex flex-wrap items-baseline gap-x-2 px-3 pb-1.5"},
                span({class: "text-sm font-semibold text-gray-100"}, tree.label),
                span({class: "font-mono text-xs text-gray-300"}, `${formatCount(total)} rows`),
                span({class: "text-xs text-gray-500"},
                    sc === "reconciling"
                        ? `${percent(reconciling, sumRows(allOfTree))} of ${formatCount(sumRows(allOfTree))} rows · ${hidden ? `${hidden} tables with nothing reconciling are left out` : "every table has rows reconciling"}`
                        : `${formatCount(reconciling)} reconciling (${percent(reconciling, total)}) · ${tables.filter((t) => t.entities).length} of ${tables.length} tables hold rows · ${tree.hint.toLowerCase()}`),
                minor ? span({class: "text-xs text-gray-500", "data-testid": `state-minor-hidden-${tree.id}`}, `· ${minor} minor tables hidden`) : ""),
            ...groupsOf(tables).map((group) => group.length === 1
                ? barRow(group[0], {max, trackW})
                : div({class: "st-pair", "data-testid": `state-pair-${group[0].key}`},
                    barRow(group[0], {max, trackW, pairPart: "entity"}),
                    barRow(group[1], {max, trackW, pairPart: "versions"}))));
    };

    const chart = () => {
        const data = overview.val.data;
        if (!data) return "";
        const trees = TREES.filter((t) => shown.val.has(t.id));
        const trackW = Math.max(260, box.val.w - NAME_W - 40);
        return div({class: "flex flex-col gap-5 py-3", "data-testid": "state-bars-chart"},
            ...trees.map((t) => section(t, tablesOf(data, t.id), trackW)));
    };

    // --- page -----------------------------------------------------------------------

    const chartHost = div({class: "app-scroll relative flex-1 min-h-0 min-w-0 overflow-auto", "data-testid": "state-chart"}, chart);
    new ResizeObserver(([entry]) => {
        const {width, height} = entry.contentRect;
        if (Math.abs(width - box.rawVal.w) > 4 || Math.abs(height - box.rawVal.h) > 4) box.val = {w: width, h: height};
    }).observe(chartHost);

    const toneKey = (tone, text) => span({class: "inline-flex items-center gap-1.5"},
        span({class: "st-dot", "data-tone": tone, style: "--st-accent:#8791a1"}), text);

    const legend = () => div({class: "flex flex-none flex-wrap items-center gap-x-3 gap-y-1 border-t border-gray-800 px-3 py-1.5 text-[11px] text-gray-500 slate:border-line graphite:border-line"},
        toneKey("main", "reconciling, latest"),
        toneKey("soft", "not reconciling: history, unreferenced, finalised, disabled, unused"),
        toneKey("bad", "deleted"),
        toneKey("off", "evicted"),
        div({class: "flex-1"}),
        span(() => scale.val === "log"
            ? "Log scale: the parts of a bar keep their shares of the row."
            : "Bar length is the row count, against the largest table of the tree."));

    const forbidden = van.derive(() => !isAdmin());

    const strip = tabStrip({label: "State"},
        tabButton({id: BREAKDOWN, activeTab, title: "Breakdown", testid: `state-tab-${BREAKDOWN}`}),
        tabButton({id: REPLICATION, activeTab, title: "Replication", testid: `state-tab-${REPLICATION}`, trailing: replicationDot()}));
    const tabs = div({class: "flex h-full min-h-0 flex-col"},
        strip,
        div({class: "page-body"},
            tabPanel(activeTab, BREAKDOWN, div({class: "flex h-full min-h-0 flex-col"}, () => header(), toolbar(), chartHost, legend())),
            tabPanel(activeTab, REPLICATION, replicationPanel({shown: () => !forbidden.val && activeTab.val === REPLICATION}))));

    const page = div({class: "page", "data-testid": "state-page"},
        () => forbidden.val
            ? div({class: "flex flex-col gap-1 px-4 py-6", "data-testid": "state-forbidden"},
                p({class: "text-sm text-gray-300"}, "The State page is for cluster admins."),
                p({class: "text-xs text-gray-500"}, "It counts every entity of the core and reported trees, so it needs a scope of the whole cluster."))
            : tabs);

    const tick = setInterval(() => {
        if (!page.isConnected) { clearInterval(tick); return; }
        now.val = Date.now();
    }, 1000);

    return page;
}
