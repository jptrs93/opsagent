import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {machinesS, spacesS} from "../state/deployments.js";
import {nodeDisplayName} from "../lib/machines.js";
import {authorDisplayName} from "../lib/users.js";
import {formatHistoryTime} from "../lib/date.js";
import {deletedRecord, deploymentWorkload, placementNodeId} from "../lib/deployment.js";
import {DELETED_PAGE_SIZE, deletedPage} from "../lib/deletedDeployment.js";
import {singleSelect} from "./singleSelect.js";
import {spaceDot, spaceTag} from "./spacesFilter.js";

const {div, h2, p, button, span, table, thead, tbody, tr, th, td} = van.tags;

const ALL_SPACES = "all";

const spaceName = (spaceId) => {
    const space = (spacesS.val || []).find(s => Number(s.id) === Number(spaceId));
    return space?.name || `space ${spaceId ?? 0}`;
};

const sourceLabel = (config) => {
    const source = deploymentWorkload(config)?.source?.value;
    return source?.nixImageBuild?.repo || source?.remoteImage?.image || '';
};

/**
 * deletedDeploymentsOverlay lists the deleted deployments of every space, or of
 * one space, in pages with the newest delete first. A row opens the deleted
 * deployment read-only or forks it.
 *
 * Fork rather than restore: deleting releases the identity tuple but keeps the
 * id, and the id owns the history, logs, and metrics. A recovered deployment
 * is a new deployment seeded from the old config, which is what the create
 * path already does.
 *
 * @param {object} actions
 * @param {(record: object) => void} actions.onOpen called with the deleted DeploymentRecord to show read-only
 * @param {(record: object) => void} actions.onFork called with the deleted DeploymentRecord to seed a new deployment
 * @param {() => void} actions.onClose
 */
export function deletedDeploymentsOverlay({onOpen, onFork, onClose}) {
    const page = van.state(null);
    const error = van.state('');
    const spaceFilter = van.state(ALL_SPACES);
    const offset = van.state(0);
    let loadSeq = 0;

    const load = async () => {
        const seq = ++loadSeq;
        const from = offset.val;
        const request = {limit: DELETED_PAGE_SIZE, offset: from};
        if (spaceFilter.val !== ALL_SPACES) request.spaceId = Number(spaceFilter.val);
        try {
            const decoded = await capi.postV1DeploymentsRecentlyDeleted(request);
            if (seq !== loadSeq) return;
            error.val = '';
            page.val = {
                items: (decoded?.items || []).map(deletedRecord).filter(record => record?.deployment),
                total: Number(decoded?.total || 0),
                offset: from,
            };
        } catch (e) {
            if (seq !== loadSeq) return;
            error.val = e?.message || 'Loading deleted deployments failed.';
            page.val = {items: [], total: 0, offset: from};
        }
    };
    setTimeout(load, 0);

    const goTo = (nextOffset) => {
        offset.val = nextOffset;
        void load();
    };

    const spacePicker = singleSelect({
        items: () => [
            {id: ALL_SPACES, label: "All spaces"},
            ...[...(spacesS.val || [])]
                .filter(space => Number(space.id) !== 0)
                .sort((a, b) => Number(a.id) - Number(b.id))
                .map(space => ({
                    id: Number(space.id),
                    label: space.name || `space ${space.id}`,
                    lead: () => spaceDot(space.id),
                })),
        ],
        value: () => spaceFilter.val,
        onChange: (id) => {
            spaceFilter.val = id;
            goTo(0);
        },
        noun: ["space", "spaces"],
        ariaLabel: "Space",
        labelClass: "space-name",
        testid: "deleted-deployments-space",
    });

    const headerCell = (label, extraClass = '') => th(
        {class: `px-3 py-2 font-medium ${extraClass}`},
        label,
    );

    const row = (config) => tr(
        {
            class: "border-b border-gray-800 slate:border-line graphite:border-line last:border-0",
            "data-testid": `deleted-deployments-row-${config.deployment.id}`,
            "data-deployment-name": config.deployment.name || '',
        },
        td({class: "px-3 py-2 text-gray-200"},
            div(config.deployment.name || `#${config.deployment.id}`),
            () => {
                const source = sourceLabel(config);
                return source ? div({class: "max-w-64 truncate text-xs text-gray-500", title: source}, source) : '';
            },
        ),
        td({class: "px-3 py-2"}, spaceTag(config.deployment.spaceId, spaceName(config.deployment.spaceId))),
        td({class: "px-3 py-2 text-gray-400"}, nodeDisplayName(placementNodeId(config), machinesS.val) || '—'),
        td({class: "px-3 py-2 text-gray-400 whitespace-nowrap"}, formatHistoryTime(new Date(Number(config.meta?.updatedTime || 0))) || '—'),
        td({class: "px-3 py-2 text-gray-400"}, authorDisplayName(config.meta?.author) || '—'),
        td({class: "px-3 py-2 text-right whitespace-nowrap"},
            span({class: "inline-flex gap-1.5"},
                button({
                    type: "button",
                    class: "dep-btn text-xs px-3 py-1",
                    title: "Open this deleted deployment: its config, history, logs and metrics",
                    "data-testid": `deleted-deployments-open-${config.deployment.id}`,
                    onclick: () => onOpen(config),
                }, "Open"),
                button({
                    type: "button",
                    class: "dep-btn dep-btn-blue text-xs px-3 py-1",
                    title: "Create a new deployment from this config",
                    "data-testid": `deleted-deployments-fork-${config.deployment.id}`,
                    onclick: () => onFork(config),
                }, "Fork")),
        ),
    );

    const body = () => {
        if (error.val) return p({class: "px-4 py-6 text-sm text-red-400"}, error.val);
        if (page.val === null) return p({class: "px-4 py-6 text-sm text-gray-400"}, "Loading...");
        if (page.val.items.length === 0) {
            return p({class: "px-4 py-6 text-sm text-gray-400", "data-testid": "deleted-deployments-empty"},
                spaceFilter.val === ALL_SPACES
                    ? "No deployments have been deleted."
                    : `No deployments have been deleted in ${spaceName(spaceFilter.val)}.`);
        }
        return table(
            {class: "w-full min-w-[46rem] text-sm"},
            thead(
                tr(
                    {class: "dep-dialog-head text-left"},
                    headerCell("Deployment"),
                    headerCell("Space"),
                    headerCell("Node"),
                    headerCell("Deleted"),
                    headerCell("Deleted by"),
                    headerCell("", "text-right"),
                ),
            ),
            tbody(...page.val.items.map(row)),
        );
    };

    const pageButton = (text, testid, enabled, target) => button({
        type: "button",
        class: "dep-btn text-xs px-3 py-1 disabled:cursor-default disabled:opacity-40",
        "data-testid": testid,
        disabled: () => !enabled(),
        onclick: () => goTo(target()),
    }, text);

    const current = () => {
        const shown = page.val;
        return shown ? deletedPage(shown.total, shown.offset, shown.items.length) : deletedPage(0, 0, 0);
    };

    return div(
        div({class: "fixed inset-0 bg-black/60 z-40", onclick: onClose}),
        div(
            {
                class: "fixed inset-0 z-50 flex items-center justify-center p-4 md:p-8 pointer-events-none",
                "data-testid": "deleted-deployments-overlay",
                role: "dialog",
                "aria-modal": "true",
                "aria-labelledby": "deleted-deployments-title",
            },
            div(
                {
                    class: "dep-dialog pointer-events-auto w-full max-w-4xl max-h-[80vh]",
                    onclick: (e) => e.stopPropagation(),
                },
                div(
                    {class: "flex items-start justify-between gap-4 border-b border-gray-700 slate:border-line graphite:border-line px-4 py-3"},
                    div(
                        h2({id: "deleted-deployments-title", class: "text-base font-semibold"}, "Deleted deployments"),
                        p({class: "text-xs text-gray-400"},
                            "Open shows a deleted deployment with its history, logs and metrics. " +
                            "Fork creates a new deployment from its config."),
                    ),
                    div({class: "flex flex-none items-center gap-2"},
                        spacePicker,
                        button({
                            type: "button",
                            class: "dep-btn text-xs px-3 py-1",
                            onclick: onClose,
                        }, "Close")),
                ),
                div({class: "min-h-0 flex-1 overflow-auto"}, body),
                div(
                    {class: "dep-dialog-foot flex flex-none items-center justify-between gap-3 px-4 py-2.5"},
                    span({class: "text-xs text-gray-400", "data-testid": "deleted-deployments-count"}, () => current().label),
                    div({class: "flex items-center gap-1.5"},
                        pageButton("Newer", "deleted-deployments-newer", () => current().hasPrevious, () => current().previousOffset),
                        pageButton("Older", "deleted-deployments-older", () => current().hasNext, () => current().nextOffset)),
                ),
            ),
        ),
    );
}
