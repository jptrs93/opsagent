// The Service accounts tab of the Users & access page: the service accounts,
// each an identity a deployment runs as. A grant selects an account as it
// selects a user, and a deployment that runs as the account acts with its
// grants.
import van from "vanjs-core";
import {SERVICE_ACCOUNT} from "../state/tree.js";
import {create, remove, update, write} from "../state/write.js";
import {spinnerButton} from "../components/spinnerbutton.js";
import {trashIcon} from "../lib/icons.js";
import {authzGrantsS, deploymentsS, serviceAccountsS} from "../state/deployments.js";
import {
    ACCOUNT_HAS_A_GRANT, ACCOUNT_NAME_TAKEN, ACCOUNT_RUNS_A_DEPLOYMENT, deploymentsRunningAs, grantsOfAccount, nameProblem,
} from "../lib/serviceAccounts.js";
import {breaksLaw} from "../lib/writeRefusal.js";

const {button, div, h2, input, p, span} = van.tags;

const withTestId = (el, testId) => { el.setAttribute("data-testid", testId); return el; };
const fieldLabel = (text) => span({class: "text-[10px] uppercase tracking-wider text-gray-500 slate:text-[11px] slate:font-medium slate:normal-case slate:tracking-normal"}, text);

// onGrant opens a new grant with the account picked.
export function serviceAccountsPage({onGrant}) {
    const editor = van.state(null);
    const deleteTarget = van.state(null);
    const deleteError = van.state(null);
    const deleteSaving = van.state(false);

    const openEditor = (account) => {
        editor.val = {account, name: van.state(account?.name || ""), error: van.state(null), saving: van.state(false)};
    };

    const toolbar = () => div(
        {class: "page-toolbar cluster-toolbar gap-3 classic:py-2"},
        p({class: "min-w-0 flex-1 text-xs text-gray-500"},
            "A service account is an identity a deployment runs as. A grant gives it access as it gives a user access, ",
            "and saving a deployment that runs as an account needs run_as on that account."),
        button({type: "button", class: "toolbar-button flex-none", "data-testid": "service-account-add", onclick: () => openEditor(null)}, "Add service account"));

    const accountRow = (account) => {
        const deployments = deploymentsRunningAs(deploymentsS.val, account.id);
        const grants = grantsOfAccount(authzGrantsS.val, account.id).map((g) => g.name || `grant ${g.id}`);
        return div(
            {class: "data-row grid grid-cols-[minmax(0,1.2fr)_minmax(0,1.4fr)_minmax(0,1.4fr)_auto] items-center gap-x-3 py-0.5 classic:border-gray-800 classic:last:border-0", "data-testid": `service-account-row-${account.name}`},
            span({class: "truncate text-gray-200", title: account.name}, account.name, span({class: "pl-2 text-xs text-gray-500"}, `id ${account.id}`)),
            span({class: "truncate text-gray-400", title: deployments.join(", "), "data-testid": `service-account-deployments-${account.name}`},
                deployments.length ? deployments.join(", ") : "no deployments"),
            span({class: "truncate text-gray-400", title: grants.join(", "), "data-testid": `service-account-grants-${account.name}`},
                grants.length ? grants.join(", ") : "no grants"),
            div({class: "flex items-center gap-1"},
                button({
                    type: "button", "data-testid": `service-account-grant-${account.name}`,
                    class: "inline-flex h-5 items-center justify-center rounded px-2 text-xs text-gray-400 hover:bg-surface-hover hover:text-gray-100 cursor-pointer",
                    onclick: () => onGrant(account),
                }, "Grant"),
                button({
                    type: "button", "data-testid": `service-account-edit-${account.name}`,
                    class: "inline-flex h-5 items-center justify-center rounded px-2 text-xs text-gray-400 hover:bg-surface-hover hover:text-gray-100 cursor-pointer",
                    onclick: () => openEditor(account),
                }, "Rename"),
                button({
                    type: "button", "data-testid": `service-account-delete-${account.name}`, title: `Delete service account ${account.name}`, "aria-label": `Delete service account ${account.name}`,
                    class: "inline-flex h-5 w-5 items-center justify-center rounded text-gray-400 hover:bg-surface-hover hover:text-red-400 cursor-pointer",
                    onclick: () => { deleteError.val = null; deleteTarget.val = account; },
                }, trashIcon())));
    };

    const header = () => div(
        {class: "grid grid-cols-[minmax(0,1.2fr)_minmax(0,1.4fr)_minmax(0,1.4fr)_auto] gap-x-3 pb-1 pt-2"},
        fieldLabel("Name"), fieldLabel("Runs"), fieldLabel("Grants"), span({class: "w-[9.5rem]"}));

    const listArea = () => div({class: "app-scroll flex-1 min-h-0 overflow-auto"}, () => {
        const list = serviceAccountsS.val || [];
        if (!list.length) {
            return p({class: "px-4 py-3 text-sm text-gray-400", "data-testid": "service-account-empty"},
                "No service accounts visible. Seeing one needs view on it, and making one needs create on service accounts.");
        }
        return div({class: "pl-4 pr-2 text-[13px] slate:px-3 graphite:px-3"}, header(), ...list.map(accountRow));
    });

    const editorOverlay = ({account, name, error, saving}) => {
        const problem = () => nameProblem(name.val, serviceAccountsS.val, account?.id);
        const close = () => { if (!saving.val) editor.val = null; };
        const save = async () => {
            if (saving.val || problem()) return;
            saving.val = true;
            error.val = null;
            try {
                if (account) await write(update(SERVICE_ACCOUNT, account.id, entity => { entity.name = name.val; }));
                else await write(create(SERVICE_ACCOUNT, {id: 0, name: name.val}));
                editor.val = null;
            } catch (e) {
                error.val = breaksLaw(e, ACCOUNT_NAME_TAKEN) ? "Another service account has this name." : e.message;
            } finally {
                saving.val = false;
            }
        };
        const nameInput = input({
            class: "text-input text-sm", placeholder: "account name", maxLength: 64, spellcheck: false, autocomplete: "off",
            "data-testid": "service-account-name", disabled: saving, value: name,
            oninput: (e) => { name.val = e.target.value; },
            onkeydown: (e) => { if (e.key === "Enter") save(); },
        });
        setTimeout(() => nameInput.focus());
        const title = account ? `Rename service account ${account.name}` : "Add service account";
        return div(
            {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
            div({
                class: "dialog flex w-full max-w-md flex-col overflow-hidden classic:rounded-[0.3rem] classic:border-gray-700 classic:bg-surface",
                role: "dialog", "aria-modal": "true", "aria-label": title, "data-testid": "service-account-editor",
                onkeydown: (e) => { if (e.key === "Escape") close(); },
            },
                div({class: "flex-none border-b border-gray-800 px-4 py-3 slate:border-line graphite:border-line"},
                    h2({class: "truncate text-base font-semibold"}, title)),
                div({class: "flex flex-col gap-3 px-4 py-4"},
                    div({class: "flex flex-col gap-1.5"}, fieldLabel("Name"), nameInput),
                    account ? "" : p({class: "text-[11px] text-gray-500"},
                        "A new account has no grant. Give it one, then set a deployment to run as it.")),
                div({class: "flex flex-none flex-col gap-2 border-t border-gray-800 px-4 py-3 slate:border-line graphite:border-line"},
                    () => error.val ? p({class: "break-words text-sm text-red-400", "data-testid": "service-account-error"}, error.val) : "",
                    div({class: "flex items-center justify-end gap-2"},
                        span({class: "min-w-0 flex-1 break-words text-xs text-gray-500", "data-testid": "service-account-problem"}, () => name.val ? problem() : ""),
                        button({type: "button", class: "text-xs px-3 py-1 rounded-md font-medium bg-gray-700 text-gray-200 hover:bg-gray-600 cursor-pointer",
                            "data-testid": "service-account-cancel", onclick: close}, "Cancel"),
                        withTestId(spinnerButton(account ? "Save" : "Create", save, "text-xs whitespace-nowrap bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100", "button",
                            () => saving.val || Boolean(problem()), {base: "rounded-md px-3 py-1 font-medium"}), "service-account-save")))));
    };

    const confirmDelete = async () => {
        const target = deleteTarget.val;
        if (!target || deleteSaving.val) return;
        deleteSaving.val = true;
        deleteError.val = null;
        try {
            await write(remove(SERVICE_ACCOUNT, target.id));
            deleteTarget.val = null;
        } catch (e) {
            deleteError.val = breaksLaw(e, ACCOUNT_RUNS_A_DEPLOYMENT) ? `A deployment runs as ${target.name}. Set it to run as another account or as none first.`
                : breaksLaw(e, ACCOUNT_HAS_A_GRANT) ? `A grant selects ${target.name}. Delete the grant or take the account out of it first.`
                    : e.message;
        } finally {
            deleteSaving.val = false;
        }
    };

    const deleteOverlay = () => {
        const target = deleteTarget.val;
        if (!target) return "";
        return div({class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
            div({class: "card w-full max-w-md flex flex-col gap-4 shadow-2xl", "data-testid": "service-account-delete-dialog"},
                h2({class: "text-base font-semibold"}, "Confirm delete"),
                p({class: "text-sm text-gray-300"}, `Delete the service account ${target.name}? An account that a deployment runs as or that a grant selects cannot be deleted.`),
                () => deleteError.val ? p({class: "break-words text-sm text-red-400", "data-testid": "service-account-delete-error"}, deleteError.val) : "",
                div({class: "flex justify-end gap-2"},
                    button({type: "button", class: "text-xs px-3 py-1 rounded-md font-medium bg-gray-700 text-gray-200 hover:bg-gray-600 cursor-pointer",
                        onclick: () => { deleteTarget.val = null; }}, "Cancel"),
                    withTestId(spinnerButton("Delete", confirmDelete, "text-xs bg-red-600 text-white hover:bg-red-500", "button", () => deleteSaving.val,
                        {base: "rounded-md px-3 py-1 font-medium"}), "service-account-delete-confirm"))));
    };

    return div({class: "flex h-full min-h-0 flex-col", "data-testid": "service-accounts-panel"},
        toolbar(), listArea(),
        () => editor.val ? editorOverlay(editor.val) : "",
        deleteOverlay);
}
