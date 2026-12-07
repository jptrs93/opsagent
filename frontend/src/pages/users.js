// The Users & access page: a top tab strip in the Deployments page's style
// with the pinned tabs Users, Grants, Grant templates and Service accounts
// (pages/serviceAccounts.js), each with a toolbar on the 30px baseline. A user's row carries the grants that list it;
// the Grants table carries every grant, the ones for all users included.
// Every rule pill, grant template name and grant chip opens the rule
// explainer (components/ruleExplainer.js) on click. A user comes into
// existence by following an invite and is locked until a cluster admin
// approves it; a recovery link locks a user the same way. A cluster admin
// has the Invites tab, with the invites and the recovery links, and the
// controls that approve, reject and recover a user. The You tab is the
// signed-in user's own account.
import van from "vanjs-core";
import {AUTHZ_GRANT, AUTHZ_GRANT_TEMPLATE, USER_INVITE, USER_RECOVERY} from "../state/tree.js";
import {rejectUser, remove, revokeLink as revokeLinkWrite, update, write} from "../state/write.js";
import {loginS} from "../state/login.js";
import {authzGrantsS, authzTemplatesS, serviceAccountsS, spacesS, userInvitesS, userRecoveriesS, usersMapS} from "../state/deployments.js";
import {
    describeGrant, describeGrantUsers, exactUsersSelector, grantForAllUsers, grantRevokeBlock, grantRule, grantTemplateId,
    grantUserIds, groupGrantsByUser, isClusterAdminGrant, templateArguments,
} from "../lib/authz.js";
import {grantSubject} from "../lib/authzExplain.js";
import {grantOverlay, grantTemplateOverlay} from "../components/accessEditors.js";
import {accountPanel} from "../components/accountPanel.js";
import {serviceAccountsPage} from "./serviceAccounts.js";
import {approveOverlay, inviteOverlay, linkChoiceOverlay, recoveryOverlay} from "../components/userLinks.js";
import {copyAction, denseTable, emptyRow, rowAction, rowActions, sectionButton, sectionHead, statusCell, tdCell, thCell} from "../components/accessTable.js";
import {inviteStatus, inviteUses, linkUrl, recoveryStatus, recoveryToken, userInviteToken, userLocked, userRecovering, userUnapproved} from "../lib/userLinks.js";
import {formatDate, formatHistoryTime} from "../lib/date.js";
import {authorDisplayName} from "../lib/users.js";
import {ruleDisplay} from "../components/ruleDisplay.js";
import {tabButton, tabPanel, tabStrip} from "../components/tabs.js";
import {closeExplainer, explainable, explainerWidth, mountExplainerLayer, renderExplainer} from "../components/ruleExplainer.js";
import {closeIcon, editIcon, infoIcon, lifeBuoyIcon, lockIcon, plusIcon, searchIcon, trashIcon} from "../lib/icons.js";

const {div, p, span, input, button, table, thead, tbody, tr, th, td, colgroup, col, h2} = van.tags;

const USERS = "users";
const TEMPLATES = "templates";
const GRANTS = "grants";
const INVITES = "invites";
const ACCOUNTS = "accounts";
const YOU = "you";

const sortedUsers = () => [...usersMapS.val.entries()]
    .map(([id, user]) => ({
        id: Number(id),
        name: user?.name || "",
        createdAt: Number(user?.createdAt || 0),
        status: Number(user?.status || 0),
        invite: Number(user?.invite || 0),
    }))
    .sort((a, b) => a.id - b.id);

const liveSpaces = () => (spacesS.val || []).filter((space) => space && !space.deleted);
const spaceNameMap = () => new Map(liveSpaces().map((space) => [Number(space.id), space.name || `space ${space.id}`]));
const templatesById = () => new Map((authzTemplatesS.val || []).map((t) => [Number(t.id), t]));
const argNamesOf = (template) => new Map(templateArguments(template).map((a) => [a.id, a.name]));

export function usersPage({account, isAdmin = () => false} = {}) {
    mountExplainerLayer();
    const activeTab = van.state(USERS);
    const userSearch = van.state("");
    const templateSearch = van.state("");
    const grantSearch = van.state("");
    const error = van.state(null);
    // One overlay at a time: {type: "template", record} | {type: "grant", user, record}
    // | {type: "link"} | {type: "invite", chosen} | {type: "approve", user} | {type: "recovery", user, chosen} | {type: "confirm", ...}.
    const overlayS = van.state(null);
    const userName = (id) => usersMapS.val.get(Number(id))?.name || `user ${id}`;
    const accountName = (id) => {
        const account = (serviceAccountsS.val || []).find((a) => a.id === Number(id));
        return `service account ${account ? account.name : id}`;
    };

    // An explanation stays with the tab it was opened on, and a dialog opened
    // from a chip (revoke, grant) takes its place.
    van.derive(() => { if (overlayS.val) closeExplainer(); });
    van.derive(() => { activeTab.val; closeExplainer(); });

    const run = async (action) => {
        try {
            error.val = null;
            await action();
        } catch (e) {
            error.val = e.message;
        }
    };

    // --- explainers ----------------------------------------------------------

    // explainPill makes a rule pill from ruleDisplay (built without its native
    // tooltips, since the card carries the grammar) the trigger of its own
    // explanation. `subject()` runs at open time so the explanation sees the
    // current spaces.
    const explainPill = (wrap, subject) => {
        const pill = wrap.firstElementChild;
        explainable(pill, (openState) => renderExplainer(subject(), openState), {
            width: () => explainerWidth(subject()),
        });
        return wrap;
    };

    // The card's header is one line naming what is explained.
    const templateRulePill = (rule, record, index) => explainPill(
        ruleDisplay(rule, {spaceNames: spaceNameMap(), argNames: argNamesOf(record.spec), titles: false}),
        () => ({
            kind: "template",
            subtitle: `Rule ${index + 1} of ${record.name}`,
            rules: [rule],
            spaceNames: spaceNameMap(),
            spaces: liveSpaces(),
            argNames: argNamesOf(record.spec),
        }));

    const grantRulePill = (grant) => explainPill(
        ruleDisplay(grantRule(grant), {spaceNames: spaceNameMap(), titles: false}),
        () => grantSubject(grant, {templatesById: templatesById(), spaceNames: spaceNameMap(), spaces: liveSpaces()}));

    // A grant template's name explains the whole template: every rule
    // together, so the access table is their union with a Rule tab per rule
    // on the left.
    const templateName = (record) => {
        // Same radius as a rule pill and a border of its own, so the hover
        // border and the open ring read the same; the negative margin keeps
        // the text on the column's left edge.
        const el = span({class: "-mx-[5px] truncate rounded-md border border-transparent px-1 text-gray-200", "data-testid": `template-name-${record.id}`}, record.name);
        const rules = record.spec?.rules || [];
        const subject = () => ({
            kind: "template",
            subtitle: `Grant template ${record.name}`,
            rules,
            spaceNames: spaceNameMap(),
            spaces: liveSpaces(),
            argNames: argNamesOf(record.spec),
        });
        return explainable(el, (openState) => renderExplainer(subject(), openState), {
            width: () => explainerWidth(subject()),
            label: `Explain grant template ${record.name}`,
        });
    };

    // --- overlays -----------------------------------------------------------

    const smallButton = (text, onclick, tone = "bg-gray-700 text-gray-200 hover:bg-gray-600", testid) => button({
        type: "button",
        class: `text-xs px-3 py-1 rounded-md font-medium ${tone} cursor-pointer`,
        ...(testid ? {"data-testid": testid} : {}),
        onclick,
    }, text);

    const rowButton = (text, onclick, tone = "bg-gray-700 text-gray-200 hover:bg-gray-600", testid) => button({
        type: "button",
        class: `inline-flex h-5 items-center rounded px-2 text-[11px] font-medium ${tone} cursor-pointer`,
        ...(testid ? {"data-testid": testid} : {}),
        onclick,
    }, text);

    const confirmOverlay = ({title, body, confirmLabel, onConfirm}) => div(
        {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
        div({class: "dialog access-dialog w-full max-w-md flex flex-col gap-4 p-4"},
            h2({class: "text-base font-semibold"}, title),
            p({class: "text-sm text-gray-300"}, body),
            div({class: "flex items-center justify-end gap-2"},
                smallButton("Cancel", () => { overlayS.val = null; }),
                smallButton(confirmLabel || "Delete", () => run(async () => {
                    await onConfirm();
                    overlayS.val = null;
                }), "bg-red-600 text-white hover:bg-red-500"))),
    );

    const overlay = () => {
        const active = overlayS.val;
        if (!active) return "";
        const close = () => { overlayS.val = null; };
        const shared = {spaces: liveSpaces, spaceNames: spaceNameMap, onClose: close};
        if (active.type === "template") return grantTemplateOverlay({record: active.record, ...shared});
        if (active.type === "grant") {
            return grantOverlay({
                record: active.record, user: active.user, serviceAccount: active.serviceAccount, users: sortedUsers,
                serviceAccounts: () => serviceAccountsS.val, templates: () => authzTemplatesS.val, ...shared,
            });
        }
        const linkShared = {templates: () => authzTemplatesS.val, ...shared};
        const back = active.chosen ? () => { overlayS.val = {type: "link"}; } : undefined;
        if (active.type === "link") {
            return linkChoiceOverlay({
                onInvite: () => { overlayS.val = {type: "invite", chosen: true}; },
                onRecover: () => { overlayS.val = {type: "recovery", chosen: true}; },
                onClose: close,
            });
        }
        if (active.type === "invite") return inviteOverlay({...linkShared, onBack: back});
        if (active.type === "approve") {
            return approveOverlay({user: active.user, invite: (userInvitesS.val || []).find((i) => Number(i.id) === active.user.invite), ...linkShared});
        }
        if (active.type === "recovery") return recoveryOverlay({user: active.user, users: sortedUsers(), onClose: close, onBack: back});
        if (active.type === "confirm") return confirmOverlay(active);
        return "";
    };

    // --- shared table pieces ------------------------------------------------

    const iconButton = (icon, title, onclick, hoverClass = "hover:text-gray-100", testid) => button({
        type: "button",
        title,
        "aria-label": title,
        ...(testid ? {"data-testid": testid} : {}),
        class: `inline-flex h-5 w-5 items-center justify-center rounded text-gray-500 hover:bg-surface slate:hover:bg-white/[0.06] graphite:hover:bg-white/[0.06] ${hoverClass} cursor-pointer`,
        onclick,
    }, icon);

    const headerRow = (...labels) => thead(tr(
        {class: "access-head"},
        ...labels.map(([text, cls]) => th({class: `col-head ${cls || ""}`}, text)),
    ));

    const emptyLine = (text) => p({class: "px-3 py-3 text-sm text-gray-400"}, text);

    const searchBox = (state, placeholder) => div({class: "relative"},
        searchIcon({class: "pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-gray-500"}),
        input({
            class: "text-input search-input search-input-iconed toolbar-input",
            type: "search",
            placeholder,
            "aria-label": placeholder,
            value: state,
            oninput: (e) => { state.val = e.target.value; },
        }));

    const toolbar = (...children) => div(
        {class: "page-toolbar gap-2 classic:py-2"},
        ...children,
    );

    const toolbarButton = (text, onclick, attrs = {}, primary = false) => button({
        type: "button",
        class: `access-toolbar-button ${primary ? "access-toolbar-primary" : ""}`,
        onclick,
        ...attrs,
    }, plusIcon({class: "w-3.5 h-3.5"}), text);

    // The hint under each toolbar says how to open an explanation; it is the
    // one line of help the page carries, and the explainer does the rest.
    const readingHint = (what) => div(
        {class: "access-hint"},
        infoIcon({class: "h-3 w-3 flex-none"}),
        `Click a ${what} to see exactly what it allows.`,
    );

    // --- users tab ------------------------------------------------------------

    const filteredUsers = () => {
        const query = userSearch.val.trim().toLowerCase();
        const users = sortedUsers();
        return query ? users.filter((user) => user.name.toLowerCase().includes(query)) : users;
    };

    const revokeControl = (user, grant, chip) => {
        const templates = templatesById();
        const blocked = grantRevokeBlock(grant, {
            grants: authzGrantsS.val,
            templatesById: templates,
            selfUserId: Number(loginS.val?.userId || 0),
            userId: user.id,
        });
        const who = user.name || `user ${user.id}`;
        if (blocked) {
            return span({
                title: blocked,
                "aria-label": `${chip.label} cannot be revoked from ${who}`,
                class: "inline-flex h-3.5 w-3.5 items-center justify-center rounded text-gray-600 cursor-not-allowed",
                onclick: (e) => e.stopPropagation(),
            }, lockIcon({class: "w-2.5 h-2.5"}));
        }
        // A grant that lists other users too stays, without this user.
        const remaining = grantUserIds(grant).filter((id) => id !== user.id);
        const revoke = () => remaining.length
            ? write(update(AUTHZ_GRANT, grant.id, entity => { entity.users = exactUsersSelector(remaining); }, {blockSeq: grant.blockSeq}))
            : write(remove(AUTHZ_GRANT, grant.id));
        return button({
            type: "button",
            title: remaining.length ? `Remove ${who} from this grant` : "Revoke grant",
            "aria-label": `Revoke ${chip.label} from ${who}`,
            class: "inline-flex h-3.5 w-3.5 items-center justify-center rounded text-gray-500 hover:text-red-400 cursor-pointer",
            onclick: (e) => {
                // The chip around this button opens the explainer on click.
                e.stopPropagation();
                if (!isClusterAdminGrant(grant, templates)) return run(revoke);
                overlayS.val = {
                    type: "confirm",
                    title: "Revoke cluster_admin",
                    body: `Remove the cluster_admin grant from ${who}? They keep only their remaining grants, ` +
                        "which may leave them with no access at all.",
                    confirmLabel: "Revoke",
                    onConfirm: revoke,
                };
            },
        }, closeIcon({class: "w-3 h-3"}));
    };

    // A grant chip explains the whole grant: the template's rules with the
    // bound arguments filled in, or the direct rule.
    const grantChip = (user, grant) => {
        const chip = describeGrant(grant, templatesById(), spaceNameMap());
        const el = span(
            {class: `access-chip ${chip.template ? "access-chip-role" : "access-chip-direct"} ${grant.disabled ? "opacity-50" : ""}`,
                "data-testid": `grant-chip-${grant.id}`},
            span({class: "access-chip-label"}, grant.name ? `${grant.name}: ${chip.label}` : chip.label),
            grant.disabled ? span({class: "access-chip-detail"}, "disabled") : "",
            chip.detail ? span({class: "access-chip-detail"}, chip.template ? `(${chip.detail})` : chip.detail) : "",
            revokeControl(user, grant, chip),
        );
        const subject = () => grantSubject(grant, {templatesById: templatesById(), spaceNames: spaceNameMap(), spaces: liveSpaces()});
        return explainable(el, (openState) => renderExplainer(subject(), openState), {
            width: () => explainerWidth(subject()),
            label: `Explain ${chip.label} granted to ${user.name || user.id}`,
        });
    };

    const userRow = (user, grantsByUser) => {
        const isSelf = Number(loginS.val?.userId || 0) === user.id;
        const grants = grantsByUser.get(user.id) || [];
        return tr(
            {class: "access-row align-middle", "data-testid": `user-row-${user.id}`},
            td({class: "min-w-0"},
                div({class: "flex items-center gap-2 min-w-0"},
                    span({class: "truncate text-gray-200"}, user.name || `user ${user.id}`),
                    isSelf ? span({class: "access-badge access-badge-quiet"}, "you") : "",
                    userUnapproved(user) ? span(
                        {class: "access-badge bg-amber-500/15 text-amber-300", title: "Followed an invite and waits for a cluster admin to approve"},
                        "awaiting approval") : "",
                    userRecovering(user) ? span(
                        {class: "access-badge bg-amber-500/15 text-amber-300", title: "Set new credentials with a recovery link and waits for a cluster admin to approve"},
                        "recovering") : "")),
            td({class: "text-gray-400 whitespace-nowrap tabular-nums"}, String(user.id)),
            td({class: "text-gray-400 whitespace-nowrap"}, formatDate(new Date(user.createdAt), "—")),
            td(
                div({class: "flex flex-wrap items-center gap-1"},
                    ...grants.map((grant) => grantChip(user, grant)),
                    userUnapproved(user) ? "" : button({
                        type: "button",
                        title: `Grant access to ${user.name || user.id}`,
                        "aria-label": `Grant access to ${user.name || user.id}`,
                        class: "access-add",
                        onclick: () => { overlayS.val = {type: "grant", user}; },
                    }, plusIcon({class: "w-3 h-3"})))),
            td({class: "pl-2 text-right whitespace-nowrap w-px classic:pr-0"}, () => isAdmin() ? userActions(user) : ""),
        );
    };

    // What a cluster admin does with a user: approve or reject a locked one,
    // or make a recovery link for one who is not waiting on an invite.
    const userActions = (user) => {
        const who = user.name || `user ${user.id}`;
        return div({class: "flex items-center justify-end gap-1"},
            userLocked(user) ? rowButton("Approve", () => { overlayS.val = {type: "approve", user}; },
                "bg-green-600/80 text-white hover:bg-green-500", `user-approve-${user.id}`) : "",
            userUnapproved(user) ? rowButton("Reject", () => {
                overlayS.val = {
                    type: "confirm",
                    title: `Reject ${who}`,
                    body: `Reject ${who}? The account was never approved. It can no longer sign in, and the username is free again.`,
                    confirmLabel: "Reject",
                    onConfirm: () => rejectUser(user.id),
                };
            }, undefined, `user-reject-${user.id}`) : "",
            userUnapproved(user) ? "" : iconButton(lifeBuoyIcon({class: "w-3.5 h-3.5"}), `Create a recovery link for ${who}`,
                () => { overlayS.val = {type: "recovery", user}; }, "hover:text-gray-100", `user-recover-${user.id}`));
    };

    const usersTable = () => {
        const visible = filteredUsers();
        if (!visible.length) return emptyLine(userSearch.val.trim() ? "No users match your search." : "No users yet.");
        const grantsByUser = groupGrantsByUser(authzGrantsS.val);
        return div({class: "access-table-wrap"},
            table({class: "w-full table-fixed text-[13px]"},
                colgroup(col({style: "width:22%"}), col({style: "width:5%"}), col({style: "width:11%"}), col({style: "width:50%"}), col({style: "width:12%"})),
                headerRow(["Name"], ["ID"], ["Joined"], ["Permissions"], ["", "w-px"]),
                tbody(...visible.map((user) => userRow(user, grantsByUser)))));
    };

    const inviteButton = (testid = "invite-users-button") => toolbarButton("Invite or recover user", () => { overlayS.val = {type: "link"}; }, {"data-testid": testid}, true);
    const madeBy = (author) => authorDisplayName(author) || "—";

    const usersPanel = div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "users-tab-panel"},
        toolbar(
            searchBox(userSearch, "Search users"),
            div({class: "flex-1"}),
            () => isAdmin() ? inviteButton() : ""),
        div({class: "app-scroll flex flex-1 min-h-0 flex-col overflow-y-auto"}, readingHint("permission"), usersTable),
    );

    // --- invites tab ----------------------------------------------------------

    const revokeLink = (what, onConfirm, testid) => rowAction({
        label: "Revoke",
        name: `Revoke ${what}`,
        tone: "access-action-danger",
        testid,
        onclick: () => {
            overlayS.val = {
                type: "confirm",
                title: `Revoke ${what}`,
                body: `Revoke ${what}? The link stops working. Users it already made are not changed.`,
                confirmLabel: "Revoke",
                onConfirm,
            };
        },
    });

    // An open link is copied from the state, which holds the key of its
    // link. A link of an earlier release holds none.
    const copyLink = (kind, token, what, testid) => token
        ? copyAction({label: "Copy link", name: `Copy ${what}`, text: linkUrl(kind, token, window.location.origin), testid})
        : "";

    const inviteRow = (invite) => {
        const status = inviteStatus(invite);
        const name = invite.label || `invite ${invite.id}`;
        return tr(
            {class: "access-tr", "data-testid": `invite-row-${invite.id}`},
            tdCell(`whitespace-nowrap ${invite.label ? "text-gray-300" : "text-gray-500"}`, name),
            tdCell("whitespace-nowrap text-gray-400", madeBy(invite.author)),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", span({"data-testid": `invite-uses-${invite.id}`}, inviteUses(invite))),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(invite.expiresAt)),
            statusCell(status, span({"data-testid": `invite-status-${invite.id}`}, status.label)),
            tdCell("w-px",
                status.open ? rowActions(
                    copyLink("invite", userInviteToken(invite), `the link of the invite ${name}`, `invite-copy-${invite.id}`),
                    revokeLink(`the invite ${name}`, () => revokeLinkWrite(USER_INVITE, invite.id), `invite-revoke-${invite.id}`)) : ""),
        );
    };

    const recoveryRow = (recovery) => {
        const status = recoveryStatus(recovery);
        const who = userName(recovery.userId);
        return tr(
            {class: "access-tr", "data-testid": `recovery-row-${recovery.id}`},
            tdCell("whitespace-nowrap text-gray-300", who),
            tdCell("whitespace-nowrap text-gray-400", madeBy(recovery.author)),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(recovery.createdAt)),
            tdCell("whitespace-nowrap text-gray-400 tabular-nums", formatHistoryTime(recovery.expiresAt)),
            statusCell(status, span({"data-testid": `recovery-status-${recovery.id}`}, status.label)),
            tdCell("w-px",
                status.open ? rowActions(
                    copyLink("recovery", recoveryToken(recovery), `the recovery link of ${who}`, `recovery-copy-${recovery.id}`),
                    revokeLink(`the recovery link of ${who}`, () => revokeLinkWrite(USER_RECOVERY, recovery.id), `recovery-revoke-${recovery.id}`)) : ""),
        );
    };

    const invitesPanel = div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "invites-tab-panel"},
        sectionHead("Invites",
            "Give an invite link to the people who are to join. Whoever follows it chooses a name and credentials, and waits for a cluster admin to approve. You can reuse the same link for many users. Only revoke it if you worry it has leaked.", "",
            sectionButton("Invite or recover user", () => { overlayS.val = {type: "link"}; }, "invites-tab-invite-button", plusIcon({class: "w-3.5 h-3.5"}))),
        () => {
            const invites = userInvitesS.val || [];
            return div(
                {class: "app-scroll max-h-56 flex-none overflow-y-auto", "data-testid": "invite-list"},
                denseTable(
                    [thCell("Invite"), thCell("Created by"), thCell("Users made"), thCell("Expires"), thCell("Status"), thCell("", "w-px")],
                    invites.length ? invites.map(inviteRow) : [emptyRow(6, "No invites yet")]));
        },
        sectionHead("Recovery links",
            "A recovery link lets one user set new credentials, once. The user then waits for a cluster admin to approve. Make one with Invite or recover user, or from a user's row on the Users tab.",
            "mt-5 border-t border-gray-800"),
        () => {
            const recoveries = userRecoveriesS.val || [];
            return div(
                {class: "app-scroll flex-1 min-h-0 overflow-y-auto", "data-testid": "recovery-list"},
                denseTable(
                    [thCell("User"), thCell("Created by"), thCell("Created"), thCell("Expires"), thCell("Status"), thCell("", "w-px")],
                    recoveries.length ? recoveries.map(recoveryRow) : [emptyRow(6, "No recovery links yet")]));
        },
    );

    // --- grant templates tab --------------------------------------------------

    const matchesTemplateSearch = (name) => {
        const query = templateSearch.val.trim().toLowerCase();
        return !query || (name || "").toLowerCase().includes(query);
    };

    const usedBy = (templateId) => {
        const names = new Set();
        for (const grant of authzGrantsS.val || []) {
            if (grantTemplateId(grant) !== Number(templateId)) continue;
            if (grantForAllUsers(grant)) names.add("all users");
            for (const id of grantUserIds(grant)) names.add(userName(id));
        }
        return [...names];
    };

    const templateRow = (record) => {
        const args = templateArguments(record.spec);
        const holders = usedBy(record.id);
        return tr(
            {class: "access-row align-top", "data-testid": `template-row-${record.id}`},
            td({class: "min-w-0"},
                div({class: "flex items-center gap-2 min-w-0"},
                    templateName(record),
                    record.builtin ? span({class: "access-badge access-badge-quiet"}, "built in") : "")),
            td({class: "access-rule-arg font-mono text-[11px]"},
                args.length ? args.map((a) => "${" + a.name + "}").join(", ") : span({class: "text-gray-600"}, "—")),
            td({class: "min-w-0"},
                div({class: "flex flex-col gap-1"},
                    ...(record.spec?.rules || []).map((rule, i) => templateRulePill(rule, record, i)))),
            td({class: "min-w-0"},
                holders.length
                    ? div({class: "flex flex-wrap gap-1"}, ...holders.map((name) => span({class: "access-tag"}, name)))
                    : span({class: "text-gray-600"}, "—")),
            td({class: "pl-2 text-right whitespace-nowrap w-px classic:pr-0"},
                record.builtin ? "" : div({class: "flex items-center justify-end gap-0.5"},
                    iconButton(editIcon({class: "w-3.5 h-3.5"}), `Edit grant template ${record.name}`,
                        () => { overlayS.val = {type: "template", record}; }),
                    iconButton(trashIcon({class: "w-3.5 h-3.5"}), `Delete grant template ${record.name}`,
                        () => {
                            overlayS.val = {
                                type: "confirm",
                                title: "Delete grant template",
                                body: holders.length
                                    ? `The grant template ${record.name} is granted to ${holders.join(", ")}. Revoke those grants first; a grant template that a grant refers to cannot be deleted.`
                                    : `Delete the grant template ${record.name}?`,
                                onConfirm: () => write(remove(AUTHZ_GRANT_TEMPLATE, record.id)),
                            };
                        }, "hover:text-red-400"))),
        );
    };

    const templatesTable = () => {
        const templates = (authzTemplatesS.val || []).filter((t) => matchesTemplateSearch(t.name));
        if (!templates.length) return emptyLine(templateSearch.val.trim() ? "No grant templates match your search." : "No grant templates yet.");
        return div({class: "access-table-wrap"},
            table({class: "w-full table-fixed text-[13px]"},
                colgroup(col({style: "width:15%"}), col({style: "width:9%"}), col({style: "width:58%"}), col({style: "width:12%"}), col({style: "width:6%"})),
                headerRow(["Name"], ["Arguments"], ["Rules"], ["Granted to"], ["", "w-px"]),
                tbody(...templates.map(templateRow))));
    };

    const templatesPanel = div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "templates-tab-panel"},
        toolbar(
            searchBox(templateSearch, "Search grant templates"),
            div({class: "flex-1"}),
            toolbarButton("New grant template", () => { overlayS.val = {type: "template", record: null}; }, {"data-testid": "new-template-button"}, true)),
        div({class: "app-scroll flex flex-1 min-h-0 flex-col overflow-y-auto"}, readingHint("rule or grant template name"), templatesTable),
    );

    // --- grants tab -----------------------------------------------------------

    const grantName = (grant) => grant.name || `grant ${grant.id}`;

    const setDisabled = (grant, disabled) =>
        write(update(AUTHZ_GRANT, grant.id, entity => { entity.disabled = disabled; }, {blockSeq: grant.blockSeq}));

    // A grant's status is a switch: a disabled grant stays in the table and
    // gives nothing. A built-in grant is always enabled and has no switch.
    const statusControl = (grant) => {
        if (grant.builtin) {
            return span({
                "data-testid": `grant-status-${grant.id}`,
                title: "A built-in grant is always enabled",
                class: "access-badge " + (grant.disabled ? "bg-gray-500/15 text-gray-400" : "bg-green-500/15 text-green-300"),
            }, grant.disabled ? "disabled" : "enabled");
        }
        const blocked = grant.disabled ? null : grantRevokeBlock(grant, {
            grants: authzGrantsS.val,
            templatesById: templatesById(),
            selfUserId: Number(loginS.val?.userId || 0),
        });
        return button({
            type: "button",
            "data-testid": `grant-status-${grant.id}`,
            disabled: Boolean(blocked),
            title: blocked || (grant.disabled ? "Enable this grant" : "Disable this grant"),
            "aria-label": `${grant.disabled ? "Enable" : "Disable"} ${grantName(grant)}`,
            class: `access-badge ${blocked ? "cursor-not-allowed" : "cursor-pointer"} ` +
                (grant.disabled ? "bg-gray-500/15 text-gray-400" : "bg-green-500/15 text-green-300"),
            onclick: () => run(() => setDisabled(grant, !grant.disabled)),
        }, grant.disabled ? "disabled" : "enabled");
    };

    const grantWhat = (grant) => {
        if (grantRule(grant)) return grantRulePill(grant);
        const chip = describeGrant(grant, templatesById(), spaceNameMap());
        const el = span(
            {class: "access-chip access-chip-role"},
            span({class: "access-chip-label"}, chip.label),
            chip.detail ? span({class: "access-chip-detail"}, `(${chip.detail})`) : "");
        const subject = () => grantSubject(grant, {templatesById: templatesById(), spaceNames: spaceNameMap(), spaces: liveSpaces()});
        return explainable(el, (openState) => renderExplainer(subject(), openState), {
            width: () => explainerWidth(subject()),
            label: `Explain ${grantName(grant)}`,
        });
    };

    const grantRow = (grant) => {
        const blocked = grantRevokeBlock(grant, {
            grants: authzGrantsS.val,
            templatesById: templatesById(),
            selfUserId: Number(loginS.val?.userId || 0),
        });
        const users = describeGrantUsers(grant, userName, accountName);
        return tr(
            {class: `access-row align-middle ${grant.disabled ? "opacity-60" : ""}`, "data-testid": `grant-row-${grant.id}`},
            td({class: "min-w-0"},
                div({class: "flex items-center gap-2 min-w-0"},
                    span({class: `truncate ${grant.name ? "text-gray-200" : "text-gray-500"}`, title: grant.name || ""}, grantName(grant)),
                    grant.builtin ? span({class: "access-badge access-badge-quiet"}, "built in") : "")),
            td({class: "min-w-0"}, div({class: "truncate text-gray-300", title: users}, users)),
            td({class: "min-w-0"}, grantWhat(grant)),
            td({class: "whitespace-nowrap"}, statusControl(grant)),
            td({class: "pl-2 text-right whitespace-nowrap w-px classic:pr-0"},
                grant.builtin ? "" : div({class: "flex items-center justify-end gap-0.5"},
                    iconButton(editIcon({class: "w-3.5 h-3.5"}), `Edit ${grantName(grant)}`,
                        () => { overlayS.val = {type: "grant", record: grant}; }),
                    blocked
                        ? span({title: blocked, class: "inline-flex h-5 w-5 items-center justify-center text-gray-600 cursor-not-allowed"},
                            lockIcon({class: "w-3 h-3"}))
                        : iconButton(trashIcon({class: "w-3.5 h-3.5"}), `Delete ${grantName(grant)}`,
                            () => {
                                overlayS.val = {
                                    type: "confirm",
                                    title: "Delete grant",
                                    body: `Delete ${grantName(grant)}? It applies to ${users}.`,
                                    onConfirm: () => write(remove(AUTHZ_GRANT, grant.id)),
                                };
                            }, "hover:text-red-400"))),
        );
    };

    const matchesGrantSearch = (grant) => {
        const query = grantSearch.val.trim().toLowerCase();
        if (!query) return true;
        const chip = describeGrant(grant, templatesById(), spaceNameMap());
        return [grant.name || "", describeGrantUsers(grant, userName, accountName), chip.label].some((text) => text.toLowerCase().includes(query));
    };

    const grantsTable = () => {
        const grants = (authzGrantsS.val || []).filter(matchesGrantSearch);
        if (!grants.length) {
            return emptyLine(grantSearch.val.trim() ? "No grants match your search."
                : "No grants. A grant applies a grant template or one rule to the users or the service accounts it selects.");
        }
        return div({class: "access-table-wrap"},
            table({class: "w-full table-fixed text-[13px]"},
                colgroup(col({style: "width:15%"}), col({style: "width:19%"}), col({style: "width:52%"}), col({style: "width:8%"}), col({style: "width:6%"})),
                headerRow(["Name"], ["Users"], ["Grants"], ["Status"], ["", "w-px"]),
                tbody(...grants.map(grantRow))));
    };

    const grantsPanel = div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "grants-tab-panel"},
        toolbar(
            searchBox(grantSearch, "Search grants"),
            div({class: "flex-1"}),
            toolbarButton("New grant", () => { overlayS.val = {type: "grant"}; }, {"data-testid": "new-grant-button"}, true)),
        div({class: "app-scroll flex flex-1 min-h-0 flex-col overflow-y-auto"}, readingHint("rule or grant template"), grantsTable),
    );

    const accountsPanel = serviceAccountsPage({onGrant: (serviceAccount) => { overlayS.val = {type: "grant", serviceAccount}; }});

    // --- tab strip ----------------------------------------------------------------

    const strip = tabStrip({label: "Users, grants, grant templates and service accounts"},
        tabButton({id: USERS, activeTab, title: "Users", testid: `users-tab-${USERS}`, count: () => String(sortedUsers().length)}),
        tabButton({id: GRANTS, activeTab, title: "Grants", testid: `users-tab-${GRANTS}`, count: () => String((authzGrantsS.val || []).length)}),
        tabButton({id: TEMPLATES, activeTab, title: "Grant templates", testid: `users-tab-${TEMPLATES}`, count: () => String((authzTemplatesS.val || []).length)}),
        tabButton({id: ACCOUNTS, activeTab, title: "Service accounts", testid: `users-tab-${ACCOUNTS}`, count: () => String((serviceAccountsS.val || []).length)}),
        span({class: () => isAdmin() ? "contents" : "hidden"},
            tabButton({id: INVITES, activeTab, title: "Invites", testid: `users-tab-${INVITES}`,
                count: () => String((userInvitesS.val || []).filter((i) => inviteStatus(i).open).length)})),
        account ? tabButton({id: YOU, activeTab, title: "You", testid: `users-tab-${YOU}`}) : "",
    );

    const youPanel = () => account ? accountPanel({
        self: () => account.self(Number(loginS.val?.userId || 0)),
        users: sortedUsers,
        grants: () => authzGrantsS.val || [],
        templates: () => authzTemplatesS.val || [],
        spaces: liveSpaces,
        spaceNames: spaceNameMap,
        actions: account.actions,
        onManageSessions: account.onManageSessions,
    }) : "";

    const panel = (id, content) => tabPanel(activeTab, id, content);

    return div(
        {class: "page", "data-testid": "users-page"},
        strip,
        div({class: "page-body flex flex-col"},
            () => error.val ? p(
                {class: "flex-none border-b border-red-500/30 bg-red-500/10 px-3 py-1.5 text-xs text-red-300"},
                `Error: ${error.val}`) : "",
            div({class: "relative min-h-0 min-w-0 flex-1"},
                panel(USERS, usersPanel),
                panel(TEMPLATES, templatesPanel),
                panel(GRANTS, grantsPanel),
                panel(ACCOUNTS, accountsPanel),
                panel(INVITES, invitesPanel),
                account ? panel(YOU, youPanel()) : "")),
        overlay,
    );
}
