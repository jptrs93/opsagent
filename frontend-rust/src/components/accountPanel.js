import van from "vanjs-core";
import {spinnerButton} from "./spinnerbutton.js";
import {inlineEditableInput} from "./inlineEditableInput.js";
import {grantsHeldBy} from "../lib/authz.js";
import {formatDate} from "../lib/date.js";
import {canRemoveKey, keyName} from "../lib/accountCredentials.js";
import {authMethodsS, loadAuthMethods} from "../state/authMethods.js";
import {offersPasskey} from "./credentialSteps.js";
import {fingerprintIcon, keyRoundIcon, plusIcon} from "../lib/icons.js";

const {div, h2, p, span} = van.tags;

const caption = (text) => span({class: "pt-1.5 text-[10px] font-semibold uppercase tracking-wider text-gray-500 slate:text-[11px] slate:font-medium slate:normal-case slate:tracking-normal slate:text-gray-400"}, text);
const heading = (title, hint) => div({class: "access-section-head"},
    span({class: "text-xs font-semibold text-gray-200"}, title),
    hint ? span({class: "text-[11px] text-gray-500"}, hint) : "",
    span({class: "access-section-rule"}));
const block = (...rows) => div({class: "access-block"}, ...rows);
const row = (label, ...children) => div({class: "grid gap-2 px-3 py-2.5 sm:grid-cols-[8rem_1fr] sm:items-start graphite:px-0 graphite:py-2"},
    caption(label),
    div({class: "flex min-w-0 flex-col gap-1.5"}, ...children));
const value = (text) => span({class: "text-sm text-gray-200"}, text);
const hint = (...children) => p({class: "text-[11px] text-gray-500"}, ...children);

const buttonBase = "inline-flex items-center justify-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium";
const primaryClass = "bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100";
const secondaryClass = "border border-gray-600 text-gray-200 hover:bg-surface-hover slate:border-transparent slate:bg-white/[0.06] slate:hover:bg-white/10";
const actionButton = (text, onClick, {primary = false, disabledWhen, title, testid} = {}) => {
    const b = spinnerButton(text, onClick, primary ? primaryClass : secondaryClass, "button", disabledWhen, {base: buttonBase});
    if (title) b.title = title;
    if (testid) b.dataset.testid = testid;
    return b;
};

export function accountPanel({self, users, grants, actions, onManageSessions, access}) {
    loadAuthMethods({refresh: true});
    const error = van.state("");
    const done = van.state("");

    const me = () => self() || {id: 0, name: "", keys: []};
    const displayName = (user) => user?.name || `user ${user?.id}`;

    const run = async (work, success) => {
        error.val = "";
        done.val = "";
        try {
            await work();
            if (success) done.val = success;
        } catch (e) {
            error.val = e?.message || "Something went wrong.";
        }
    };

    // --- identity --------------------------------------------------------------

    const nameDraft = van.state(null);
    const draftName = () => (nameDraft.val ?? me().name).trim();
    const nameTaken = () => {
        const wanted = draftName();
        return Boolean(wanted) && (users() || []).some((u) => Number(u.id) !== Number(me().id) && (u.name || "").trim() === wanted);
    };
    const nameDirty = () => nameDraft.val !== null && draftName() !== (me().name || "").trim();

    const identitySection = () => div({class: "flex flex-col gap-2"},
        heading("Identity"),
        block(
            row("Username",
                inlineEditableInput({
                    value: () => nameDraft.val ?? me().name,
                    oninput: (e) => { nameDraft.val = e.target.value; },
                    dirty: nameDirty,
                    valid: () => Boolean(draftName()) && !nameTaken(),
                    onSave: () => run(async () => {
                        await actions.rename({name: draftName()});
                        nameDraft.val = null;
                    }, "Username changed."),
                    onDiscard: () => { nameDraft.val = null; },
                    inputClass: "input text-sm",
                    inputAttrs: {"data-testid": "account-name-input", autocomplete: "off"},
                    ariaLabel: "Username",
                    saveAriaLabel: "Save username",
                    discardAriaLabel: "Discard username change",
                }),
                () => nameTaken()
                    ? p({class: "text-[11px] text-amber-300", "data-testid": "account-name-taken"}, `A user named ${draftName()} already exists.`)
                    : nameDirty() ? hint("Enter saves, Escape discards. Use your new username with your signing phrase.") : hint("Shown wherever you are the author of a change.")),
            row("User id", value(() => String(me().id))),
            row("Joined", value(() => formatDate(new Date(Number(me().createdAt || 0)), "—"))),
        ));

    // --- sign in -------------------------------------------------------------------

    const keyRow = key => {
        const passkey = key.kind === "passkey";
        const description = passkey ? "Passkey" : key.kind === "ed25519" ? "Signing phrase or Ed25519 key" : "Native P-256 key";
        const remove = () => {
            if (window.confirm(`Revoke ${keyName(key)}? You won’t be able to sign in or approve changes with it again.`)) {
                return run(() => actions.removeKey(key.id), "Key revoked.");
            }
        };
        return div({class: "access-inset flex items-center gap-3 rounded-md border px-3 py-2", "data-testid": `account-key-${key.id}`},
            (passkey ? fingerprintIcon : keyRoundIcon)({class: "h-4 w-4 flex-none text-gray-400"}),
            div({class: "min-w-0 flex-1"},
                div({class: "truncate text-sm text-gray-200"}, keyName(key)),
                div({class: "text-[11px] text-gray-500"}, description,
                    key.createdAt ? ` · Added ${formatDate(key.createdAt, "—")}` : "",
                    key.lastUsedAt ? ` · Last used ${formatDate(key.lastUsedAt, "—")}` : "")),
            canRemoveKey(me().keys, key.id)
                ? actionButton("Revoke", remove, {testid: `account-key-revoke-${key.id}`})
                : span({class: "text-xs text-gray-500", title: "Add another key before revoking this one."}, "Only key"));
    };

    const addKey = (kind, text) => actionButton(
        span({class: "inline-flex items-center gap-1.5"}, plusIcon({class: "h-3.5 w-3.5"}), text),
        () => run(() => actions.addKey(kind), "Key added."),
        {testid: `account-${kind}-add`});

    const signInSection = () => div({class: "flex flex-col gap-2"},
        heading("Sign in and approve changes"),
        block(
            row("Permanent keys",
                () => div({class: "flex flex-col gap-1.5"}, ...me().keys.map(keyRow)),
                div({class: "flex flex-wrap items-center gap-3"},
                    () => offersPasskey(authMethodsS.val) ? addKey("passkey", "Add passkey") : "",
                    addKey("phrase", "Add signing phrase")),
                hint("Approve a new key with an existing one. Keep a second key somewhere safe in case you lose access to this device.")),
            row("Sessions",
                div({class: "flex flex-wrap items-center gap-3"},
                    value("Everywhere you are signed in"),
                    actionButton("Manage sessions", () => onManageSessions?.(), {testid: "account-sessions"})),
                hint("Manage read sessions and temporary signing keys separately.")),
        ));

    // --- access --------------------------------------------------------------------

    const accessChip = (grant) => {
        return access.summary("grants", grant);
    };

    const accessSection = () => div({class: "flex flex-col gap-2"},
        heading("Your access", "select a grant to see exactly what it allows"),
        block(row("Grants",
            () => {
                const own = grantsHeldBy(grants(), me().id);
                return own.length
                    ? div({class: "flex flex-wrap items-center gap-1.5"}, ...own.map(accessChip))
                    : p({class: "text-sm text-gray-400"}, "None.");
            },
            hint("Only someone who manages access can change these."))));

    // --- page ----------------------------------------------------------------------

    return div({class: "app-scroll flex h-full min-h-0 flex-col overflow-y-auto", "data-testid": "account-panel"},
        div({class: "flex w-full max-w-3xl flex-col gap-6 px-4 py-4"},
            div({class: "flex items-center gap-3"},
                span({class: "flex h-9 w-9 items-center justify-center rounded-full border border-gray-700 bg-gray-900 text-gray-300 slate:border-line slate:bg-white/[0.04] graphite:border-line graphite:bg-frame"}, keyRoundIcon({class: "h-4 w-4"})),
                div({class: "min-w-0"},
                    div({class: "flex items-center gap-2"},
                        h2({class: "truncate text-base font-semibold text-white"}, () => displayName(me()))),
                    p({class: "text-xs text-gray-500"}, "Your account. What you see here is yours to change; your access is not."))),
            () => error.val ? p({class: "rounded-md border border-red-500/30 bg-red-500/10 px-3 py-1.5 text-xs text-red-300"}, error.val) : "",
            () => done.val ? p({class: "rounded-md border border-emerald-900/60 bg-emerald-950/30 px-3 py-1.5 text-xs text-emerald-200/90"}, done.val) : "",
            identitySection(),
            signInSection(),
            accessSection()));
}
