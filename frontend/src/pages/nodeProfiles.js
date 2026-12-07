// The Profiles tab of the Nodes page: the node profiles, each the
// configuration of the machines of the nodes that reference it. A cluster
// admin writes them, and the inspector of a node picks its profile.
import van from "vanjs-core";
import {NODE_PROFILE} from "../state/tree.js";
import {create, remove, update, write} from "../state/write.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {trashIcon} from "../lib/icons.js";
import {machinesS, nodeProfilesS} from "../state/deployments.js";
import {
    PROFILE_NAME_TAKEN, PROFILE_REFERENCED, SSH_KEYS_ADDED, SSH_KEYS_EXACT,
    draftFromProfile, draftProblems, draftProfile, newAccountDraft, newProfileDraft, profileSummary,
} from "../lib/nodeProfiles.js";
import {breaksLaw} from "../lib/writeRefusal.js";

const {button, div, h2, input, label, p, span, textarea} = van.tags;

const withTestId = (el, testId) => { el.setAttribute("data-testid", testId); return el; };
const fieldLabel = (text) => span({class: "text-[10px] uppercase tracking-wider text-gray-500 slate:text-[11px] slate:font-medium slate:normal-case slate:tracking-normal"}, text);

// accountFields is an account of the editor with a state for each field, so
// the problems of the draft follow every keystroke.
const accountFields = (account) => ({user: van.state(account.user), keys: van.state(account.keys)});

export function nodeProfilesPage() {
    const editor = van.state(null);
    const deleteTarget = van.state(null);
    const deleteError = van.state(null);
    const deleteSaving = van.state(false);

    const usedBy = (profile) => (machinesS.val || []).filter((m) => !m.evicted && Number(m.profileId) === Number(profile.id)).map((m) => m.name || m.identifier);

    function openEditor(profile) {
        const {accounts, ...draft} = profile ? draftFromProfile(profile) : newProfileDraft();
        const fields = Object.fromEntries(Object.entries(draft).map(([key, value]) => [key, van.state(value)]));
        fields.accounts = van.state(accounts.map(accountFields));
        editor.val = {
            profile,
            fields,
            error: van.state(null),
            saving: van.state(false),
        };
    }

    const toolbar = () => div(
        {class: "page-toolbar cluster-toolbar gap-3 classic:py-2"},
        p({class: "min-w-0 flex-1 text-xs text-gray-500"},
            "A profile configures the machine of each node that references it. Its SSH section sets whether sshd accepts passwords and the keys each account accepts. ",
            "A node with no profile leaves its machine as it is."),
        button({type: "button", class: "toolbar-button flex-none", "data-testid": "node-profile-add", onclick: () => openEditor(null)}, "Add profile"));

    const profileRow = (profile) => {
        const nodes = usedBy(profile);
        return div(
            {class: "data-row grid grid-cols-[minmax(0,1.2fr)_minmax(0,1.4fr)_minmax(0,1.2fr)_auto] items-center gap-x-3 py-1.5 classic:border-gray-800 classic:last:border-0", "data-testid": `node-profile-row-${profile.name}`},
            span({class: "truncate text-gray-200", title: profile.name}, profile.name, span({class: "pl-2 text-xs text-gray-500"}, `v${profile.version}`)),
            span({class: "truncate text-gray-400", "data-testid": `node-profile-ssh-${profile.name}`}, profileSummary(profile)),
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

    const editorOverlay = ({profile, fields, error, saving}) => {
        const draft = () => ({
            ...Object.fromEntries(Object.entries(fields).filter(([key]) => key !== "accounts").map(([key, state]) => [key, state.val])),
            accounts: fields.accounts.val.map((a) => ({user: a.user.val, keys: a.keys.val})),
        });
        const close = () => { if (!saving.val) editor.val = null; };
        const save = async () => {
            if (saving.val) return;
            saving.val = true;
            error.val = null;
            try {
                const next = draftProfile(draft());
                if (profile) await write(update(NODE_PROFILE, profile.id, entity => { entity.name = next.name; entity.ssh = next.ssh; }));
                else await write(create(NODE_PROFILE, {id: 0, ...next}));
                editor.val = null;
            } catch (e) {
                error.val = breaksLaw(e, PROFILE_NAME_TAKEN) ? "Another profile has this name." : e.message;
            } finally {
                saving.val = false;
            }
        };
        const field = (heading, ...body) => div({class: "flex flex-col gap-1.5"}, fieldLabel(heading), ...body);
        const checkbox = (state, text, testid) => label({class: "flex cursor-pointer select-none items-center gap-2 self-start text-xs text-gray-300"},
            input({type: "checkbox", class: "cursor-pointer accent-blue-500", "data-testid": testid, checked: state, disabled: saving,
                onchange: (e) => { state.val = e.target.checked; }}),
            text);
        const modeChoice = (mode, text, help, testid) => label({class: "flex cursor-pointer select-none items-start gap-2 text-xs text-gray-300"},
            input({type: "radio", name: "node-profile-mode", class: "mt-0.5 cursor-pointer accent-blue-500", "data-testid": testid, disabled: saving,
                checked: () => fields.mode.val === mode, onchange: (e) => { if (e.target.checked) fields.mode.val = mode; }}),
            span({class: "flex flex-col gap-0.5"}, span(text), span({class: "text-[11px] text-gray-500"}, help)));
        const accountBlock = (account, i) => div({class: "flex flex-col gap-1.5 rounded-md border border-gray-800 p-3 slate:border-line graphite:border-line", "data-testid": `node-profile-account-${i}`},
            div({class: "flex items-center gap-2"},
                fieldLabel("Account"),
                input({class: "text-input flex-1 text-sm font-mono", placeholder: "ubuntu", maxLength: 32, spellcheck: false, autocomplete: "off",
                    "data-testid": `node-profile-account-user-${i}`, disabled: saving, value: account.user.rawVal,
                    oninput: (e) => { account.user.val = e.target.value; }}),
                button({type: "button", "data-testid": `node-profile-account-remove-${i}`, title: "Remove the account", "aria-label": "Remove the account", disabled: saving,
                    class: "inline-flex h-6 w-6 items-center justify-center rounded text-gray-400 hover:bg-surface-hover hover:text-red-400 cursor-pointer",
                    onclick: () => { fields.accounts.val = fields.accounts.val.filter((a) => a !== account); }}, trashIcon())),
            textarea({
                class: "text-input min-h-24 font-mono text-xs", spellcheck: false, rows: 4,
                placeholder: "ssh-ed25519 AAAA... user@host", "data-testid": `node-profile-account-keys-${i}`, disabled: saving,
                value: account.keys.rawVal,
                oninput: (e) => { account.keys.val = e.target.value; },
            }),
            p({class: "text-[11px] text-gray-500"}, "One public key a line."));
        const nameInput = input({
            class: "text-input text-sm", placeholder: "profile name", maxLength: 64, spellcheck: false,
            "data-testid": "node-profile-name", disabled: saving, value: fields.name,
            oninput: (e) => { fields.name.val = e.target.value; },
        });
        setTimeout(() => nameInput.focus());
        const title = profile ? `Edit node profile ${profile.name}` : "Add node profile";
        return div(
            {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
            div({
                class: "dialog flex max-h-[88vh] w-full max-w-2xl flex-col overflow-hidden classic:rounded-[0.3rem] classic:border-gray-700 classic:bg-surface",
                role: "dialog", "aria-modal": "true", "aria-label": title, "data-testid": "node-profile-editor",
                onkeydown: (e) => { if (e.key === "Escape") close(); },
            },
                div({class: "flex-none border-b border-gray-800 px-4 py-3 slate:border-line graphite:border-line"},
                    h2({class: "truncate text-base font-semibold"}, title)),
                div({class: "app-scroll flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-4 py-4"},
                    field("Name", nameInput),
                    checkbox(fields.manageSsh, "Manage the SSH server", "node-profile-manage-ssh"),
                    () => fields.manageSsh.val ? div({class: "flex flex-col gap-4"},
                        checkbox(fields.passwordAuthentication, "Accept passwords", "node-profile-password"),
                        field("Keys",
                            modeChoice(SSH_KEYS_ADDED, "Add to the account's own keys", "sshd also accepts the keys in ~/.ssh/authorized_keys of each account.", "node-profile-mode-added"),
                            modeChoice(SSH_KEYS_EXACT, "Only these keys", "sshd accepts no other key, and an account the profile does not list accepts none. Keep a key you can sign in with.", "node-profile-mode-exact")),
                        () => div({class: "flex flex-col gap-3"},
                            ...fields.accounts.val.map(accountBlock),
                            button({type: "button", class: "toolbar-button self-start", "data-testid": "node-profile-account-add", disabled: saving,
                                onclick: () => { fields.accounts.val = [...fields.accounts.val, accountFields(newAccountDraft())]; }}, "Add account")),
                        p({class: "text-[11px] text-gray-500"},
                            "The profile creates no account. A node states each account it lists that the machine does not have.")) : ""),
                div({class: "flex flex-none flex-col gap-2 border-t border-gray-800 px-4 py-3 slate:border-line graphite:border-line"},
                    () => error.val ? p({class: "break-words text-sm text-red-400", "data-testid": "node-profile-error"}, error.val) : "",
                    div({class: "flex items-center justify-end gap-2"},
                        span({class: "min-w-0 flex-1 break-words text-xs text-gray-500", "data-testid": "node-profile-problem"}, () => draftProblems(draft())[0] || ""),
                        button({type: "button", class: "text-xs px-3 py-1 rounded-md font-medium bg-gray-700 text-gray-200 hover:bg-gray-600 cursor-pointer",
                            "data-testid": "node-profile-cancel", onclick: close}, "Cancel"),
                        withTestId(spinnerButton(profile ? "Save" : "Create", save, "text-xs whitespace-nowrap bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100", "button",
                            () => saving.val || draftProblems(draft()).length > 0, {base: "rounded-md px-3 py-1 font-medium"}), "node-profile-save")))));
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
