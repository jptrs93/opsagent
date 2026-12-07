import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {approveUser} from "../state/write.js";
import {spinnerButton} from "./spinnerbutton.js";
import {grantEditor, menuBackdrop} from "./accessEditors.js";
import {describeGrant} from "../lib/authz.js";
import {DEFAULT_LINK_USES, MAX_LINK_USES, daysLeft, linkUrl, linkUses, userRecovering, userUnapproved} from "../lib/userLinks.js";
import {checkIcon, closeIcon, copyIcon, lifeBuoyIcon, plusIcon} from "../lib/icons.js";

const {button, div, h2, input, option, p, select, span} = van.tags;

// The dialogs a cluster admin manages users with: the choice between an
// invite and a recovery, an invite, the approval of a locked user, and a
// recovery link. The dialog that made a link shows it, and the list of the
// links copies it again.

export const DEFAULT_INVITE_DAYS = 7;
export const MAX_INVITE_DAYS = 365;

const buttonBase = "inline-flex items-center justify-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium";

export const actionButton = (text, onClick, {primary = false, disabledWhen, testid} = {}) => {
    const b = spinnerButton(text, onClick, primary ? "auth-wbtn-primary" : "auth-wbtn", "button", disabledWhen, {base: buttonBase});
    if (testid) b.dataset.testid = testid;
    return b;
};

export const quietButton = (text, onclick, testid) => button({
    type: "button",
    class: "cursor-pointer text-xs text-gray-400 hover:text-gray-200",
    "data-testid": testid,
    onclick,
}, text);

export const section = (title, hint, ...children) => div({class: "flex flex-col gap-2"},
    div({class: "flex flex-wrap items-baseline gap-x-2 gap-y-0.5 border-b border-gray-800 pb-1"},
        span({class: "text-xs font-semibold text-gray-200"}, title),
        hint ? span({class: "text-[11px] text-gray-500"}, hint) : ""),
    ...children);

export const notice = (tone, ...children) => div(
    {class: `auth-notice ${tone === "ok" ? "auth-notice-success" : "auth-notice-error"} flex items-start gap-2 px-3 py-2.5 text-sm`},
    span({class: "min-w-0"}, ...children));

export const actionRow = (...buttons) => div({class: "flex flex-wrap items-center justify-end gap-2 border-t border-gray-800 pt-4"}, ...buttons);

export const frame = ({title, testid, onClose}, ...body) => div(
    {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
    div({class: "auth-overlay flex w-full max-w-2xl max-h-[88vh] flex-col overflow-hidden", "data-testid": testid},
        div({class: "auth-overlay-head flex flex-none items-center justify-between gap-3 px-4 py-3"},
            h2({class: "text-base font-semibold"}, title),
            button({
                type: "button",
                title: "Close",
                "aria-label": "Close",
                class: "inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded text-gray-500 hover:bg-surface-hover hover:text-gray-100",
                onclick: onClose,
            }, closeIcon({class: "h-4 w-4"}))),
        div({class: "app-scroll min-h-0 flex-1 overflow-y-auto px-4 py-4"}, div({class: "flex flex-col gap-4"}, ...body))));

export const copyButton = (value, testid = "user-link-copy", label = "Copy") => {
    const copied = van.state(false);
    return button({
        type: "button",
        class: "auth-wbtn inline-flex h-7 flex-none cursor-pointer items-center gap-1 rounded-md px-2 text-[11px]",
        "data-testid": testid,
        onclick: async () => {
            try { await navigator.clipboard.writeText(value); } catch {}
            copied.val = true;
            setTimeout(() => { copied.val = false; }, 1500);
        },
    }, () => copied.val ? checkIcon({class: "h-3 w-3 text-green-400"}) : copyIcon({class: "h-3 w-3"}), () => copied.val ? "Copied" : label);
};

// An icon in a row of a list that copies a text and shows a tick for a
// moment. text is the text, or a function that gives it or a promise of it.
export const copyIconButton = ({text, title, testid, icon = copyIcon}) => {
    const copied = van.state(false);
    return button({
        type: "button",
        title,
        "aria-label": title,
        "data-testid": testid,
        class: "inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded text-gray-500 hover:bg-surface hover:text-gray-100 slate:hover:bg-white/[0.06] graphite:hover:bg-white/[0.06]",
        onclick: async () => {
            try {
                await navigator.clipboard.writeText(typeof text === "function" ? await text() : text);
            } catch {
                return;
            }
            copied.val = true;
            setTimeout(() => { copied.val = false; }, 1500);
        },
    }, () => copied.val ? checkIcon({class: "h-3.5 w-3.5 text-green-400"}) : icon({class: "h-3.5 w-3.5"}));
};

const linkPanel = ({kind, created, text, onClose}) => {
    const url = linkUrl(kind, created.token, window.location.origin);
    const days = daysLeft(created.expiresAt);
    return div({class: "flex flex-col gap-4"},
        notice("ok", text),
        div({class: "flex flex-col gap-1.5"},
            span({class: "auth-label"}, "Link"),
            div({class: "flex items-center gap-2 rounded-lg border border-gray-700 bg-gray-950/60 py-1.5 pl-3 pr-1.5"},
                span({class: "min-w-0 flex-1 truncate font-mono text-xs text-gray-200", "data-testid": "user-link"}, url),
                copyButton(url)),
            p({class: "text-[11px] text-gray-500"},
                `Expires in ${days} day${days === 1 ? "" : "s"}. It can be copied again from the Invites tab.`)),
        actionRow(actionButton("Done", onClose, {primary: true, testid: "user-link-done"})));
};

const grantChip = (chip, onRemove) => span(
    {class: `inline-flex items-center gap-1.5 rounded border px-1.5 py-px text-[11px] ` +
        (chip.template ? "border-blue-500/30 bg-blue-500/10 text-gray-300" : "border-gray-700 bg-gray-950/40 text-gray-400")},
    span({class: `font-medium ${chip.template ? "text-blue-300" : "text-gray-200"}`}, chip.label),
    chip.detail ? span({class: "text-gray-400"}, chip.template ? `(${chip.detail})` : chip.detail) : "",
    button({
        type: "button",
        title: "Remove",
        "aria-label": `Remove ${chip.label}`,
        class: "inline-flex h-3.5 w-3.5 items-center justify-center rounded text-gray-500 hover:text-red-400 cursor-pointer",
        onclick: onRemove,
    }, closeIcon({class: "w-3 h-3"})),
);

// grantPicker edits a list of grant sources: the grants an invite offers, or
// the grants an approval gives.
const grantPicker = ({initial = [], templates, spaces, spaceNames, openMenu, empty}) => {
    const list = van.state(initial.map((source) => ({source})));
    const adding = van.state(false);
    const describe = (source) => describeGrant({grant: source}, new Map((templates() || []).map((t) => [Number(t.id), t])), spaceNames());

    const addPanel = () => {
        const editor = grantEditor({templates, spaces, spaceNames, openMenu, menuPrefix: "user-link"});
        const addError = van.state("");
        return div({class: "flex flex-col gap-3 rounded-md border border-gray-700/60 bg-gray-950/30 p-3", "data-testid": "user-link-add-grant"},
            editor.node,
            () => addError.val ? p({class: "text-xs text-red-400"}, addError.val) : "",
            div({class: "flex items-center justify-end gap-2"},
                quietButton("Cancel", () => { adding.val = false; }),
                actionButton("Add", () => {
                    try {
                        list.val = [...list.val, {source: editor.build()}];
                        adding.val = false;
                    } catch (e) {
                        addError.val = e.message;
                    }
                }, {primary: true, testid: "user-link-add-grant-confirm"})));
    };

    const node = div({class: "flex flex-col gap-2"},
        () => list.val.length
            ? div({class: "flex flex-wrap items-center gap-1.5"},
                ...list.val.map((entry) => grantChip(describe(entry.source), () => { list.val = list.val.filter((g) => g !== entry); })))
            : p({class: "text-xs text-gray-500"}, empty),
        () => adding.val ? addPanel() : button({
            type: "button",
            class: "inline-flex w-max cursor-pointer items-center gap-1 rounded-md border border-dashed border-gray-600 px-2 py-1 text-xs text-gray-300 hover:border-gray-400 hover:text-gray-100",
            "data-testid": "user-link-add-grant-open",
            onclick: () => { adding.val = true; },
        }, plusIcon({class: "w-3 h-3"}), "Add privilege"));
    return {node, sources: () => list.val.map((g) => g.source)};
};

export const runner = (error) => async (work) => {
    error.val = "";
    try {
        await work();
    } catch (e) {
        error.val = e?.message || "Something went wrong.";
    }
};

export const numberField = (state, attrs) => input({
    class: "text-input w-24 text-sm",
    type: "number",
    min: 1,
    value: state,
    oninput: (e) => { state.val = e.target.value; },
    ...attrs,
});

export const field = (label, hint, control) => div({class: "grid gap-2 px-3 py-2.5 sm:grid-cols-[7rem_1fr] sm:items-start"},
    span({class: "auth-label pt-2"}, label),
    div({class: "flex min-w-0 flex-col gap-1.5"}, control, hint ? p({class: "text-[11px] text-gray-500"}, hint) : ""));

const choiceCard = ({icon, title, text, testid, onclick}) => button({
    type: "button",
    class: "flex cursor-pointer flex-col items-start gap-2 rounded-lg border border-gray-700/60 bg-gray-950/30 p-4 text-left hover:border-gray-500 hover:bg-surface-hover",
    "data-testid": testid,
    onclick,
},
    span({class: "inline-flex items-center gap-2 text-sm font-semibold text-gray-100"}, icon, title),
    span({class: "text-xs text-gray-400"}, text));

// The first step of the toolbar button: which of the two links to make.
export function linkChoiceOverlay({onInvite, onRecover, onClose}) {
    return frame({title: "Invite or recover a user", testid: "link-choice-overlay", onClose},
        div({class: "grid gap-3 sm:grid-cols-2"},
            choiceCard({
                icon: plusIcon({class: "h-4 w-4"}),
                title: "Invite new users",
                text: "A link that anyone you share it with follows to create an account. Each account is locked until a cluster admin approves it.",
                testid: "link-choice-invite",
                onclick: onInvite,
            }),
            choiceCard({
                icon: lifeBuoyIcon({class: "h-4 w-4"}),
                title: "Recover a user",
                text: "A link that lets one existing user set new credentials, once. For someone who lost a password or a passkey.",
                testid: "link-choice-recover",
                onclick: onRecover,
            })));
}

// An invite is a link that many may follow. Each of them makes a user who is
// locked until a cluster admin approves it; the grants here are what the
// approver is offered for those users, and the approver may change them.
export function inviteOverlay({templates, spaces, spaceNames, onClose, onBack}) {
    const error = van.state("");
    const created = van.state(null);
    const label = van.state("");
    const maxUses = van.state(String(DEFAULT_LINK_USES));
    const days = van.state(String(DEFAULT_INVITE_DAYS));
    const openMenu = van.state(null);
    const run = runner(error);
    const grants = grantPicker({templates, spaces, spaceNames, openMenu,
        empty: "None offered. The approver chooses what each user is given."});

    const create = () => run(async () => {
        const uses = linkUses(maxUses.val, "users");
        const expiresInDays = Number(days.val);
        if (!(Number.isInteger(expiresInDays) && expiresInDays >= 1 && expiresInDays <= MAX_INVITE_DAYS)) throw new Error(`The link expires in 1 to ${MAX_INVITE_DAYS} days.`);
        created.val = await capi.postV1UserInvitesCreate({label: label.val.trim(), maxUses: uses, expiresInDays, grants: grants.sources()});
    });

    const formPanel = div({class: "flex flex-col gap-5"},
        section("Invite", null,
            div({class: "divide-y divide-gray-800 rounded-md border border-gray-700/60 bg-gray-950/30"},
                field("Label", "A note for the invites list, such as who the link is for.",
                    input({class: "text-input text-sm", type: "text", placeholder: "e.g. platform team", autocomplete: "off", "data-testid": "invite-label-input",
                        value: label, oninput: (e) => { label.val = e.target.value; }})),
                field("Users", `How many users the link may make, up to ${MAX_LINK_USES}.`,
                    numberField(maxUses, {max: MAX_LINK_USES, "data-testid": "invite-max-uses-input"})),
                field("Expires in", `Days, up to ${MAX_INVITE_DAYS}.`,
                    numberField(days, {max: MAX_INVITE_DAYS, "data-testid": "invite-days-input"})))),
        section("Offered privileges", "what the approver is offered for a user of this invite", grants.node),
        actionRow(
            onBack ? quietButton("Back", onBack, "invite-back") : quietButton("Cancel", onClose, "invite-cancel"),
            actionButton("Create invite link", create, {primary: true, testid: "invite-create"})));

    return frame({title: "Invite users", testid: "invite-overlay", onClose},
        () => error.val ? notice("error", error.val) : "",
        () => created.val
            ? linkPanel({kind: "invite", created: created.val, onClose,
                text: "Whoever follows this link chooses a username and credentials. The account is locked until a cluster admin approves it."})
            : formPanel,
        menuBackdrop(openMenu));
}

// Approving a locked user makes it active. A user who followed an invite is
// given grants in the same write, starting from what the invite offers. A
// user in recovery keeps the grants it had.
export function approveOverlay({user, invite, templates, spaces, spaceNames, onClose}) {
    const error = van.state("");
    const openMenu = van.state(null);
    const run = runner(error);
    const who = user.name || `user ${user.id}`;
    const recovering = userRecovering(user);
    const grants = recovering ? null : grantPicker({initial: invite?.grants || [], templates, spaces, spaceNames, openMenu,
        empty: "None. The user will see only what the grants for all users allow."});

    const approve = () => run(async () => {
        await approveUser(user.id, grants ? grants.sources() : []);
        onClose();
    });

    return frame({title: `Approve ${who}`, testid: "approve-overlay", onClose},
        () => error.val ? notice("error", error.val) : "",
        recovering
            ? p({class: "text-sm text-gray-300"},
                `${who} set new credentials with a recovery link. Approve only if you know that ${who} did this: `,
                "from then on the new credentials sign in with every grant the account holds.")
            : div({class: "flex flex-col gap-5"},
                p({class: "text-sm text-gray-300"},
                    `${who} followed ${invite?.label ? `the invite ${invite.label}` : "an invite"} and waits to be let in.`),
                section("Privileges", "given with the approval", grants.node)),
        actionRow(
            quietButton("Cancel", onClose, "approve-cancel"),
            actionButton("Approve", approve, {primary: true, testid: "approve-confirm"})),
        menuBackdrop(openMenu));
}

// A recovery link lets one user set new credentials, once. The account is
// untouched until the link is followed. With no user given, the dialog asks
// which user, among those an invite is not still waiting on.
export function recoveryOverlay({user, users = [], onClose, onBack}) {
    const error = van.state("");
    const created = van.state(null);
    const run = runner(error);
    const choices = user ? [user] : users.filter((u) => !userUnapproved(u));
    const picked = van.state(user || null);
    const nameOf = (u) => u.name || `user ${u.id}`;
    const who = () => picked.val ? nameOf(picked.val) : "the user";

    const create = () => run(async () => {
        created.val = await capi.postV1UserRecoveriesCreate({userId: picked.val.id});
    });

    const picker = () => div({class: "flex items-center gap-3"},
        span({class: "auth-label"}, "User"),
        select({
            class: "input min-w-56 text-sm",
            "data-testid": "recovery-user-select",
            onchange: (e) => { picked.val = choices.find((u) => u.id === Number(e.target.value)) || null; },
        }, option({value: "", selected: true, disabled: true}, "Choose a user"), ...choices.map((u) => option({value: u.id}, nameOf(u)))));

    return frame({title: user ? `Recover ${nameOf(user)}` : "Recover a user", testid: "recovery-overlay", onClose},
        () => error.val ? notice("error", error.val) : "",
        () => created.val
            ? linkPanel({kind: "recovery", created: created.val, onClose,
                text: `${who()} can follow this link once to set new credentials. The account is then locked until a cluster admin approves it.`})
            : div({class: "flex flex-col gap-4"},
                user ? "" : picker(),
                p({class: "text-sm text-gray-300"},
                    () => `Create a link that lets ${who()} set new credentials. Nothing about the account changes until the link is followed. ` +
                    "When it is, every passkey and session of the account is dropped and the account is locked until a cluster admin approves it."),
                actionRow(
                    onBack ? quietButton("Back", onBack, "recovery-back") : quietButton("Cancel", onClose, "recovery-cancel"),
                    actionButton("Create recovery link", create, {primary: true, testid: "recovery-create", disabledWhen: () => !picked.val}))));
}
