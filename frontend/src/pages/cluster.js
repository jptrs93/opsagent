// The Nodes page: a tab strip in the Users & access style with Nodes (a dense
// table and a right-hand inspector for the selected node), Space policies
// (which nodes may run which spaces), Profiles (the configuration of the
// machines of the nodes that reference one) and Enrollments (the requests of
// machines that wait for an answer, and the node invites whose link a machine
// follows to request). The fixture in fixtures/nodes-redesign mounts this page over an
// in-memory node API.
import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {NODE, NODE_INVITE} from "../state/tree.js";
import {acceptEnrollment, rejectEnrollment, revokeLink, update, write} from "../state/write.js";
import {inlineEditableInput} from "../components/inlineEditableInput.js";
import {evictNodeOverlay, pinnedUserDeployments} from "../components/evictNodeOverlay.js";
import {nodeSoftwareOverlay} from "../components/nodeSoftwareOverlay.js";
import {confirmOverlay, nodeInviteOverlay} from "../components/nodeInviteOverlay.js";
import {tabButton, tabPanel, tabStrip} from "../components/tabs.js";
import {deploymentsS, deploymentsStreamS, enrollmentsS, machinesS, nodeAccessPoliciesS, nodeInvitesS, nodeProfilesS, systemConfigS, spacesS, plainValueRefsS} from "../state/deployments.js";
import {profileState} from "../lib/nodeProfiles.js";
import {nodeProfileEditor, nodeProfilesPage} from "./nodeProfiles.js";
import {nvidiaLine, softwareLine} from "../lib/nodeSoftware.js";
import {reservationLines, reservedOn} from "../lib/nodeCapacity.js";
import {accountS} from "../state/account.js";
import {allowedSpaceNames, runsEverySpace} from "../lib/nodeSpaces.js";
import {dataDiskUsage, extraDiskUsages, latestByNode, usageTone} from "../lib/nodeMetrics.js";
import {formatValue} from "../components/lineChart.js";
import {nodeAccessPoliciesPage} from "./nodeAccessPolicies.js";
import {dialAddress, NODE_ENROLLMENT_REQUESTED, nodeInviteLink, nodeInviteToken, secondaryInstallCommand} from "../lib/nodeInvites.js";
import {copyAction, denseTable, emptyRow, rowAction, rowActions, sectionButton, sectionHead, statusCell, tdCell, thCell} from "../components/accessTable.js";
import {inviteStatus, inviteUses} from "../lib/userLinks.js";
import {absoluteTime, asDate, formatDateTime, formatHistoryTime, relativeTime} from "../lib/date.js";
import {authorDisplayName} from "../lib/users.js";
import {checkIcon, closeIcon, copyIcon, editIcon, plusIcon, searchIcon} from "../lib/icons.js";

const MEMBER_NORMAL = 4, MEMBER_DRAINING = 6, MEMBER_EVICTED = 8;

const {button, col, colgroup, div, input, option, p, select, span, table, tbody, td, th, thead, tr} = van.tags;

const NODES = "nodes";
const ACCESS = "access";
const ENROLLMENTS = "enrollments";
const PROFILES = "profiles";
const INSPECTOR_MIN = 260;
const INSPECTOR_MAX = 560;
const NODE_METRICS_STALE_MS = 10_000;
const NODE_COLUMN_WIDTHS = [14, 10, 13, 10, 7, 7, 7, 13, 9, 10];
const NODE_COLUMN_WIDTHS_BESIDE_INSPECTOR = [16, 11, 14, 11, 6, 8, 8, 11, 6, 9];

// --- formatting ---------------------------------------------------------------

// One item shows as itself; more collapse to a count so the row stays one
// line. The full list rides on the cell's title.
const listSummary = (items, noun) => {
    const list = items || [];
    if (list.length === 0) return "-";
    if (list.length === 1) return list[0];
    return `${list.length} ${noun}`;
};

const spacesSummary = (machine) => {
    const names = allowedSpaceNames(machine, spacesS.val);
    if (runsEverySpace(machine, spacesS.val)) return "all";
    if (names.length === 1) return names[0];
    return names.length === 0 ? "-" : `${names.length} spaces`;
};

const runtimeSummary = (versions) => (versions || "").replace(", ", " · ") || "-";
const agentFailureLine = (machine) => machine.agentFailure != null ? `Failed to install ${machine.agentWanted}: ${machine.agentFailure}` : "";
const proxyFailureLine = (machine) => machine.proxyFailure != null ? `Proxy: ${machine.proxyFailure}` : "";

const hostAddressesSummary = (machine) =>
    span({title: (machine.hostAddresses || []).join("\n") || "No host addresses reported"}, listSummary(machine.hostAddresses, "addresses"));

const bytes = (v) => formatValue(v, "bytes");
const pct = (v) => `${Math.round(v)}%`;

const diskSummary = (usage) => `${pct(usage.usedPct)} of ${bytes(usage.total)}`;
const diskDetail = (usage) => `${bytes(usage.used)} used of ${bytes(usage.total)} · ${bytes(usage.avail)} available`;

const nodeState = (machine) => machine.evicted ? "evicted" : machine.connected ? "connected" : "disconnected";

const statusDot = (machine) => span({
    class: `inline-block h-1.5 w-1.5 flex-none rounded-full ${
        machine.evicted ? "bg-gray-600" : machine.connected ? "bg-green-400" : "bg-red-400"}`,
});

const statusText = (machine) => span(
    {class: "cluster-tone", "data-tone": machine.evicted ? "off" : machine.connected ? "ok" : "error"},
    nodeState(machine));

// In the table the draining word replaces the connection word rather than
// sitting beside it, so the cell stays one line when the inspector narrows
// the table; the dot still carries the connection state.
const compactStatus = (machine) => machine.draining
    ? span({class: "cluster-tone", "data-tone": "warn", title: `${nodeState(machine)}, draining`, "data-testid": "node-draining-badge"}, "draining")
    : statusText(machine);

const drainingTag = () => span(
    {class: "flex-none rounded bg-amber-500/15 px-1 py-px text-[10px] font-medium uppercase tracking-wide text-amber-300 graphite:bg-[#d8b36a]/10 graphite:text-[#d8b36a]", "data-testid": "node-draining-badge"},
    "draining");

const roleTag = (machine) => machine.isPrimary
    ? span({class: "flex-none rounded bg-blue-500/15 px-1 py-px text-[10px] font-medium uppercase tracking-wide text-blue-300 graphite:bg-white/[0.06] graphite:text-gray-400"}, "primary")
    : "";

// --- page ---------------------------------------------------------------------

export function clusterPage() {
    const activeTab = van.state(NODES);
    const search = van.state("");
    const showEvicted = van.state(false);
    const selectedId = van.state(null);
    const inspectorWidth = van.state(340);
    const overlay = van.state(null);

    const nodeMetrics = van.state({status: "loading", byNode: new Map(), error: ""});
    let nodeMetricsAt = 0;
    const loadNodeMetrics = async () => {
        nodeMetricsAt = Date.now();
        try {
            const resp = await capi.postV1MetricsNodesLatest({});
            nodeMetrics.val = {status: "loaded", byNode: latestByNode(resp), error: ""};
        } catch (e) {
            nodeMetrics.val = {status: "error", byNode: nodeMetrics.val.byNode, error: e?.message || "Loading node metrics failed"};
        }
    };
    van.derive(() => {
        if (activeTab.val === NODES && Date.now() - nodeMetricsAt > NODE_METRICS_STALE_MS) void loadNodeMetrics();
    });
    const nodeSample = (machine) => nodeMetrics.val.byNode.get(Number(machine.id))?.sample;

    const liveNodes = () => machinesS.val.filter((m) => !m.evicted);
    const evictedNodes = () => machinesS.val.filter((m) => m.evicted);
    const pendingEnrollments = () => enrollmentsS.val.filter((e) => e.status === NODE_ENROLLMENT_REQUESTED);

    const sortedNodes = () => {
        const q = search.val.trim().toLowerCase();
        const matches = (m) => !q || [m.name, m.identifier, ...(m.addresses || []), ...(m.hostAddresses || []), nodeState(m)]
            .some((v) => String(v || "").toLowerCase().includes(q));
        const live = liveNodes().filter(matches).sort((a, b) => {
            if (a.isPrimary !== b.isPrimary) return a.isPrimary ? -1 : 1;
            return a.name.localeCompare(b.name);
        });
        const evicted = showEvicted.val ? evictedNodes().filter(matches).sort((a, b) => b.eventTime - a.eventTime) : [];
        return [...live, ...evicted];
    };

    const selectedMachine = () => machinesS.val.find((m) => m.id === selectedId.val) || null;

    // --- shared pieces ----------------------------------------------------------

    const headerRow = (...labels) => thead(tr(
        {class: "cluster-head-row"},
        ...labels.map(([text, cls]) => th({
            class: `cluster-th col-head classic:text-[10px] ${cls || ""}`,
        }, text)),
    ));

    const emptyLine = (text) => p({class: "px-3 py-3 text-sm text-gray-400"}, text);

    const searchBox = (state, placeholder) => div({class: "relative"},
        searchIcon({class: "pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-gray-500"}),
        input({
            class: "text-input search-input search-input-iconed toolbar-input",
            type: "search",
            placeholder,
            "aria-label": placeholder,
            value: state,
            oninput: (e) => { state.val = e.target.value; },
        }));

    const toolbar = (...children) => div(
        {class: "page-toolbar cluster-toolbar gap-2 classic:py-2"},
        ...children,
    );

    const toggleButton = (text, state, attrs = {}) => button({
        type: "button",
        class: () => `toolbar-button ${state.val ? "border-gray-400 bg-white/5 text-gray-100" : ""}`,
        "aria-pressed": () => String(state.val),
        onclick: () => { state.val = !state.val; },
        ...attrs,
    }, text);

    const copyButton = (text, {label = "Copy", small = false} = {}) => {
        const copied = van.state(false);
        return button({
            type: "button",
            title: label,
            "aria-label": label,
            class: small
                ? "inline-flex h-5 w-5 flex-none items-center justify-center rounded text-gray-500 hover:bg-white/10 hover:text-gray-100 cursor-pointer"
                : "cluster-btn inline-flex items-center gap-1 px-2 py-0.5",
            disabled: () => !text(),
            onclick: async () => {
                const value = text();
                if (!value) return;
                await navigator.clipboard.writeText(value);
                copied.val = true;
                setTimeout(() => { copied.val = false; }, 1600);
            },
        }, () => small
            ? (copied.val ? checkIcon({class: "h-3 w-3 text-green-400"}) : copyIcon({class: "h-3 w-3"}))
            : span(copied.val ? "Copied" : label));
    };

    // --- nodes tab ------------------------------------------------------------

    const diskCell = (machine) => {
        if (machine.evicted) return span("-");
        const metrics = nodeMetrics.val;
        const usage = dataDiskUsage(nodeSample(machine));
        if (usage) {
            return span({
                class: "cluster-tone tabular-nums", "data-tone": usageTone(usage.usedPct), "data-testid": "node-disk", "data-state": "loaded",
                title: `Data filesystem: ${diskDetail(usage)}`,
            }, selectedId.val === null ? diskSummary(usage) : pct(usage.usedPct));
        }
        if (metrics.status === "loading") {
            return span({class: "text-gray-500", "data-testid": "node-disk", "data-state": "loading", "aria-busy": "true", title: "Loading disk usage"}, "…");
        }
        return span({
            class: "text-gray-500", "data-testid": "node-disk", "data-state": "empty",
            title: metrics.error || (machine.connected || machine.isPrimary ? "No disk usage reported yet" : "The node is not connected"),
        }, "-");
    };

    const nodeRow = (machine) => {
        const selected = () => selectedId.val === machine.id;
        const muted = machine.evicted;
        const cell = (cls, ...children) => td({class: `truncate py-1 pr-3 ${cls}`}, ...children);
        const versionCell = (part, line, failure, testid) => cell(
            `font-mono ${failure ? "text-red-400" : `text-gray-400 ${muted ? "" : "slate:text-[#5fcfc0] graphite:text-gray-300"}`}`,
            span({title: [`${part} ${line}`, failure].filter(Boolean).join("\n"), "data-testid": testid}, machine.evicted ? "-" : line));
        return tr(
            {
                class: () => `data-row cursor-pointer align-middle classic:border-gray-800/80 classic:last:border-0 ${
                    selected() ? "bg-white/5" : "classic:hover:bg-white/3"} ${muted ? "text-gray-500" : ""}`,
                tabindex: 0,
                "aria-selected": () => String(selected()),
                "data-testid": `machine-row-${machine.identifier}`,
                onclick: () => { selectedId.val = selected() ? null : machine.id; },
                onkeydown: (e) => {
                    if (e.key === "Enter" || e.key === " ") { e.preventDefault(); selectedId.val = machine.id; }
                },
            },
            td({class: () => `truncate py-1 pl-3 pr-3 ${selected() ? "shadow-[inset_2px_0_0_var(--color-brand)]" : ""}`},
                div({class: "flex min-w-0 items-center gap-1.5"},
                    span({class: `truncate font-mono ${muted ? "text-gray-500" : "text-gray-100"}`, title: machine.identifier, "data-testid": "node-name"}, machine.name || machine.identifier),
                    roleTag(machine))),
            cell("", div({class: "flex min-w-0 items-center gap-1.5"}, statusDot(machine), compactStatus(machine))),
            cell("font-mono text-gray-300", span({title: (machine.addresses || []).join("\n")}, listSummary(machine.addresses, "addresses"))),
            cell("font-mono text-gray-300", div({"data-testid": "node-host-addresses"}, hostAddressesSummary(machine))),
            cell("text-gray-300", span({title: allowedSpaceNames(machine, spacesS.val).join(", ")}, machine.evicted ? "-" : spacesSummary(machine))),
            versionCell("Agent", softwareLine(machine.agentVersion, machine.agentWanted), agentFailureLine(machine), "node-version"),
            versionCell("Proxy", softwareLine(machine.netVersion, machine.netWanted), proxyFailureLine(machine), "node-proxy-version"),
            cell("font-mono text-gray-400", span({title: machine.runtimeVersions || "", "data-testid": "node-runtime-versions"}, runtimeSummary(machine.runtimeVersions))),
            cell("text-gray-300", () => diskCell(machine)),
            cell("text-gray-400 tabular-nums", span({title: machine.evicted ? absoluteTime(machine.eventTime) : absoluteTime(machine.connectedAt)},
                machine.isPrimary ? "-" : machine.evicted ? `evicted ${relativeTime(machine.eventTime)}` : machine.connected ? relativeTime(machine.connectedAt) : "-")),
        );
    };

    const nodesTable = () => {
        const rows = sortedNodes();
        if (!rows.length) return emptyLine(search.val.trim() ? "No nodes match your search." : "No nodes found.");
        return table({class: "w-full table-fixed text-[13px]"},
            colgroup(...NODE_COLUMN_WIDTHS.map((wide, i) => col({
                style: () => `width:${selectedId.val === null ? wide : NODE_COLUMN_WIDTHS_BESIDE_INSPECTOR[i]}%`,
            }))),
            headerRow(["Node", "pl-3"], ["Status"], ["Address"], ["Host addresses"], ["Spaces"], ["Agent"], ["Proxy"], ["Runtime"], ["Disk"], ["Connected"]),
            tbody(...rows.map(nodeRow)));
    };

    // --- inspector --------------------------------------------------------------

    const kvRow = (key, ...value) => div({class: "flex flex-col gap-0.5 px-3 py-1.5"},
        span({class: "col-head classic:text-[10px]"}, key),
        div({class: "min-w-0 text-xs text-gray-200"}, ...value));

    const monoValue = (value, {copy = true} = {}) => div({class: "flex items-start gap-1"},
        span({class: "min-w-0 break-all font-mono text-gray-200"}, value || "-"),
        copy && value ? copyButton(() => value, {label: "Copy", small: true}) : "");

    const monoList = (items, empty) => (items || []).length
        ? div({class: "flex flex-col gap-0.5"}, ...items.map((item) => monoValue(item)))
        : span({class: "text-gray-500"}, empty);

    const nameEditor = (machine) => {
        const originalName = van.state(machine.name || "");
        const name = van.state(machine.name || "");
        const saving = van.state(false);
        const error = van.state("");
        const rename = async () => {
            const next = name.val.trim();
            if (!next || saving.val) return;
            if (next === originalName.val) { name.val = originalName.val; return; }
            saving.val = true;
            error.val = "";
            try {
                await write(update(NODE, machine.id, node => { node.operator.name = next; }));
                originalName.val = next;
            } catch (e) {
                error.val = e.message || "Failed to rename node";
            } finally {
                saving.val = false;
            }
        };
        return div({class: "flex min-w-0 flex-col gap-0.5"},
            inlineEditableInput({
                value: name,
                dirty: () => name.val !== originalName.val,
                valid: () => Boolean(name.val.trim()),
                disabled: saving,
                oninput: (e) => { name.val = e.target.value; },
                onSave: rename,
                onDiscard: () => { name.val = originalName.val; },
                inputClass: "w-full min-w-0 bg-transparent px-1.5 py-0.5 -mx-1.5 rounded border border-transparent hover:border-gray-700 focus:border-brand focus:outline-none font-mono text-sm font-medium text-white",
                ariaLabel: `Node name for ${machine.identifier}`,
                saveAriaLabel: `Save node name ${machine.identifier}`,
                discardAriaLabel: `Discard node name change for ${machine.identifier}`,
            }),
            () => error.val ? p({class: "text-xs text-red-400"}, error.val) : "");
    };

    const spacesField = (machine) => {
        const names = allowedSpaceNames(machine, spacesS.val);
        return div({class: "flex flex-col gap-1"},
            div({class: "flex flex-wrap items-center gap-1", "data-testid": "node-inspector-spaces"},
                ...(runsEverySpace(machine, spacesS.val) ? [span({class: "text-gray-300"}, "all spaces")]
                    : names.length ? names.map((n) => span({class: "cluster-chip"}, n))
                        : [span({class: "text-gray-500"}, "none")])),
            p({class: "text-[11px] text-gray-500"},
                "Spaces whose deployments this node may run, as the ",
                button({
                    type: "button",
                    class: "text-brand hover:text-blue-300 hover:underline cursor-pointer",
                    "data-testid": "node-inspector-access-policies",
                    onclick: () => { activeTab.val = ACCESS; },
                }, "space policies"),
                " decide."));
    };

    const usageLine = (label, usage, testId) => div({class: "flex flex-col gap-0.5", "data-testid": testId},
        label,
        span({class: "tabular-nums"},
            span({class: "cluster-tone", "data-tone": usageTone(usage.usedPct)}, pct(usage.usedPct)),
            span({class: "text-gray-300"}, ` · ${diskDetail(usage)}`)));

    const diskField = (machine) => {
        const metrics = nodeMetrics.val;
        const sample = nodeSample(machine);
        const data = dataDiskUsage(sample);
        if (!data) {
            return span({class: "text-gray-500", "data-testid": "node-inspector-disk-empty"},
                metrics.status === "loading" ? "Loading…" : metrics.error || (machine.connected || machine.isPrimary ? "Not reported yet" : "Not connected"));
        }
        return div({class: "flex flex-col gap-1.5"},
            usageLine(span({class: "text-gray-400"}, "Data filesystem"), data, "node-inspector-disk-data"),
            ...extraDiskUsages(sample).map((fs) => usageLine(span({class: "break-all font-mono text-gray-400"}, fs.mount), fs, "node-inspector-disk-extra")));
    };

    const gpusField = (machine) => {
        const holders = reservedOn(machine.id, deploymentsS.val).holders;
        return div({class: "flex flex-col gap-0.5", "data-testid": "node-inspector-gpus"},
            ...machine.gpus.map((gpu) => {
                const holder = holders.get(gpu.id);
                return div({class: "flex flex-col", title: gpu.id},
                    span(gpu.label),
                    holder
                        ? span({class: "text-[11px] text-gray-400", "data-testid": "node-inspector-gpu-holder"}, `held by ${holder.deployment} #${holder.instanceId}`)
                        : "");
            }));
    };

    const reservedField = (machine) => {
        const reserved = reservedOn(machine.id, deploymentsS.val);
        return div({class: "flex flex-col gap-0.5", "data-testid": "node-inspector-reserved"},
            ...reservationLines(machine.capacity, reserved).map((line) => div(
                {class: "flex items-baseline gap-2 tabular-nums", "data-testid": `node-inspector-reserved-${line.key}`},
                span({class: "w-14 flex-none text-gray-400"}, line.label),
                line.over
                    ? span({class: "cluster-tone", "data-tone": "warn", title: "More is reserved than this node can place"}, line.text)
                    : span(line.text))),
            p({class: "pt-1 text-[11px] text-gray-500"},
                "What the instances on this node reserve, of what can be reserved: its memory less 5% (no less than 500 MiB, no more than 8 GiB), every CPU and every GPU.",
                accountS.val?.clusterAdmin ? "" : " Counts the deployments you can see.",
                reserved.unknown ? ` ${reserved.unknown} ${reserved.unknown === 1 ? "instance runs" : "instances run"} a version this page does not hold and ${reserved.unknown === 1 ? "is" : "are"} not counted.` : ""));
    };

    const actionsRow = (machine) => {
        const busy = van.state(false);
        const error = van.state("");
        const toggleDrain = async () => {
            if (busy.val) return;
            busy.val = true;
            error.val = "";
            try {
                await write(update(NODE, machine.id, node => { node.status = machine.draining ? MEMBER_NORMAL : MEMBER_DRAINING; }));
            } catch (e) {
                error.val = e?.message || "Updating node failed.";
            } finally {
                busy.val = false;
            }
        };
        const openEvict = () => {
            overlay.val = evictNodeOverlay({
                machine,
                pinned: pinnedUserDeployments(deploymentsS.val, machine.id),
                evict: () => write(update(NODE, machine.id, node => { node.status = MEMBER_EVICTED; })),
                close: () => { overlay.val = null; },
            });
        };
        return div({class: "flex flex-col gap-1.5 border-t border-gray-800 px-3 py-2.5 slate:border-line graphite:border-line"},
            div({class: "flex items-center gap-2"},
                button({
                    type: "button", disabled: busy,
                    class: "cluster-btn",
                    "data-testid": `node-drain-${machine.identifier}`,
                    title: machine.draining ? "Allow new deployments on this node again" : "Stop placing new deployments on this node",
                    onclick: toggleDrain,
                }, machine.draining ? "Undrain" : "Drain"),
                div({class: "flex-1"}),
                button({
                    type: "button", disabled: busy,
                    class: "cluster-btn cluster-btn-danger",
                    "data-testid": `node-evict-${machine.identifier}`,
                    title: "Permanently remove this node from the cluster",
                    onclick: openEvict,
                }, "Evict")),
            () => error.val ? p({class: "text-xs text-red-400"}, error.val) : "");
    };

    const profileField = (machine) => {
        const busy = van.state(false);
        const error = van.state("");
        const choose = async (value) => {
            busy.val = true;
            error.val = "";
            try {
                await write(update(NODE, machine.id, node => {
                    if (value) node.profile = value;
                    else delete node.profile;
                }));
            } catch (e) {
                error.val = e?.message || "Updating node failed.";
            } finally {
                busy.val = false;
            }
        };
        const current = profileState(machine, nodeProfilesS.val);
        const tone = {applied: "ok", failed: "error", missing: "warn", applying: "warn", removing: "warn"}[current.state] || "off";
        const profiles = nodeProfilesS.val || [];
        return div({class: "flex flex-col gap-1"},
            profiles.length ? select({
                class: "dep-field h-7 rounded-sm border border-gray-700 px-1.5 text-xs text-gray-100",
                "data-testid": "node-inspector-profile",
                disabled: busy,
                onchange: (e) => choose(Number(e.target.value)),
            },
                option({value: "0", selected: !machine.profileId}, "No profile"),
                ...profiles.map((profile) => option({value: String(profile.id), selected: Number(profile.id) === Number(machine.profileId)}, profile.name))) : "",
            span({class: "cluster-tone whitespace-normal break-words text-xs", "data-tone": tone, "data-testid": "node-inspector-profile-state"}, current.text),
            () => error.val ? p({class: "text-[11px] text-red-400"}, error.val) : "");
    };

    const inspectorBody = (machine) => {
        const header = div({class: "flex flex-col gap-1 border-b border-gray-800 px-3 pb-2.5 pt-3 pr-8 slate:border-line graphite:border-line"},
            machine.evicted
                ? span({class: "font-mono text-sm font-medium text-gray-400"}, machine.name || machine.identifier)
                : nameEditor(machine),
            div({class: "flex items-center gap-1.5 text-xs"},
                statusDot(machine), statusText(machine),
                machine.draining ? drainingTag() : "",
                roleTag(machine),
                machine.isPrimary ? "" : span({class: "text-gray-500"}, "secondary")));

        if (machine.evicted) {
            return [header,
                div({class: "app-scroll flex-1 min-h-0 overflow-y-auto py-1"},
                    kvRow("Identifier", monoValue(machine.identifier)),
                    kvRow("Evicted", span({title: absoluteTime(machine.eventTime)}, formatDateTime(asDate(machine.eventTime), "-"))),
                    p({class: "px-3 py-2 text-xs text-gray-500"}, "This node has been removed from the cluster and wiped. Its identifier stays listed so it cannot be re-enrolled by mistake."))];
        }

        return [header,
            div({class: "app-scroll flex-1 min-h-0 overflow-y-auto py-1"},
                kvRow("Identifier", monoValue(machine.identifier)),
                kvRow("Connected since", machine.isPrimary
                    ? span({class: "text-gray-500"}, "always (primary)")
                    : machine.connected
                        ? span({title: absoluteTime(machine.connectedAt)}, `${formatDateTime(asDate(machine.connectedAt), "-")} · ${relativeTime(machine.connectedAt)}`)
                        : span({class: "cluster-tone", "data-tone": "error"}, machine.connectedAt ? `last seen ${relativeTime(machine.connectedAt)}` : "never connected")),
                kvRow("Enrolled", span({title: absoluteTime(machine.enrolledAt)}, formatDateTime(asDate(machine.enrolledAt), "-"))),
                kvRow("Cluster address", monoList(machine.addresses, "No underlay address reported")),
                kvRow("Host addresses", div({"data-testid": "node-inspector-host-addresses"},
                    monoList(machine.hostAddresses, "No host addresses reported")),
                    p({class: "pt-1 text-[11px] text-gray-500"}, "Addresses an ingress listen selector can publish on.")),
                kvRow("Transport key", machine.wgPublicKey ? monoValue(machine.wgPublicKey) : span({class: "text-gray-500"}, "No WireGuard key registered")),
                kvRow("Machine", machine.capacitySummary
                    ? span({class: "tabular-nums", "data-testid": "node-inspector-machine"}, machine.capacitySummary)
                    : span({class: "text-gray-500", "data-testid": "node-inspector-machine"}, "Not reported")),
                kvRow("GPUs", (machine.gpus || []).length
                    ? div(() => gpusField(machine))
                    : span({class: "text-gray-500", "data-testid": "node-inspector-gpus"}, machine.capacitySummary ? "None" : "Not reported")),
                kvRow("Reserved", machine.capacity
                    ? div(() => reservedField(machine))
                    : span({class: "text-gray-500", "data-testid": "node-inspector-reserved"}, "Not reported")),
                kvRow("Agent", span({class: "font-mono", "data-testid": "node-inspector-agent"}, softwareLine(machine.agentVersion, machine.agentWanted)),
                    machine.agentFailure != null
                        ? p({class: "pt-1 text-[11px] text-red-400", "data-testid": "node-inspector-agent-failure"},
                            `Failed to install ${machine.agentWanted}: ${machine.agentFailure}`)
                        : ""),
                kvRow("Proxy", span({class: "font-mono", "data-testid": "node-inspector-proxy"}, softwareLine(machine.netVersion, machine.netWanted)),
                    machine.proxyFailure != null
                        ? p({class: "pt-1 text-[11px] text-red-400", "data-testid": "node-inspector-proxy-failure"}, machine.proxyFailure)
                        : ""),
                kvRow("Profile", profileField(machine)),
                kvRow("Runtime", machine.runtimeVersions
                    ? span({class: "font-mono"}, machine.runtimeVersions)
                    : span({class: "text-gray-500"}, "Not reported")),
                nvidiaLine(machine.nvidiaDriverVersion, machine.nvidiaToolkitVersion)
                    ? kvRow("NVIDIA", span({class: "font-mono", "data-testid": "node-inspector-nvidia"}, nvidiaLine(machine.nvidiaDriverVersion, machine.nvidiaToolkitVersion)))
                    : "",
                kvRow("Disk usage", div({"data-testid": "node-inspector-disk"}, () => diskField(machine)),
                    p({class: "pt-1 text-[11px] text-gray-500"}, "The filesystem that holds the OpenDeploy data, then any other filesystem an OpenDeploy directory sits on.")),
                kvRow("Spaces", spacesField(machine))),
            machine.isPrimary ? "" : actionsRow(machine)];
    };

    const startInspectorResize = (e) => {
        e.preventDefault();
        const startX = e.clientX;
        const startW = inspectorWidth.val;
        document.body.classList.add("resizing");
        const move = (ev) => {
            inspectorWidth.val = Math.min(INSPECTOR_MAX, Math.max(INSPECTOR_MIN, startW + (startX - ev.clientX)));
        };
        const up = () => {
            document.body.classList.remove("resizing");
            window.removeEventListener("mousemove", move);
            window.removeEventListener("mouseup", up);
        };
        window.addEventListener("mousemove", move);
        window.addEventListener("mouseup", up);
    };

    const inspector = () => div(
        {class: "relative flex flex-none flex-col border-l border-gray-700 bg-gray-950/35 slate:border-line slate:bg-transparent graphite:border-line graphite:bg-transparent", style: () => `width:${inspectorWidth.val}px`, "data-testid": "node-inspector"},
        span({
            class: "vgrip", tabindex: "0", role: "separator", "aria-orientation": "vertical", "aria-label": "Resize details pane",
            onmousedown: startInspectorResize,
            onkeydown: (e) => {
                if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
                e.preventDefault();
                const step = e.shiftKey ? 48 : 16;
                inspectorWidth.val = Math.min(INSPECTOR_MAX, Math.max(INSPECTOR_MIN, inspectorWidth.val + (e.key === "ArrowLeft" ? step : -step)));
            },
        }),
        button({
            type: "button", "aria-label": "Close details",
            class: "absolute right-1.5 top-1.5 z-[6] inline-flex h-6 w-6 items-center justify-center rounded text-gray-500 hover:bg-white/10 hover:text-gray-100 cursor-pointer",
            onclick: () => { selectedId.val = null; },
        }, closeIcon({class: "h-3.5 w-3.5"})),
        () => {
            const machine = selectedMachine();
            return machine
                ? div({class: "contents"}, ...inspectorBody(machine))
                : div({class: "px-3 py-6 text-xs text-gray-500"}, "Select a node to see its details.");
        },
    );

    const nodesPanel = div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "nodes-tab-panel"},
        toolbar(
            searchBox(search, "Search nodes"),
            div({class: "flex-1"}),
            button({
                type: "button", "data-testid": "node-software-open",
                class: "toolbar-button",
                title: "Move the agent and the proxy of the nodes to a release",
                onclick: () => { overlay.val = nodeSoftwareOverlay(closeOverlay); },
            }, "Upgrade"),
            () => evictedNodes().length
                ? toggleButton(`Evicted (${evictedNodes().length})`, showEvicted, {title: "Show nodes removed from the cluster"})
                : ""),
        div({class: "flex flex-1 min-h-0 min-w-0"},
            div({class: "app-scroll relative flex-1 min-h-0 min-w-0 overflow-y-auto"},
                () => deploymentsStreamS.val.status !== "connected" && machinesS.val.length === 0
                    ? p({class: "px-3 py-3 text-gray-400"}, "Loading...")
                    : nodesTable()),
            () => selectedId.val !== null ? inspector() : ""),
    );

    // --- enrollments tab ------------------------------------------------------

    const closeOverlay = () => { overlay.val = null; };
    const inviteName = (invite) => invite?.label || `invite ${invite?.id}`;
    const inviteOf = (id) => nodeInvitesS.val.find((invite) => Number(invite.id) === Number(id));

    const enrollmentNameDrafts = new Map();
    const enrollmentRow = (req) => {
        const nodeName = van.state(enrollmentNameDrafts.get(req.id) ?? `node-${req.id}`);
        const accepting = van.state(false);
        const rowError = van.state(null);
        const accept = async () => {
            const name = nodeName.val.trim();
            if (!name) { rowError.val = "Node name is required"; return; }
            accepting.val = true;
            rowError.val = null;
            try {
                await acceptEnrollment(req.id, name);
                enrollmentNameDrafts.delete(req.id);
            } catch (e) {
                rowError.val = e.message;
            } finally {
                accepting.val = false;
            }
        };
        const reject = () => {
            overlay.val = confirmOverlay({
                title: `Reject request #${req.id}`,
                body: `Reject the request of the machine ${req.requestingMachineId}? The machine stops asking, and a later request with the same key is refused. The invite keeps the request counted.`,
                confirmLabel: "Reject",
                testid: "enrollment-reject-overlay",
                onConfirm: async () => {
                    await rejectEnrollment(req.id);
                    enrollmentNameDrafts.delete(req.id);
                },
                onClose: closeOverlay,
            });
        };
        const invite = inviteOf(req.invite);
        return tr(
            {class: "access-tr access-tr-pending", "data-testid": `enrollment-request-${req.id}`},
            tdCell("whitespace-nowrap",
                span({class: "text-gray-300"}, `#${req.id}`),
                span({class: "ml-2 inline-block max-w-[11rem] truncate align-bottom font-mono text-gray-500", title: req.requestingMachineId}, req.requestingMachineId)),
            tdCell("whitespace-nowrap font-mono text-gray-500", span({title: [req.underlayAddress, ...req.hostAddresses].filter(Boolean).join(", ")},
                req.requestingIpAddress || req.underlayAddress || "unknown")),
            tdCell("whitespace-nowrap font-mono text-gray-400", req.agentVersion || span({class: "text-gray-600"}, "—")),
            tdCell("whitespace-nowrap text-gray-400", span({"data-testid": `enrollment-invite-${req.id}`},
                req.invite ? (invite ? inviteName(invite) : `invite ${req.invite}`) : "—")),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", span({title: absoluteTime(req.createdAt)}, relativeTime(req.createdAt))),
            tdCell("w-px",
                rowActions(
                    () => rowError.val ? span({class: "whitespace-nowrap text-[11px] text-red-400"}, rowError.val) : "",
                    span({class: "whitespace-nowrap text-[11px] text-gray-500"}, "Accept as"),
                    input({
                        "data-testid": "enrollment-node-name-input",
                        class: "access-row-input w-36",
                        value: nodeName,
                        "aria-label": `Name for enrollment request ${req.id}`,
                        oninput: (e) => { nodeName.val = e.target.value; enrollmentNameDrafts.set(req.id, e.target.value); },
                        onkeydown: (e) => { if (e.key === "Enter") accept(); },
                    }),
                    rowAction({
                        label: () => accepting.val ? "Accepting..." : "Accept",
                        name: `Accept request ${req.id}`,
                        title: "Accept this request and make the machine a member under this name",
                        tone: "access-action-primary",
                        disabled: () => accepting.val,
                        testid: "enrollment-accept-button",
                        onclick: accept,
                    }),
                    rowAction({
                        label: "Reject",
                        name: `Reject request ${req.id}`,
                        tone: "access-action-danger",
                        disabled: () => accepting.val,
                        testid: "enrollment-reject-button",
                        onclick: reject,
                    }))),
        );
    };

    const clusterDialAddress = () => dialAddress(resolveStringSetting(systemConfigS.val?.settings?.cluster?.listen), window.location.hostname);

    const openInvite = () => {
        overlay.val = nodeInviteOverlay({clusterAddr: clusterDialAddress(), version: primaryAgentVersion(), onClose: closeOverlay});
    };

    const madeBy = (author) => authorDisplayName(author) || "—";

    // The link of a node invite carries the fingerprint of the cluster CA,
    // which is read once, when the list first holds an invite to copy. A
    // viewer who may not create a node is sent no invite.
    const clusterCa = van.state("");
    let clusterCaAsked = false;
    const askClusterCa = () => {
        if (clusterCaAsked) return;
        clusterCaAsked = true;
        capi.getV1NodeInvitesClusterCa().then(({fingerprint}) => { clusterCa.val = fingerprint; }).catch(() => {});
    };
    const inviteLink = (invite) => nodeInviteLink(window.location.origin, nodeInviteToken(invite), clusterCa.val);

    // The copies of an open invite wait for the fingerprint of the cluster
    // CA, which the link and the install command hold.
    const inviteCopies = (invite, name) => {
        if (!clusterCa.val) return span();
        const link = inviteLink(invite);
        const command = secondaryInstallCommand({clusterAddr: clusterDialAddress(), link, version: primaryAgentVersion()});
        return span({class: "flex items-center gap-1.5"},
            command ? copyAction({label: "Copy command", name: `Copy the install command of the node invite ${name}`, text: command, testid: `node-invite-copy-command-${invite.id}`}) : "",
            copyAction({label: "Copy link", name: `Copy the link of the node invite ${name}`, text: link, testid: `node-invite-copy-link-${invite.id}`}));
    };

    const inviteRow = (invite) => {
        const status = inviteStatus(invite);
        const name = inviteName(invite);
        const copies = status.open && nodeInviteToken(invite);
        if (copies) askClusterCa();
        const revoke = () => {
            overlay.val = confirmOverlay({
                title: `Revoke the node invite ${name}`,
                body: `Revoke the node invite ${name}? The link stops working. The nodes it made, and the requests that wait, are not changed.`,
                confirmLabel: "Revoke",
                testid: "node-invite-revoke-overlay",
                onConfirm: () => revokeLink(NODE_INVITE, invite.id),
                onClose: closeOverlay,
            });
        };
        return tr(
            {class: "access-tr", "data-testid": `node-invite-row-${invite.id}`},
            tdCell(`whitespace-nowrap ${invite.label ? "text-gray-300" : "text-gray-500"}`, name),
            tdCell("whitespace-nowrap text-gray-400", madeBy(invite.author)),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(invite.createdAt)),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", span({"data-testid": `node-invite-uses-${invite.id}`}, inviteUses(invite))),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(invite.expiresAt) || "never"),
            statusCell(status, span({"data-testid": `node-invite-status-${invite.id}`}, status.label)),
            tdCell("w-px",
                status.open ? rowActions(
                    copies ? () => inviteCopies(invite, name) : "",
                    rowAction({
                        label: "Revoke",
                        name: `Revoke the node invite ${name}`,
                        tone: "access-action-danger",
                        testid: `node-invite-revoke-${invite.id}`,
                        onclick: revoke,
                    })) : ""),
        );
    };

    const accessPanel = nodeAccessPoliciesPage();

    // --- the editor tabs of the profiles -------------------------------------
    // One closable tab for each profile being edited or made. Its panel stays
    // mounted while hidden, so the code survives a switch of tabs.

    const profileTabs = van.state([]);
    const panelsHost = div({class: "page-body"});
    const profileTabId = (profileId) => `profile-${profileId}`;
    let nextNewProfileTab = 1;

    const removeProfileTab = (tab) => {
        const index = profileTabs.val.indexOf(tab);
        tab.panel.remove();
        profileTabs.val = profileTabs.val.filter((item) => item !== tab);
        if (activeTab.val === tab.id) {
            const neighbour = profileTabs.val[index] || profileTabs.val[index - 1];
            activeTab.val = neighbour ? neighbour.id : PROFILES;
        }
    };

    // The close of a tab asks before dropping changed code. Cancel and a write
    // close without asking.
    const closeProfileTab = (id, {confirmDirty = true} = {}) => {
        const tab = profileTabs.val.find((item) => item.id === id);
        if (!tab) return;
        if (confirmDirty && tab.dirty.val && !window.confirm(`Discard unsaved changes to ${tab.title}?`)) return;
        removeProfileTab(tab);
    };

    const openProfileTab = (profile) => {
        const id = profile ? profileTabId(profile.id) : `profile-new-${nextNewProfileTab++}`;
        if (profileTabs.val.some((item) => item.id === id)) {
            activeTab.val = id;
            return;
        }
        const dirty = van.state(false);
        const content = nodeProfileEditor({profile, dirty, onClose: () => closeProfileTab(id, {confirmDirty: false})});
        const panel = tabPanel(activeTab, id, content);
        panelsHost.append(panel);
        profileTabs.val = [...profileTabs.val, {id, title: profile ? profile.name : "New profile", create: !profile, dirty, panel}];
        activeTab.val = id;
    };

    const profilesPanel = nodeProfilesPage({
        onEdit: openProfileTab,
        onDeleted: (profileId) => closeProfileTab(profileTabId(profileId), {confirmDirty: false}),
    });

    const enrollmentsPanel = div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "enrollments-tab-panel"},
        sectionHead("Pending requests",
            "A machine that followed a node invite waits here. Accepting a request names the node and makes it a member, and the machine then fetches its cluster certificate."),
        () => {
            const pending = pendingEnrollments();
            return div(
                {class: "app-scroll max-h-56 flex-none overflow-y-auto", "data-testid": "enrollment-request-list"},
                denseTable(
                    [thCell("Request"), thCell("IP address"), thCell("Version"), thCell("Invite"), thCell("Requested"), thCell("", "w-px")],
                    pending.length ? pending.map(enrollmentRow) : [emptyRow(6, "No pending requests")]));
        },
        sectionHead("Node invites",
            "Give the install command of an invite to each machine that is to join, and accept its request above. You can reuse the same invite for many machines. Only revoke it if you worry it has leaked.",
            "mt-5 border-t border-gray-800",
            sectionButton("New node invite", openInvite, "node-invite-open", plusIcon({class: "w-3.5 h-3.5"}))),
        () => {
            const invites = nodeInvitesS.val;
            return div(
                {class: "app-scroll flex-1 min-h-0 overflow-y-auto", "data-testid": "node-invite-list"},
                denseTable(
                    [thCell("Invite"), thCell("Created by"), thCell("Created"), thCell("Nodes requested"), thCell("Expires"), thCell("Status"), thCell("", "w-px")],
                    invites.length ? invites.map(inviteRow) : [emptyRow(7, "No node invites yet")]));
        },
    );

    // --- tab strip ------------------------------------------------------------

    const strip = tabStrip({label: "Nodes"},
        tabButton({id: NODES, activeTab, title: "Nodes", testid: `nodes-tab-${NODES}`, count: () => String(liveNodes().length)}),
        tabButton({id: ACCESS, activeTab, title: "Space policies", testid: `nodes-tab-${ACCESS}`, count: () => String(nodeAccessPoliciesS.val.length)}),
        tabButton({id: PROFILES, activeTab, title: "Profiles", testid: `nodes-tab-${PROFILES}`, count: () => String(nodeProfilesS.val.length)}),
        tabButton({id: ENROLLMENTS, activeTab, title: "Enrollments", testid: `nodes-tab-${ENROLLMENTS}`, count: () => String(pendingEnrollments().length)}),
        () => div({class: "contents"}, ...profileTabs.val.map((item) => tabButton({
            id: item.id,
            activeTab,
            title: item.title,
            testid: `nodes-tab-${item.id}`,
            icon: item.create ? plusIcon : editIcon,
            mono: !item.create,
            deep: true,
            dirty: item.dirty,
            dirtyTestid: "nodes-tab-dirty",
            onClose: () => closeProfileTab(item.id),
        }))),
    );

    van.add(panelsHost,
        tabPanel(activeTab, NODES, nodesPanel),
        tabPanel(activeTab, ACCESS, accessPanel),
        tabPanel(activeTab, PROFILES, profilesPanel),
        tabPanel(activeTab, ENROLLMENTS, enrollmentsPanel));

    return div(
        {class: "page", "data-testid": "nodes-page"},
        strip,
        panelsHost,
        () => overlay.val || "",
    );
}

// --- what the install command of a node invite is built from ----------------------

function primaryAgentVersion() {
    const primary = machinesS.val.find((machine) => machine.isPrimary);
    return primary?.agentWanted || primary?.agentVersion || "";
}

function resolveStringSetting(setting) {
    const value = setting?.value?.value;
    if (!value) return "";
    const refID = Number(value.plainValueRef?.plainValueId || 0);
    const refVersion = Number(value.plainValueRef?.version || 0);
    if (!refID || !refVersion) return (value.literal || "").trim();
    const item = (plainValueRefsS.val || []).find((ref) => Number(ref.stableId || 0) === refID && Number(ref.version || 0) === refVersion);
    return (item?.value || "").trim();
}
