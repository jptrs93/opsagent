// The Control page: the control state as the leader states it, or as this
// browser verified it from the cluster ID with a root phrase, the pending
// work of the key reconciler, the recovery copies, and signature collection
// for a decision file or a root write file. The core verifies, signs and
// submits. lib/controlState.js makes the rows.
import van from "vanjs-core";
import {api} from "../browser/index.js";
import {machinesS, spacesS} from "../state/deployments.js";
import {controlView, coverageRows, coverageSummary, COVERAGE_STATES, workGroups} from "../lib/controlState.js";
import {tabButton, tabPanel, tabStrip} from "../components/tabs.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {saveFile, signingPanel} from "../components/controlSigning.js";

const {div, input, label, p, span, table, tbody, td, th, thead, tr} = van.tags;

const STATE = "state";
const WORK = "work";
const RECOVERY = "recovery";
const SIGNATURES = "signatures";

export function controlPage() {
    const activeTab = van.state(STATE);
    const control = van.state({report: null, verified: false, error: ""});
    const fileS = van.state(null);
    const message = van.state(null);
    const checked = van.state(null);

    const phraseInput = input({
        type: "password", class: "input h-7 w-64 text-xs", autocomplete: "off", spellcheck: false,
        placeholder: "24 words", "aria-label": "Root phrase", "data-testid": "control-root-key",
    });
    const phrase = () => phraseInput.value.trim();
    const rooted = () => {
        const rootKey = phrase();
        if (!rootKey) {
            phraseInput.focus();
            throw new Error("Enter the root phrase.");
        }
        return {rootKey};
    };

    const load = async () => {
        try {
            control.val = {report: await api.controlStatus(), verified: false, error: ""};
        } catch (e) {
            control.val = {...control.val, error: e?.message || "Loading the control state failed."};
        }
    };
    void load();

    const act = (work) => async () => {
        message.val = null;
        try {
            await work();
        } catch (e) {
            message.val = {tone: "error", text: e?.message || "The request failed."};
        }
    };
    const action = (text, testid, work) => {
        const button = spinnerButton(text, act(work), "cluster-btn", "button", undefined, {base: ""});
        button.dataset.testid = testid;
        return button;
    };

    const verify = async () => {
        control.val = {report: await api.verifyControl(rooted()), verified: true, error: ""};
    };

    // --- parts ----------------------------------------------------------------------

    const tile = (labelText, value, sub = "", {tone = "", testId = ""} = {}) => div(
        {class: "cluster-tile", "data-testid": testId},
        span({class: "col-head classic:text-[10px]"}, labelText),
        span({class: `cluster-tone font-mono text-sm ${tone ? "" : "text-gray-200"}`, "data-tone": tone, title: value}, value),
        sub ? span({class: "truncate text-[11px] text-gray-500", title: sub}, sub) : "");

    const stated = (labelText, value, testId) => div({class: "flex flex-col gap-0.5"},
        span({class: "col-head classic:text-[10px]"}, labelText),
        span({class: "break-all font-mono text-xs text-gray-300 select-all", "data-testid": testId}, value));

    const headerRow = (...labels) => thead(tr({class: "cluster-head-row"},
        ...labels.map(([text, width = ""], index) => th({class: `cluster-th col-head classic:text-[10px] ${width} ${index ? "" : "pl-3"}`}, text))));
    const row = (testId, first, ...cells) => tr(
        {class: "data-row align-top classic:border-gray-800/80 classic:last:border-0", ...(testId ? {"data-testid": testId} : {})},
        td({class: "whitespace-nowrap py-1 pl-3 pr-3 text-gray-100"}, first),
        ...cells.map((cell) => td({class: "py-1 pr-3 text-gray-300"}, cell)));
    const keyText = (value) => span({class: "break-all font-mono text-[11px] text-gray-400 select-all"}, value);
    const section = (title, testId, count, ...children) => div(
        {class: "flex flex-col gap-1.5 border-t border-white/5 py-3", "data-testid": testId},
        div({class: "flex items-center gap-2 px-3"},
            span({class: "col-head classic:text-[10px]"}, title),
            span({class: "text-[11px] text-gray-500"}, String(count))),
        ...children);
    const listing = (head, rows) => rows.length
        ? table({class: "w-full text-[13px]"}, headerRow(...head), tbody(...rows))
        : "";
    const waiting = () => {
        const {error} = control.val;
        return p({class: `px-3 py-3 text-xs ${error ? "text-red-300" : "text-gray-500"}`, "data-testid": "control-empty"}, error || "Loading…");
    };
    const nodeCell = (name) => name || span({class: "text-gray-500"}, "none");

    // --- state ----------------------------------------------------------------------

    const stateBody = () => {
        const {report} = control.val;
        if (!report) return waiting();
        const view = controlView(report, {nodes: machinesS.val, spaces: spacesS.val});
        return div({class: "flex flex-col", "data-testid": "control-state"},
            div({class: "flex flex-col gap-3 px-3 py-3"},
                div({class: "grid grid-cols-2 gap-2 md:grid-cols-3 xl:grid-cols-6"},
                    tile("Control sequence", String(view.controlSeq), "", {testId: "control-tile-seq"}),
                    tile("Root signers", `${view.threshold} of ${view.signers}`, "threshold", {testId: "control-tile-root"}),
                    tile("Leader", view.leader, "", {testId: "control-tile-leader"}),
                    tile("Standbys", view.standbys.length ? view.standbys.join(", ") : "none", "",
                        {tone: view.standbys.length ? "" : "off", testId: "control-tile-standbys"}),
                    tile("Write trust", view.writeTrust, "", {testId: "control-tile-trust"}),
                    tile("Verification minimums", `worker ${view.workerMinimum}`, `custodian ${view.custodianMinimum}`,
                        {testId: "control-tile-minimums"})),
                stated("Control head", view.controlHead, "control-head"),
                stated("Cluster CA fingerprint", view.caFingerprint, "control-ca-fingerprint"),
                view.clusterId ? stated("Cluster ID", view.clusterId, "control-cluster-id") : ""),
            section("Principals", "control-principals", view.principals.length,
                listing([["Principal", "w-28"], ["Node", "w-56"], ["Roles", "w-56"], ["Signing key"]], view.principals.map((principal) => row(
                    `control-principal-${principal.id}`, String(principal.id), nodeCell(principal.node),
                    principal.roles.join(", ") || span({class: "text-gray-500"}, "none"), keyText(principal.key))))),
            section("Grants", "control-grants", view.grants.length,
                listing([["Principal", "w-28"], ["Node", "w-56"], ["Permissions"]], view.grants.map((grant) => row(
                    `control-grant-${grant.id}`, String(grant.principalId), nodeCell(grant.node), grant.permissions.join(", "))))),
            section("Custody entitlements", "control-entitlements", view.entitlements.length,
                listing([["Principal", "w-28"], ["Node", "w-56"], ["Scopes"]], view.entitlements.map((entitlement) => row(
                    `control-entitlement-${entitlement.id}`, String(entitlement.principalId), nodeCell(entitlement.node),
                    entitlement.scopes.join(", "))))),
            section("Wrapping recipients", "control-recipients", view.recipients.length,
                listing([["Recipient", "w-28"], ["Use", "w-56"], ["Version", "w-24"], ["Scheme", "w-56"], ["Public key"]], view.recipients.map((recipient) => row(
                    `control-recipient-${recipient.id}`, String(recipient.id),
                    recipient.use.join(", ") || span({class: "text-gray-500"}, "not selected"),
                    String(recipient.version), recipient.scheme, keyText(recipient.key))))));
    };

    // --- key work -------------------------------------------------------------------

    const workBody = () => {
        const {report} = control.val;
        if (!report) return waiting();
        const groups = workGroups(report, machinesS.val);
        if (!groups.length) return p({class: "px-3 py-3 text-xs text-gray-500", "data-testid": "control-work-empty"}, "No pending key work.");
        return div({class: "flex flex-col", "data-testid": "control-work"},
            ...groups.map((group) => section(group.title, `control-work-${group.principalId}`, group.items.length,
                listing([["Work", "w-84"], ["Material"]], group.items.map((item) => row("", item.action, item.material))))));
    };

    // --- recovery -------------------------------------------------------------------

    const keyFile = (labelText, testId) => {
        const chooser = input({type: "file", class: "text-xs text-gray-400", "data-testid": testId});
        return {
            node: label({class: "flex flex-wrap items-center gap-2 text-xs text-gray-400"}, labelText, chooser),
            bytes: async () => chooser.files[0] ? new Uint8Array(await chooser.files[0].arrayBuffer()) : undefined,
        };
    };
    const custodyKey = keyFile("Custody recipient key or phrase file", "control-custody-key");
    const guardKey = keyFile("Guard recipient key or phrase file", "control-guard-key");
    const held = async () => ({...rooted(), custodyKey: await custodyKey.bytes(), guardKey: await guardKey.bytes()});

    const check = async () => {
        const {items, lost} = await api.checkRecovery(await held());
        checked.val = items;
        message.val = lost
            ? {tone: "error", text: `These keys open no copy for the current recipients of ${lost}.`}
            : {tone: "ok", text: "These keys recover every custodial key and every guard key."};
    };
    const rewrap = async () => {
        const {keys, guardKeys, keysLeft, guardKeysLeft, ...status} = await api.rewrapRecovery(await held());
        const left = keysLeft.length + guardKeysLeft.length;
        message.val = {
            tone: left ? "warn" : "ok",
            text: `Copies for the current recipients in the file: ${keys.length + guardKeys.length}. Keys with no copy that these keys open: ${left}.`,
        };
        if (!status.file) return;
        fileS.val = status;
        activeTab.val = SIGNATURES;
    };
    const rotate = (purpose) => async () => {
        const {key, ...status} = await api.rotateRecipient({...rooted(), purpose});
        const name = `${purpose}-recipient-key.bin`;
        saveFile(name, key);
        fileS.val = status;
        activeTab.val = SIGNATURES;
        message.val = {tone: "warn", text: `Saved ${name}, the private key of the new ${purpose} recipient version. Keep it before the decision is submitted.`};
    };

    const checkedBody = () => {
        const checks = checked.val;
        if (!checks) return "";
        const count = (ids) => String(ids.length);
        return section("Copies opened", "control-checked", checks.length,
            listing([["Recipient", "w-84"], ["Custodial keys", "w-40"], ["Not opened", "w-40"], ["Guard keys", "w-40"], ["Not opened"]], checks.map((entry) => row(
                `control-checked-${entry.recipient.recipientId}-${entry.recipient.version}`,
                `recipient ${entry.recipient.recipientId} version ${entry.recipient.version}${entry.current ? " · current" : " · earlier"}`,
                count(entry.keys), count(entry.keysUnopened), count(entry.guardKeys), count(entry.guardKeysUnopened)))));
    };

    const recoveryBody = () => {
        const {report} = control.val;
        if (!report) return waiting();
        const rows = coverageRows(report);
        const sum = coverageSummary(rows);
        const recipient = (purpose) => `recipient ${report.coverage[purpose].recipientId} version ${report.coverage[purpose].version}`;
        return div({class: "flex flex-col", "data-testid": "control-recovery"},
            div({class: "grid grid-cols-2 gap-2 px-3 py-3 md:grid-cols-3 xl:grid-cols-5"},
                tile("Custody recipient", recipient("custody"), "", {testId: "control-tile-custody-recipient"}),
                tile("Guard recipient", recipient("guard"), "", {testId: "control-tile-guard-recipient"}),
                tile("Current copy", String(sum.current), "", {tone: sum.current ? "ok" : "off", testId: "control-tile-current"}),
                tile("Older version only", String(sum.stale), "", {tone: sum.stale ? "warn" : "off", testId: "control-tile-stale"}),
                tile("No copy", String(sum.none), "", {tone: sum.none ? "error" : "off", testId: "control-tile-none"})),
            section("Recovery copies", "control-coverage", rows.length,
                listing([["Material", "w-84"], ["Copies"], ["State", "w-56"]], rows.map((entry) => row(
                    `control-coverage-${entry.kind === "guard key" ? "guard" : "key"}-${entry.id}`,
                    `${entry.kind} ${entry.id}`,
                    entry.copies.join(", ") || span({class: "text-gray-500"}, "none"),
                    span({class: "cluster-tone", "data-tone": COVERAGE_STATES[entry.state].tone}, COVERAGE_STATES[entry.state].label))))));
    };

    const recoveryActions = div({class: "flex flex-col gap-2 border-t border-white/5 px-3 py-3"},
        span({class: "col-head classic:text-[10px]"}, "With the root phrase"),
        div({class: "flex flex-wrap items-center gap-2"},
            action("Check copies", "control-check-recovery", check),
            action("Rewrap copies", "control-rewrap", rewrap),
            action("Rotate custody recipient", "control-rotate-custody", rotate("custody")),
            action("Rotate guard recipient", "control-rotate-guard", rotate("guard"))),
        div({class: "flex flex-wrap items-center gap-x-6 gap-y-2"}, custodyKey.node, guardKey.node));

    // --- page -----------------------------------------------------------------------

    const bar = div({class: "page-toolbar cluster-toolbar gap-2 border-b border-gray-800 px-3 py-1.5 slate:border-line graphite:border-line"},
        () => span({class: "cluster-status", "data-tone": control.val.verified ? "ok" : "off", "data-testid": "control-verified"},
            span({class: "cluster-status-dot"}),
            control.val.verified ? "verified from the cluster ID" : "as the leader states it"),
        div({class: "flex-1"}),
        label({class: "flex items-center gap-2 text-xs text-gray-500"}, "Root phrase", phraseInput),
        action("Verify", "control-verify", verify),
        action("Refresh", "control-refresh", load));

    const said = () => {
        const told = message.val;
        if (!told) return "";
        return p({
            class: "cluster-tone flex-none whitespace-normal break-words border-b border-white/5 px-3 py-1.5 text-xs",
            "data-tone": told.tone, role: told.tone === "error" ? "alert" : "status", "data-testid": "control-message",
        }, told.text);
    };

    const scroll = (...children) => div({class: "app-scroll h-full min-h-0 overflow-y-auto"}, ...children);
    const strip = tabStrip({label: "Control"},
        tabButton({id: STATE, activeTab, title: "State", testid: `control-tab-${STATE}`}),
        tabButton({id: WORK, activeTab, title: "Key work", testid: `control-tab-${WORK}`}),
        tabButton({id: RECOVERY, activeTab, title: "Recovery", testid: `control-tab-${RECOVERY}`}),
        tabButton({id: SIGNATURES, activeTab, title: "Signatures", testid: `control-tab-${SIGNATURES}`}));

    return div({class: "page", "data-testid": "control-page"},
        div({class: "flex h-full min-h-0 flex-col"},
            strip,
            bar,
            said,
            div({class: "page-body"},
                tabPanel(activeTab, STATE, scroll(stateBody)),
                tabPanel(activeTab, WORK, scroll(workBody)),
                tabPanel(activeTab, RECOVERY, scroll(recoveryBody, recoveryActions, checkedBody)),
                tabPanel(activeTab, SIGNATURES, scroll(div({class: "px-3 py-3"},
                    signingPanel({phrase, fileS, onSubmitted: load})))))));
}
