import van from "vanjs-core";
import {placementNodeId} from "../lib/deployment.js";

const {button, div, h2, li, p, ul} = van.tags;

export function pinnedUserDeployments(deployments, nodeId) {
    return (deployments || []).filter(row => placementNodeId(row.config) === Number(nodeId));
}

export function evictNodeOverlay({machine, pinned, evict, close}) {
    const saving = van.state(false);
    const error = van.state('');
    const name = machine.name || `Node ${machine.id}`;
    const blocked = pinned.length > 0;

    const confirm = async () => {
        if (saving.val || blocked) return;
        error.val = '';
        saving.val = true;
        try {
            await evict();
            close();
        } catch (e) {
            error.val = e?.message || 'Evicting node failed.';
        } finally {
            saving.val = false;
        }
    };

    return div(
        {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4", "data-testid": "node-evict-overlay"},
        div(
            {class: "card w-full max-w-lg flex flex-col gap-4 shadow-2xl"},
            h2({class: "text-base font-semibold"}, `Evict ${name}`),
            p({class: "text-sm text-gray-300"},
                "Eviction permanently removes this node from the cluster. The node stops its workloads, wipes the cluster data it holds and refuses to start again. Its identity can never re-enroll; to use the machine again, reinstall the secondary."),
            p({class: "text-sm text-gray-300"}, "Rotate any credentials this machine could have accessed."),
            !blocked ? '' : div(
                {class: "rounded border border-amber-600/60 bg-amber-900/20 p-3 flex flex-col gap-2 slate:rounded-md slate:border-amber-500/30 slate:bg-amber-500/[0.07] graphite:border-[#d8b36a]/35 graphite:bg-[#d8b36a]/[0.06]", "data-testid": "node-evict-warning"},
                p({class: "text-sm text-amber-200 graphite:text-[#d8b36a]"},
                    `${pinned.length} deployment${pinned.length === 1 ? ' is' : 's are'} still placed on this node. Delete ${pinned.length === 1 ? 'it' : 'them'} or place ${pinned.length === 1 ? 'it' : 'them'} on another node before you evict it. A deployment on a node that is not connected can be deleted without stopping it first.`),
                ul({class: "text-xs text-amber-100 pl-4 list-disc graphite:text-gray-200"},
                    ...pinned.map(row => li(`${row.config.deployment.name} (#${row.config.deployment.id})`))),
            ),
            () => error.val ? p({class: "text-sm text-red-400"}, error.val) : '',
            div({class: "flex items-center justify-end gap-2"},
                button({
                    type: "button",
                    class: "text-xs px-3 py-1 rounded-md font-medium bg-gray-700 text-gray-200 hover:bg-gray-600 disabled:opacity-60 cursor-pointer",
                    disabled: () => saving.val,
                    onclick: close,
                }, "Cancel"),
                button({
                    type: "button",
                    class: "text-xs px-3 py-1 rounded-md font-medium bg-red-700 text-white hover:bg-red-600 disabled:opacity-60 disabled:cursor-not-allowed cursor-pointer",
                    disabled: () => saving.val || blocked,
                    "data-testid": "node-evict-confirm",
                    onclick: confirm,
                }, () => saving.val ? "Evicting..." : "Evict node"),
            ),
        ),
    );
}
