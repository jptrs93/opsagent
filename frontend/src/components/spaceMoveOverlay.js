import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {authzGrantsS, deploymentsS, networkPoliciesS, spacesS, usersMapS} from "../state/deployments.js";
import {DEPLOYMENT, NETWORK_POLICY} from "../state/tree.js";
import * as writes from "../state/write.js";
import {
    MOVE_KINDS, entityLabel, grantLabel, hiddenGrantsLine, moveBlocked, moveGroup, moveMutations, movePreviewRequest,
    movedId, referrersChangedError, referrersDiffer, refusalView, secretMoveRequest,
} from "../lib/spaceMove.js";
import {spaceTag} from "./spacesFilter.js";

const {button, div, h2, li, option, p, select, span, ul} = van.tags;

const spaceName = (spaceId) =>
    (spacesS.val || []).find((space) => Number(space.id) === Number(spaceId))?.name || `space ${spaceId}`;

const stores = () => ({deployments: deploymentsS.val, spaces: spacesS.val, networkPolicies: networkPoliciesS.val});

const whatHappens = (kind, noun, from, to, folder) => {
    const where = folder ? `${to}, in ${folder}` : to;
    if (kind === "deployment") {
        return [
            `A new deployment is created in ${to} under a new id. It starts stopped, at version 1, with the current config.`,
            "Its volume moves with it. The data stays on the node.",
            `The deployment in ${from} is deleted.`,
            `The history, logs and metrics stay with the deleted deployment in ${from}. Open them from Deleted deployments on the Deployments page.`,
        ];
    }
    const content = kind === "asset" ? "content" : "value";
    return [
        `A new ${noun} is created in ${where} under a new id. It is version 1 and holds the current ${content}.`,
        `The ${noun} in ${from} is deleted. Its older versions and its history stay with the deleted ${noun} and are not carried.`,
    ];
};

/**
 * spaceMoveOverlay is the one dialog for a move to another space. It asks the
 * server what the move would do, shows it, and sends the move with the
 * referrer lists the preview returned.
 *
 * @param {object} opts
 * @param {"deployment"|"secret"|"plainValue"|"asset"} opts.kind
 * @param {number} opts.id
 * @param {string} opts.name
 * @param {number} opts.spaceId the space the object is in
 * @param {number} [opts.expectedBlockSeq] the block of a deployment's last write as the page held it
 * @param {{spaceId: number, directoryId?: number, folder?: string}} [opts.destination] a fixed destination; absent shows the space picker
 * @param {() => Array<{id: number, name: string}>} [opts.spaceChoices] the spaces the picker offers
 * @param {(newId: number, destination: object, receipt: object) => void} opts.onMoved
 * @param {() => void} opts.onClose
 * @param {object} [opts.api]
 * @param {object} [opts.write] the write module
 */
export function spaceMoveOverlay({kind, id, name, spaceId, expectedBlockSeq = 0, destination = null, spaceChoices = null, onMoved, onClose, api = capi, write = writes}) {
    const spec = MOVE_KINDS[kind];
    const subject = {kind, id: Number(id), expectedBlockSeq: Number(expectedBlockSeq || 0)};
    const dest = van.state(destination ? {...destination, spaceId: Number(destination.spaceId)} : null);
    const preview = van.state(null);
    const loading = van.state(false);
    const loadError = van.state("");
    const saving = van.state(false);
    const error = van.state("");
    const notice = van.state("");
    let loadSeq = 0;

    const load = async () => {
        const target = dest.val;
        if (!target) return null;
        const seq = ++loadSeq;
        loading.val = true;
        loadError.val = "";
        try {
            const answer = await api.postV1MovesPreview(movePreviewRequest(subject, target));
            if (seq !== loadSeq) return null;
            preview.val = answer;
            return answer;
        } catch (e) {
            if (seq !== loadSeq) return null;
            preview.val = null;
            loadError.val = e?.message || "Loading the move preview failed.";
            return null;
        } finally {
            if (seq === loadSeq) loading.val = false;
        }
    };
    if (dest.val) setTimeout(load, 0);

    const chooseSpace = (value) => {
        const next = Number(value || 0);
        error.val = "";
        notice.val = "";
        preview.val = null;
        dest.val = next ? {spaceId: next} : null;
        if (next) void load();
        else loadSeq++;
    };

    const canConfirm = () => Boolean(dest.val) && Boolean(preview.val) && !loading.val && !saving.val && !moveBlocked(preview.val);

    const confirm = async () => {
        if (!canConfirm()) return;
        const shown = preview.val;
        const target = dest.val;
        error.val = "";
        notice.val = "";
        saving.val = true;
        try {
            const receipt = kind === "secret"
                ? await api.postV1SecretsMove(secretMoveRequest(subject, target, shown))
                : await write.writeGroup(moveGroup(kind), moveMutations(subject, target, shown, write));
            onMoved?.(movedId(receipt, kind), target, receipt);
            onClose();
        } catch (e) {
            const fresh = await load();
            if (referrersChangedError(e) || (fresh && referrersDiffer(shown, fresh))) {
                notice.val = `What references this ${spec.noun} changed while the dialog was open. The lists below are current. Check them and move again.`;
            } else {
                error.val = e?.message || "The move failed.";
            }
        } finally {
            saving.val = false;
        }
    };

    const destinationName = () => dest.val ? spaceName(dest.val.spaceId) : "the destination space";

    const destinationControl = () => {
        if (destination) {
            return span({class: "inline-flex min-w-0 items-center gap-1.5", "data-testid": "space-move-destination", "data-space-id": String(destination.spaceId)},
                spaceTag(destination.spaceId, spaceName(destination.spaceId)),
                destination.folder ? span({class: "truncate font-mono text-xs text-gray-400"}, destination.folder) : "");
        }
        const choices = (spaceChoices ? spaceChoices() : spacesS.val || [])
            .filter((space) => Number(space.id) !== 0 && Number(space.id) !== Number(spaceId));
        const picker = select({
            class: "input py-0.5 text-xs",
            "aria-label": "Destination space",
            "data-testid": "space-move-destination",
            disabled: () => saving.val,
            onchange: (e) => chooseSpace(e.target.value),
        },
        option({value: ""}, choices.length ? "Select a space" : "No other space"),
        ...choices.map((space) => option({value: String(space.id)}, space.name || `space ${space.id}`)));
        picker.value = dest.val ? String(dest.val.spaceId) : "";
        return picker;
    };

    const section = (title, testid, ...children) => div({class: "flex flex-col gap-1", "data-testid": testid},
        p({class: "dep-micro"}, title),
        ...children);

    const bullets = (items, cls = "text-gray-300") => ul({class: `flex list-disc flex-col gap-0.5 pl-4 text-xs ${cls}`}, ...items);

    const referrersSection = (shown) => {
        const deployments = shown.referencingDeployments || [];
        const policies = shown.referencingNetworkPolicies || [];
        if (deployments.length + policies.length === 0) {
            return section("Rewritten", "space-move-referrers",
                p({class: "text-xs text-gray-400", "data-testid": "space-move-no-referrers"}, `Nothing references this ${spec.noun}.`));
        }
        const known = stores();
        return section("Rewritten", "space-move-referrers",
            p({class: "text-xs text-gray-400"},
                `These reference this ${spec.noun}. The move rewrites them to the new one. ` +
                (deployments.length ? "A rewritten deployment gets a new version, and a running one restarts through its upgrade strategy." : "")),
            bullets([
                ...deployments.map((item) => li({"data-testid": `space-move-referrer-deployment-${item.deploymentId}`},
                    entityLabel({entityType: DEPLOYMENT, entityId: item.deploymentId}, known))),
                ...policies.map((item) => li({"data-testid": `space-move-referrer-policy-${item.networkPolicyId}`},
                    entityLabel({entityType: NETWORK_POLICY, entityId: item.networkPolicyId}, known))),
            ]));
    };

    const grantsSection = (shown) => {
        const ids = shown.grantIds || [];
        const hidden = hiddenGrantsLine(shown.hiddenGrants, ids.length);
        if (ids.length === 0 && !hidden) return "";
        const userName = (userId) => usersMapS.val.get(Number(userId))?.name || `user ${userId}`;
        return section("Grants not carried", "space-move-grants",
            p({class: "text-xs text-gray-400"},
                `These grants name this ${spec.noun} by its id. They are not carried to the new ${spec.noun}. Add them again for it if they are still needed.`),
            bullets([
                ...ids.map((grantId) => li({"data-testid": `space-move-grant-${grantId}`}, grantLabel(grantId, {grants: authzGrantsS.val, userName}))),
                ...(hidden ? [li({class: "list-none -ml-4 text-gray-400", "data-testid": "space-move-hidden-grants"}, hidden)] : []),
            ]));
    };

    const refusalsSection = (shown) => {
        const refusals = shown.refusals || [];
        if (refusals.length === 0) return "";
        const known = stores();
        const context = {kind, name, destination: destinationName(), label: (ref) => entityLabel(ref, known)};
        return div(
            {
                class: "flex flex-col gap-2 rounded border border-amber-600/60 bg-amber-900/20 p-3 slate:rounded-md slate:border-amber-500/30 slate:bg-amber-500/[0.07] graphite:border-[#d8b36a]/35 graphite:bg-[#d8b36a]/[0.06]",
                "data-testid": "space-move-refusals",
            },
            p({class: "text-sm text-amber-200 graphite:text-[#d8b36a]"},
                refusals.length === 1 ? "The move cannot be made now." : "The move cannot be made now, for these reasons."),
            ...refusals.map((refusal) => {
                const view = refusalView(refusal, context);
                return div({class: "flex flex-col gap-0.5", "data-testid": "space-move-refusal", "data-code": view.code},
                    p({class: "text-xs text-gray-200"}, view.text),
                    view.entities.length ? bullets(view.entities.map((label) => li(label)), "text-amber-100 graphite:text-gray-200") : "");
            }));
    };

    const body = () => {
        if (!dest.val) return p({class: "text-xs text-gray-400", "data-testid": "space-move-choose"}, "Choose the destination space to see what the move would do.");
        if (loadError.val) {
            return div({class: "flex items-center gap-2", "data-testid": "space-move-load-error"},
                p({class: "min-w-0 flex-1 text-sm text-red-400"}, loadError.val),
                button({type: "button", class: "dep-btn text-xs px-3 py-1", onclick: () => { void load(); }}, "Retry"));
        }
        const shown = preview.val;
        if (!shown) return p({class: "text-xs text-gray-400", "data-testid": "space-move-loading"}, "Checking what the move would do...");
        return div({class: "flex flex-col gap-3", "data-testid": "space-move-preview"},
            referrersSection(shown),
            grantsSection(shown),
            refusalsSection(shown));
    };

    const state = () => {
        if (!dest.val) return "choose";
        if (loadError.val) return "error";
        if (loading.val || !preview.val) return "loading";
        return moveBlocked(preview.val) ? "refused" : "ready";
    };

    return div(
        {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4",
            "data-testid": "space-move-overlay",
            "data-kind": kind,
            "data-state": state,
            onclick: () => { if (!saving.val) onClose(); },
        },
        div(
            {
                class: "dialog app-scroll flex max-h-[88vh] w-full max-w-xl flex-col gap-3 overflow-y-auto p-4 classic:rounded-[0.3rem] classic:border-gray-700",
                role: "dialog",
                "aria-modal": "true",
                "aria-labelledby": "space-move-title",
                onclick: (e) => e.stopPropagation(),
            },
            h2({id: "space-move-title", class: "text-base font-semibold"}, `Move ${spec.noun} to another space`),
            div({class: "flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs text-gray-400"},
                span({class: "min-w-0 truncate font-mono text-sm text-gray-100", "data-testid": "space-move-name"}, name),
                span("from"),
                spaceTag(spaceId, spaceName(spaceId)),
                span("to"),
                destinationControl()),
            () => section("What happens", "space-move-what",
                bullets(whatHappens(kind, spec.noun, spaceName(spaceId), destinationName(), destination?.folder || "").map((line) => li(line)))),
            body,
            () => notice.val ? p({class: "text-sm text-amber-300", "data-testid": "space-move-notice"}, notice.val) : "",
            () => error.val ? p({class: "text-sm text-red-400", "data-testid": "space-move-error"}, error.val) : "",
            div({class: "flex items-center justify-end gap-2"},
                button({
                    type: "button",
                    class: "dep-btn text-xs px-3 py-1",
                    "data-testid": "space-move-cancel",
                    disabled: () => saving.val,
                    onclick: onClose,
                }, "Cancel"),
                button({
                    type: "button",
                    class: "dep-btn dep-btn-primary text-xs px-3 py-1 disabled:cursor-not-allowed",
                    "data-testid": "space-move-confirm",
                    disabled: () => !canConfirm(),
                    onclick: confirm,
                }, () => saving.val ? "Moving..." : "Move")),
        ),
    );
}
