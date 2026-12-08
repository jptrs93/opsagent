// The Profiles tab of the Nodes page: the node profiles, each the
// configuration of the machines of the nodes that reference it. A cluster
// admin writes them, and the inspector of a node picks its profile.
import van from "vanjs-core";
import {linter} from "@codemirror/lint";
import {assetCodeEditor} from "../components/assetCodeEditor.js";
import {deploymentHclTheme} from "../components/deploymentHclTheme.js";
import {evaluateNodeProfile, newNodeProfileCode, printNodeProfile} from "../dsl/nodeProfile.js";
import {deploymentHcl} from "../hcl/index.js";
import {NODE_PROFILE} from "../state/tree.js";
import {create, remove, update, write} from "../state/write.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {trashIcon} from "../lib/icons.js";
import {machinesS, nodeProfilesS} from "../state/deployments.js";
import {PROFILE_NAME_TAKEN, PROFILE_REFERENCED, profileSummary} from "../lib/nodeProfiles.js";
import {breaksLaw} from "../lib/writeRefusal.js";

const {button, code, div, h2, p, span} = van.tags;

const withTestId = (el, testId) => { el.setAttribute("data-testid", testId); return el; };

const profileLinter = linter((view) => evaluateNodeProfile(view.state.doc.toString()).diagnostics.map((d) => ({
    from: Math.min(d.from, view.state.doc.length), to: Math.min(Math.max(d.to, d.from), view.state.doc.length), severity: d.severity || "error", message: d.message,
})), {delay: 200});

export function nodeProfilesPage() {
    const editor = van.state(null);
    const deleteTarget = van.state(null);
    const deleteError = van.state(null);
    const deleteSaving = van.state(false);

    const usedBy = (profile) => (machinesS.val || []).filter((m) => !m.evicted && Number(m.profileId) === Number(profile.id)).map((m) => m.name || m.identifier);

    function openEditor(profile) {
        editor.val = {
            profile,
            code: van.state(profile ? printNodeProfile(profile) : newNodeProfileCode),
            error: van.state(null),
            saving: van.state(false),
        };
    }

    const toolbar = () => div(
        {class: "page-toolbar cluster-toolbar gap-3 classic:py-2"},
        p({class: "min-w-0 flex-1 text-xs text-gray-500"},
            "A profile configures the machine of each node that references it: whether sshd accepts passwords, the keys its accounts accept, and the accounts with passwordless sudo. ",
            "A node with no profile leaves its machine as it is."),
        button({type: "button", class: "toolbar-button flex-none", "data-testid": "node-profile-add", onclick: () => openEditor(null)}, "Add profile"));

    const profileRow = (profile) => {
        const nodes = usedBy(profile);
        return div(
            {class: "data-row grid grid-cols-[minmax(0,1fr)_minmax(0,2.4fr)_minmax(0,1fr)_auto] items-center gap-x-3 py-1.5 classic:border-gray-800 classic:last:border-0", "data-testid": `node-profile-row-${profile.name}`},
            span({class: "truncate text-gray-200", title: profile.name}, profile.name, span({class: "pl-2 text-xs text-gray-500"}, `v${profile.version}`)),
            span({class: "truncate text-gray-400", title: profileSummary(profile), "data-testid": `node-profile-summary-${profile.name}`}, profileSummary(profile)),
            span({class: "truncate text-gray-400", title: nodes.join(", ")}, nodes.length ? nodes.join(", ") : "no nodes"),
            div({class: "flex items-center gap-1"},
                button({
                    type: "button", "data-testid": `node-profile-edit-${profile.name}`,
                    class: "inline-flex h-6 items-center justify-center rounded px-2 text-xs text-gray-400 hover:bg-surface-hover hover:text-gray-100 cursor-pointer",
                    onclick: () => openEditor(profile),
                }, "Edit"),
                button({
                    type: "button", "data-testid": `node-profile-delete-${profile.name}`, title: `Delete profile ${profile.name}`, "aria-label": `Delete profile ${profile.name}`,
                    class: "inline-flex h-6 w-6 items-center justify-center rounded text-gray-400 hover:bg-surface-hover hover:text-red-400 cursor-pointer",
                    onclick: () => { deleteError.val = null; deleteTarget.val = profile; },
                }, trashIcon())));
    };

    const listArea = () => div({class: "app-scroll flex-1 min-h-0 overflow-auto"}, () => {
        const list = nodeProfilesS.val || [];
        if (!list.length) {
            return p({class: "px-4 py-3 text-sm text-gray-400", "data-testid": "node-profile-empty"},
                "No node profiles visible. Managing them needs the permission of the cluster.");
        }
        return div({class: "pl-4 pr-2 text-[13px] slate:px-3 graphite:px-3"}, ...list.map(profileRow));
    });

    const editorOverlay = ({profile, code: text, error, saving}) => {
        const evaluated = van.derive(() => evaluateNodeProfile(text.val));
        const close = () => { if (!saving.val) editor.val = null; };
        const save = async () => {
            const next = evaluated.val.profile;
            if (saving.val || !next) return;
            saving.val = true;
            error.val = null;
            try {
                if (profile) await write(update(NODE_PROFILE, profile.id, entity => { entity.name = next.name; entity.ssh = next.ssh; entity.sudo = next.sudo; }));
                else await write(create(NODE_PROFILE, {id: 0, ...next}));
                editor.val = null;
            } catch (e) {
                error.val = breaksLaw(e, PROFILE_NAME_TAKEN) ? "Another profile has this name." : e.message;
            } finally {
                saving.val = false;
            }
        };
        const term = (text) => code({class: "font-mono text-gray-300"}, text);
        const title = profile ? `Edit node profile ${profile.name}` : "Add node profile";
        return div(
            {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
            div({
                class: "dialog flex h-[80vh] w-full max-w-3xl flex-col overflow-hidden classic:rounded-[0.3rem] classic:border-gray-700 classic:bg-surface",
                role: "dialog", "aria-modal": "true", "aria-label": title, "data-testid": "node-profile-editor",
                onkeydown: (e) => { if (e.key === "Escape") close(); },
            },
                div({class: "flex-none border-b border-gray-800 px-4 py-3 slate:border-line graphite:border-line"},
                    h2({class: "truncate text-base font-semibold"}, title)),
                div({class: "min-h-0 flex-1", "data-testid": "node-profile-code"},
                    assetCodeEditor({value: text, disabled: saving, ariaLabel: "The code of the node profile", bare: true, wrap: true,
                        extensions: [deploymentHcl(), deploymentHclTheme, profileLinter]})),
                div({class: "flex flex-none flex-col gap-2 border-t border-gray-800 px-4 py-3 slate:border-line graphite:border-line"},
                    p({class: "text-[11px] leading-relaxed text-gray-500"},
                        "A section that is left out is not managed. In ", term("ssh"), ", each ", term("access"), " block is a group of keys and the accounts that accept them, a key as the line of a .pub file. ",
                        term("mode"), " ", term("\"Added\""), " keeps each account's own keys beside them, and ", term("\"Exact\""), " makes sshd accept no other key. ",
                        term("sudo { passwordless_users = [\"ubuntu\"] }"), " lets the accounts run any command with sudo without a password. The profile creates no account."),
                    () => error.val ? p({class: "break-words text-sm text-red-400", "data-testid": "node-profile-error"}, error.val) : "",
                    div({class: "flex items-center justify-end gap-2"},
                        span({class: "min-w-0 flex-1 break-words text-xs text-gray-500", "data-testid": "node-profile-problem"}, () => evaluated.val.diagnostics[0]?.message || ""),
                        button({type: "button", class: "text-xs px-3 py-1 rounded-md font-medium bg-gray-700 text-gray-200 hover:bg-gray-600 cursor-pointer",
                            "data-testid": "node-profile-cancel", onclick: close}, "Cancel"),
                        withTestId(spinnerButton(profile ? "Save" : "Create", save, "text-xs whitespace-nowrap bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100", "button",
                            () => saving.val || !evaluated.val.profile, {base: "rounded-md px-3 py-1 font-medium"}), "node-profile-save")))));
    };

    const confirmDelete = async () => {
        const target = deleteTarget.val;
        if (!target || deleteSaving.val) return;
        deleteSaving.val = true;
        deleteError.val = null;
        try {
            await write(remove(NODE_PROFILE, target.id));
            deleteTarget.val = null;
        } catch (e) {
            deleteError.val = breaksLaw(e, PROFILE_REFERENCED) ? `A node references ${target.name}. Set another profile on it first.` : e.message;
        } finally {
            deleteSaving.val = false;
        }
    };

    const deleteOverlay = () => {
        const target = deleteTarget.val;
        if (!target) return "";
        return div({class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
            div({class: "card w-full max-w-md flex flex-col gap-4 shadow-2xl", "data-testid": "node-profile-delete-dialog"},
                h2({class: "text-base font-semibold"}, "Confirm delete"),
                p({class: "text-sm text-gray-300"}, `Delete the node profile ${target.name}? A profile that a node references cannot be deleted.`),
                () => deleteError.val ? p({class: "break-words text-sm text-red-400"}, deleteError.val) : "",
                div({class: "flex justify-end gap-2"},
                    button({type: "button", class: "text-xs px-3 py-1 rounded-md font-medium bg-gray-700 text-gray-200 hover:bg-gray-600 cursor-pointer",
                        onclick: () => { deleteTarget.val = null; }}, "Cancel"),
                    withTestId(spinnerButton("Delete", confirmDelete, "text-xs bg-red-600 text-white hover:bg-red-500", "button", () => deleteSaving.val,
                        {base: "rounded-md px-3 py-1 font-medium"}), "node-profile-delete-confirm"))));
    };

    return div({class: "flex h-full min-h-0 flex-col", "data-testid": "node-profiles-panel"},
        toolbar(), listArea(),
        () => editor.val ? editorOverlay(editor.val) : "",
        deleteOverlay);
}
