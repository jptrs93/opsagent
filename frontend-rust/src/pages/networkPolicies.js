// The Network policies page: the allow rules for traffic between spaces.

import van from "vanjs-core";
import {NETWORK_POLICY} from "../state/tree.js";
import {create, remove, update, write} from "../state/write.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {deploymentSelect} from "../components/deploymentSelect.js";
import {spaceDot} from "../components/spacesFilter.js";
import {trashIcon} from "../lib/icons.js";
import {deploymentsS, networkPoliciesS, spacesS} from "../state/deployments.js";
import {deploymentDeleted} from "../lib/deployment.js";
import {
    draftFromPolicy,
    draftPolicy,
    draftProblems,
    draftSentence,
    formatPorts,
    newPolicyDraft,
    resolvePolicyPeer,
    PEER_KIND_DEPLOYMENT,
    PEER_KIND_SPACE,
    PORTS_ALL,
    PORTS_SOME,
} from "../lib/networkPolicies.js";

const {div, h2, p, span, input, button, table, thead, tbody, tr, th, td, colgroup, col} = van.tags;

const withTestId = (el, testId) => { el.setAttribute("data-testid", testId); return el; };

const actionButton = (text, onclick, cls, disabledWhen, testId) => withTestId(
    spinnerButton(text, onclick, `text-xs whitespace-nowrap ${cls}`, "button", disabledWhen, {base: "rounded-md px-3 py-1 font-medium"}), testId);
const fieldLabel = (text) => span({class: "text-[10px] uppercase tracking-wider text-gray-500 slate:text-[11px] slate:font-medium slate:normal-case slate:tracking-normal"}, text);

const smallBtn = (text, onclick, disabledWhen, testId) => button({
    type: "button",
    disabled: disabledWhen,
    ...(testId ? {"data-testid": testId} : {}),
    class: () => "text-xs px-3 py-1 rounded-md font-medium transition-colors bg-gray-700 text-gray-200 hover:bg-gray-600 " +
        (disabledWhen() ? "opacity-50 cursor-not-allowed" : "cursor-pointer"),
    onclick,
}, text);

const CHOICE_ON = "border-brand bg-brand/15 text-gray-100";
const CHOICE_OFF = "border-gray-600 text-gray-400 hover:bg-surface-hover";

const choiceButton = (on, text, testId, onclick) => button({
    type: "button",
    "aria-pressed": () => String(on()),
    "data-testid": testId,
    class: () => `rounded border px-2.5 py-1 text-xs cursor-pointer transition-colors ${on() ? CHOICE_ON : CHOICE_OFF}`,
    onclick,
}, text);

export function networkPoliciesPage() {
    const editor = van.state(null);
    const deleteTarget = van.state(null);
    const deleteSaving = van.state(false);
    const deleteError = van.state(null);

    const activeSpaces = () => (spacesS.val || []).filter((s) => s && !s.deleted);
    const activeDeployments = () => (deploymentsS.val || []).filter((d) => d?.config && !deploymentDeleted(d.config));

    const policies = () => [...(networkPoliciesS.val || [])]
        .filter((policy) => policy && !policy.deleted)
        .sort((a, b) => Number(a.id || 0) - Number(b.id || 0));

    const toolbar = () => div(
        {class: "page-toolbar cluster-toolbar gap-3 classic:py-2"},
        p({class: "min-w-0 flex-1 text-xs text-gray-500"},
            "A destination space can accept traffic from other spaces. ",
            "The source deployment must also declare the destination in its networking settings."),
        button({
            type: "button",
            class: "toolbar-button flex-none",
            "data-testid": "network-policy-add",
            onclick: () => openEditor(null),
        }, "Add policy"),
    );

    // --- list -----------------------------------------------------------------------

    const peerCell = (peer) => {
        const resolved = resolvePolicyPeer(peer, spacesS.val, deploymentsS.val);
        return td({class: "py-px pr-3 min-w-0"},
            div({class: "flex items-center gap-1.5 min-w-0"},
                span({class: `truncate ${resolved.dangling ? "text-amber-400" : "text-gray-200"}`}, resolved.label),
                resolved.dangling
                    ? span({class: "shrink-0 rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] uppercase tracking-wide text-amber-400",
                        title: "This rule references a deleted space or deployment. It allows nothing until removed."}, "dangling")
                    : "",
            ));
    };

    const policyRow = (policy) => tr(
        {class: "data-row align-middle classic:border-gray-800 classic:last:border-0 classic:hover:bg-transparent", "data-testid": `network-policy-row-${policy.id}`},
        peerCell(policy.source),
        peerCell(policy.destination),
        td({class: "py-px pr-3 text-gray-400 whitespace-nowrap"}, formatPorts(policy.ports)),
        td({class: "py-px pl-2 text-right whitespace-nowrap w-px"},
            div({class: "flex items-center justify-end gap-1"},
                button({
                    type: "button",
                    title: `Edit policy ${policy.id}`,
                    "aria-label": `Edit policy ${policy.id}`,
                    class: "inline-flex h-6 items-center justify-center rounded px-2 text-xs text-gray-400 hover:bg-surface-hover hover:text-gray-100 transition-colors cursor-pointer",
                    onclick: () => openEditor(policy),
                }, "Edit"),
                button({
                    type: "button",
                    title: `Delete policy ${policy.id}`,
                    "aria-label": `Delete policy ${policy.id}`,
                    class: "inline-flex h-6 w-6 items-center justify-center rounded text-gray-400 hover:bg-surface-hover hover:text-red-400 transition-colors cursor-pointer",
                    onclick: () => { deleteError.val = null; deleteTarget.val = policy; },
                }, trashIcon()),
            )),
    );

    const headerCell = (text, cls = "pr-3") => th(
        {class: `col-head py-1.5 ${cls} classic:text-[10px] slate:h-7 slate:py-0 graphite:h-6 graphite:py-0`}, text);

    const tableArea = () => div(
        {class: "app-scroll flex-1 min-h-0 overflow-auto"}, () => {
            const list = policies();
            if (!list.length) {
                return p({class: "px-4 py-3 text-gray-400 text-sm", "data-testid": "network-policy-empty"},
                    "No network policies. Traffic between spaces is denied by default.");
            }
            return div({class: "pl-4 pr-2 slate:px-3 graphite:px-3"}, table(
                {class: "w-full table-fixed text-[13px]"},
                colgroup(
                    col({style: "width:33%"}),
                    col({style: "width:33%"}),
                    col({style: "width:24%"}),
                    col({style: "width:10%"}),
                ),
                thead(tr({class: "text-left border-b border-gray-800 slate:border-line graphite:border-0"},
                    headerCell("Source"),
                    headerCell("Destination"),
                    headerCell("Ports"),
                    headerCell("", "w-px"))),
                tbody(...list.map(policyRow)),
            ));
        });

    // --- editor -----------------------------------------------------------------------

    // The field states are made here, outside the overlay's binding, so a
    // stream update while the dialog is open cannot rebuild it over the draft.
    function openEditor(policy) {
        const draft = policy ? draftFromPolicy(policy, spacesS.val) : newPolicyDraft();
        editor.val = {
            policy,
            fields: Object.fromEntries(Object.entries(draft).map(([key, value]) => [key, van.state(value)])),
            error: van.state(null),
            saving: van.state(false),
        };
    }

    const editorOverlay = ({policy, fields, error, saving}) => {
        const draft = () => Object.fromEntries(Object.entries(fields).map(([key, state]) => [key, state.val]));
        const resolve = peer => resolvePolicyPeer(peer, spacesS.val, deploymentsS.val).spaceId;
        const problems = () => {
            const errors = draftProblems(draft());
            const body = draftPolicy(draft());
            const owner = resolve(body.destination);
            if (!owner) errors.push("Choose a destination in an existing space.");
            else if (policy && owner !== policy.spaceId) errors.push("An existing policy stays in its destination space.");
            else if (owner === resolve(body.source)) errors.push("Choose a source in another space.");
            return errors;
        };
        const close = () => { if (!saving.val) editor.val = null; };

        const save = async () => {
            if (saving.val || problems().length) return;
            saving.val = true;
            error.val = null;
            try {
                const body = draftPolicy(draft());
                body.spaceId = resolve(body.destination);
                if (policy) await write(update(NETWORK_POLICY, policy.id, () => ({...body, id: Number(policy.id)}), {blockSeq: Number(policy.blockSeq || 0)}));
                else await write(create(NETWORK_POLICY, {...body, id: 0}));
                editor.val = null;
            } catch (e) {
                error.val = e.message;
            } finally {
                saving.val = false;
            }
        };

        const field = (heading, ...body) => div({class: "flex flex-col gap-1.5"}, fieldLabel(heading), ...body);
        const choices = (...buttons) => div({class: "flex flex-wrap items-center gap-2"}, ...buttons);

        // _system is offered only to a policy that already names it. The
        // two pickers of a peer are both built once and one is hidden, so
        // changing the kind rebuilds neither.
        const peerField = (side, kind, id) => {
            const key = side.toLowerCase();
            const setKind = (value) => {
                if (kind.val === value) return;
                kind.val = value;
                id.val = null;
            };
            const named = kind.rawVal === PEER_KIND_SPACE ? id.rawVal : null;
            const spaceChips = () => div({class: "flex flex-wrap items-center gap-1.5"},
                ...activeSpaces().filter((s) => Number(s.id) !== 0 || named === 0).map((s) => {
                    const spaceId = Number(s.id);
                    const on = () => kind.val === PEER_KIND_SPACE && id.val === spaceId;
                    return button({
                        type: "button",
                        "aria-pressed": () => String(on()),
                        "data-testid": `network-policy-${key}-space-${spaceId}`,
                        class: () => `inline-flex items-center gap-1.5 rounded border px-2 py-0.5 font-mono text-xs cursor-pointer transition-colors ${on() ? CHOICE_ON : CHOICE_OFF}`,
                        onclick: () => { id.val = spaceId; },
                    }, spaceDot(spaceId), s.name || `space ${spaceId}`);
                }));
            const deploymentPicker = deploymentSelect({
                deployments: activeDeployments,
                value: () => kind.val === PEER_KIND_DEPLOYMENT ? Number(id.val || 0) : 0,
                onChange: (deploymentId) => { id.val = deploymentId; },
                buttonClass: "select-menu-trigger w-72",
                testid: `network-policy-${key}-deployment`,
            });
            return field(side,
                choices(
                    choiceButton(() => kind.val === PEER_KIND_SPACE, "A space", `network-policy-${key}-kind-space`, () => setKind(PEER_KIND_SPACE)),
                    choiceButton(() => kind.val === PEER_KIND_DEPLOYMENT, "One deployment", `network-policy-${key}-kind-deployment`, () => setKind(PEER_KIND_DEPLOYMENT))),
                div({class: () => kind.val === PEER_KIND_SPACE ? "" : "hidden"}, spaceChips),
                div({class: () => kind.val === PEER_KIND_DEPLOYMENT ? "flex" : "hidden"}, deploymentPicker));
        };

        const portsInput = input({
            class: "text-input font-mono text-xs",
            placeholder: "tcp/443, udp/1000-2000",
            spellcheck: false,
            "aria-label": "Ports",
            "data-testid": "network-policy-ports",
            disabled: saving,
            value: fields.portsText,
            oninput: (e) => { fields.portsText.val = e.target.value; },
            onkeydown: (e) => { if (e.key === "Enter") void save(); },
        });

        const dialog = div({
                class: "dialog flex max-h-[88vh] w-full max-w-xl flex-col overflow-hidden outline-none classic:rounded-[0.3rem] classic:border-gray-700 classic:bg-surface",
                tabindex: -1,
                role: "dialog",
                "aria-modal": "true",
                "aria-label": policy ? `Edit network policy ${policy.id}` : "Add network policy",
                "data-testid": "network-policy-editor",
                onkeydown: (e) => { if (e.key === "Escape") close(); },
            },
                div({class: "flex-none border-b border-gray-800 px-4 py-3 slate:border-line graphite:border-line"},
                    h2({class: "truncate text-base font-semibold"}, policy ? `Edit network policy ${policy.id}` : "Add network policy")),
                div({class: "app-scroll flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-4 py-4"},
                    peerField("Source", fields.sourceKind, fields.sourceId),
                    peerField("Destination", fields.destinationKind, fields.destinationId),
                    field("Ports",
                        choices(
                            choiceButton(() => fields.portsMode.val === PORTS_ALL, "All ports", "network-policy-ports-all", () => { fields.portsMode.val = PORTS_ALL; }),
                            choiceButton(() => fields.portsMode.val === PORTS_SOME, "These ports", "network-policy-ports-some", () => {
                                fields.portsMode.val = PORTS_SOME;
                                setTimeout(() => portsInput.focus());
                            })),
                        div({class: () => fields.portsMode.val === PORTS_SOME ? "flex flex-col gap-1.5" : "hidden"},
                            portsInput,
                            span({class: "text-[11px] text-gray-500"}, "Comma separated. A port is tcp or udp with a number or a range."))),
                    field("Reads as", div(
                        {class: "break-words rounded-md border border-gray-800 bg-gray-950/40 px-3 py-2 text-xs text-gray-300 slate:border-line slate:bg-field graphite:border-line", "data-testid": "network-policy-preview"},
                        () => draftSentence(draft(), spacesS.val, deploymentsS.val)))),
                div({class: "flex flex-none flex-col gap-2 border-t border-gray-800 px-4 py-3 slate:border-line graphite:border-line"},
                    () => error.val ? p({class: "break-words text-sm text-red-400", "data-testid": "network-policy-error"}, error.val) : "",
                    div({class: "flex items-center justify-end gap-2"},
                        span({class: "min-w-0 flex-1 break-words text-xs text-gray-500", "data-testid": "network-policy-problem"},
                            () => problems()[0] || ""),
                        smallBtn("Cancel", close, () => saving.val, "network-policy-cancel"),
                        actionButton(policy ? "Save" : "Create", save, "bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100",
                            () => saving.val || problems().length > 0, "network-policy-save"))));
        setTimeout(() => dialog.focus());
        return div({class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"}, dialog);
    };

    // --- delete -----------------------------------------------------------------------

    const confirmDelete = async () => {
        const target = deleteTarget.val;
        if (!target || deleteSaving.val) return;
        deleteSaving.val = true;
        deleteError.val = null;
        try {
            await write(remove(NETWORK_POLICY, target.id));
            deleteTarget.val = null;
        } catch (e) {
            deleteError.val = e.message;
        } finally {
            deleteSaving.val = false;
        }
    };

    const deleteOverlay = () => {
        const target = deleteTarget.val;
        if (!target) return "";
        const source = resolvePolicyPeer(target.source, spacesS.val, deploymentsS.val);
        const destination = resolvePolicyPeer(target.destination, spacesS.val, deploymentsS.val);
        return div(
            {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
            div(
                {class: "card w-full max-w-md flex flex-col gap-4 shadow-2xl", "data-testid": "network-policy-delete-dialog"},
                h2({class: "text-base font-semibold"}, "Confirm delete"),
                p({class: "break-words text-sm text-gray-300"},
                    `Delete the rule allowing ${source.label} → ${destination.label}? Existing connections keep flowing until they close.`),
                () => deleteError.val ? p({class: "break-words text-sm text-red-400", "data-testid": "network-policy-error"}, deleteError.val) : "",
                div({class: "flex items-center justify-end gap-2"},
                    smallBtn("Cancel", () => { if (!deleteSaving.val) deleteTarget.val = null; }, () => deleteSaving.val),
                    actionButton("Confirm", confirmDelete, "bg-red-600 text-white hover:bg-red-500",
                        () => deleteSaving.val, "network-policy-delete-confirm"),
                ),
            ),
        );
    };

    return div(
        {class: "h-full min-h-0 flex flex-col overflow-hidden"},
        toolbar(),
        tableArea,
        () => editor.val ? editorOverlay(editor.val) : "",
        deleteOverlay,
    );
}
