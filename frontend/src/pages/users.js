// The Users & roles page: a top tab strip in the Deployments page's style
// with two pinned tabs, Users and Roles & grants, each with a toolbar on the
// 30px baseline. A user's row carries the grants that list it; the Grants
// table carries every grant, the ones for all users included. Every rule pill, role name and grant chip opens the rule
// explainer (components/ruleExplainer.js). Users come into existence through
// the Enrol or recover dialog here or on the login page; a user is pending
// until a session is first opened for it. The You tab is the signed-in
// user's own account.
import van from "vanjs-core";
import {capi} from "../capi/index.js";
import {loginS} from "../state/login.js";
import {authzGrantsS, authzTemplatesS, spacesS, usersMapS} from "../state/deployments.js";
import {
    describeGrant, describeGrantUsers, exactUsersSelector, grantFields, grantForAllUsers, grantRevokeBlock, grantRule, grantTemplateId,
    grantUserIds, groupGrantsByUser, isClusterAdminGrant, templateArguments,
} from "../lib/authz.js";
import {grantSubject} from "../lib/authzExplain.js";
import {grantOverlay, grantTemplateOverlay} from "../components/accessEditors.js";
import {accountPanel} from "../components/accountPanel.js";
import {formatDate} from "../lib/date.js";
import {ruleDisplay} from "../components/ruleDisplay.js";
import {explorerBand} from "../components/sectionBand.js";
import {tabButton, tabPanel, tabStrip} from "../components/tabs.js";
import {closeExplainer, explainable, explainerWidth, mountExplainerLayer, renderExplainer} from "../components/ruleExplainer.js";
import {closeIcon, editIcon, infoIcon, lockIcon, plusIcon, searchIcon, trashIcon} from "../lib/icons.js";

const {div, p, span, input, button, table, thead, tbody, tr, th, td, colgroup, col, h2} = van.tags;

const USERS = "users";
const RULES = "rules";
const YOU = "you";

const sortedUsers = () => [...usersMapS.val.entries()]
    .map(([id, user]) => ({
        id: Number(id),
        name: user?.name || "",
        createdAt: Number(user?.createdAt || 0),
        pending: !user?.activatedAt,
    }))
    .sort((a, b) => a.id - b.id);

const liveSpaces = () => (spacesS.val || []).filter((space) => space && !space.deleted);
const spaceNameMap = () => new Map(liveSpaces().map((space) => [Number(space.id), space.name || `space ${space.id}`]));
const templatesById = () => new Map((authzTemplatesS.val || []).map((t) => [Number(t.id), t]));
const argNamesOf = (template) => new Map(templateArguments(template).map((a) => [a.id, a.name]));

export function usersPage({enrol, account} = {}) {
    mountExplainerLayer();
    const activeTab = van.state(USERS);
    const userSearch = van.state("");
    const ruleSearch = van.state("");
    const error = van.state(null);
    // One overlay at a time: {type: "template", record} | {type: "grant", user, record}
    // | {type: "newUser"} | {type: "confirm", ...}.
    const overlayS = van.state(null);
    const open = {templates: van.state(true), grants: van.state(true)};
    const userName = (id) => usersMapS.val.get(Number(id))?.name || `user ${id}`;

    // A dialog opened from a chip (revoke, grant) takes the pointer with it,
    // so an explanation that is open, or about to open on hover, goes away.
    van.derive(() => { if (overlayS.val) closeExplainer(); });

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
    // explanation, with a hover accent so it reads as something to open.
    // `subject()` runs at open time so the explanation sees the current spaces.
    const explainPill = (wrap, subject) => {
        const pill = wrap.firstElementChild;
        pill.classList.add("transition-colors", "hover:border-blue-400/60");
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

    // A role's name explains the whole role: every rule together, so the
    // access table is their union with a Rule tab per rule on the left.
    const templateName = (record) => {
        // Same radius as a rule pill, so the pinned ring reads the same;
        // the negative margin keeps the text on the column's left edge.
        const el = span({class: "-mx-1 truncate rounded-md px-1 py-px text-gray-200 transition-colors hover:text-blue-300", "data-testid": `template-name-${record.id}`}, record.name);
        const rules = record.spec?.rules || [];
        const subject = () => ({
            kind: "template",
            subtitle: `Role ${record.name}`,
            rules,
            spaceNames: spaceNameMap(),
            spaces: liveSpaces(),
            argNames: argNamesOf(record.spec),
        });
        return explainable(el, (openState) => renderExplainer(subject(), openState), {
            width: () => explainerWidth(subject()),
            label: `Explain role ${record.name}`,
        });
    };

    // --- overlays -----------------------------------------------------------

    const smallButton = (text, onclick, tone = "bg-gray-700 text-gray-200 hover:bg-gray-600") => button({
        type: "button",
        class: `text-xs px-3 py-1 rounded-md font-medium ${tone} cursor-pointer`,
        onclick,
    }, text);

    const newUserOverlay = () => div(
        {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
        div({class: "dialog access-dialog w-full max-w-md flex flex-col gap-4 p-4"},
            h2({class: "text-base font-semibold"}, "New user"),
            p({class: "text-sm text-gray-300"},
                "Users are created at the login screen: sign in with the setup password and a new username, " +
                "then register a passkey. New users automatically receive the cluster_admin role."),
            div({class: "flex items-center justify-end"}, smallButton("Close", () => { overlayS.val = null; }))),
    );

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
        if (active.type === "grant") return grantOverlay({record: active.record, user: active.user, users: sortedUsers, templates: () => authzTemplatesS.val, ...shared});
        if (active.type === "newUser") return enrol ? enrol({onClose: close}) : newUserOverlay();
        if (active.type === "confirm") return confirmOverlay(active);
        return "";
    };

    // --- shared table pieces ------------------------------------------------

    const iconButton = (icon, title, onclick, hoverClass = "hover:text-gray-100") => button({
        type: "button",
        title,
        "aria-label": title,
        class: `inline-flex h-6 w-6 items-center justify-center rounded text-gray-500 hover:bg-surface slate:hover:bg-white/[0.06] graphite:hover:bg-white/[0.06] ${hoverClass} cursor-pointer`,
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
        `Hover a ${what} to see exactly what it allows; click to keep the explanation open.`,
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
            ? capi.postV1AccessGrantsUpdate({...grantFields(grant), users: exactUsersSelector(remaining)})
            : capi.postV1AccessGrantsDelete({id: grant.id});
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
                    body: `Remove the cluster_admin role from ${who}? They keep only their remaining grants, ` +
                        "which may leave them with no access at all.",
                    confirmLabel: "Revoke",
                    onConfirm: revoke,
                };
            },
        }, closeIcon({class: "w-3 h-3"}));
    };

    // A grant chip explains the whole grant: the role's rules with the bound
    // arguments filled in, or the direct rule.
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
                    user.pending ? span(
                        {class: "access-badge bg-amber-500/15 text-amber-300", title: "Has not signed in yet"},
                        "pending") : "")),
            td({class: "text-gray-400 whitespace-nowrap tabular-nums"}, String(user.id)),
            td({class: "text-gray-400 whitespace-nowrap"}, formatDate(new Date(user.createdAt), "—")),
            td(
                div({class: "flex flex-wrap items-center gap-1"},
                    ...grants.map((grant) => grantChip(user, grant)),
                    button({
                        type: "button",
                        title: `Grant access to ${user.name || user.id}`,
                        "aria-label": `Grant access to ${user.name || user.id}`,
                        class: "access-add",
                        onclick: () => { overlayS.val = {type: "grant", user}; },
                    }, plusIcon({class: "w-3 h-3"})))),
        );
    };

    const usersTable = () => {
        const visible = filteredUsers();
        if (!visible.length) return emptyLine(userSearch.val.trim() ? "No users match your search." : "No users yet.");
        const grantsByUser = groupGrantsByUser(authzGrantsS.val);
        return div({class: "access-table-wrap"},
            table({class: "w-full table-fixed text-[13px]"},
                colgroup(col({style: "width:18%"}), col({style: "width:5%"}), col({style: "width:11%"}), col({style: "width:66%"})),
                headerRow(["Name"], ["ID"], ["Joined"], ["Permissions"]),
                tbody(...visible.map((user) => userRow(user, grantsByUser)))));
    };

    const usersPanel = div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "users-tab-panel"},
        toolbar(
            searchBox(userSearch, "Search users"),
            div({class: "flex-1"}),
            toolbarButton(enrol ? "Enrol or recover" : "New user", () => { overlayS.val = {type: "newUser"}; }, {"data-testid": "new-user-button"}, true)),
        div({class: "app-scroll flex flex-1 min-h-0 flex-col overflow-y-auto"}, readingHint("permission"), usersTable),
    );

    // --- roles & grants tab ------------------------------------------------------

    const matchesRuleSearch = (name) => {
        const query = ruleSearch.val.trim().toLowerCase();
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
                    iconButton(editIcon({class: "w-3.5 h-3.5"}), `Edit role ${record.name}`,
                        () => { overlayS.val = {type: "template", record}; }),
                    iconButton(trashIcon({class: "w-3.5 h-3.5"}), `Delete role ${record.name}`,
                        () => {
                            overlayS.val = {
                                type: "confirm",
                                title: "Delete role",
                                body: holders.length
                                    ? `The role ${record.name} is granted to ${holders.join(", ")}. Revoke those grants first; roles referenced by grants cannot be deleted.`
                                    : `Delete the role ${record.name}?`,
                                onConfirm: () => capi.postV1AccessGrantTemplatesDelete({id: record.id}),
                            };
                        }, "hover:text-red-400"))),
        );
    };

    const templatesSection = () => {
        if (!open.templates.val) return "";
        const templates = (authzTemplatesS.val || []).filter((t) => matchesRuleSearch(t.name));
        if (!templates.length) return emptyLine(ruleSearch.val.trim() ? "No roles match your search." : "No roles yet.");
        return div({class: "access-table-wrap"},
            table({class: "w-full table-fixed text-[13px]"},
                colgroup(col({style: "width:15%"}), col({style: "width:9%"}), col({style: "width:58%"}), col({style: "width:12%"}), col({style: "width:6%"})),
                headerRow(["Name"], ["Arguments"], ["Rules"], ["Granted to"], ["", "w-px"]),
                tbody(...templates.map(templateRow))));
    };

    const grantName = (grant) => grant.name || `grant ${grant.id}`;

    const setDisabled = (grant, disabled) => capi.postV1AccessGrantsUpdate({...grantFields(grant), disabled});

    // A grant's status is a switch: a disabled grant stays in the table and
    // gives nothing.
    const statusControl = (grant) => {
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
        const users = describeGrantUsers(grant, userName);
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
                        ? span({title: blocked, class: "inline-flex h-6 w-6 items-center justify-center text-gray-600 cursor-not-allowed"},
                            lockIcon({class: "w-3 h-3"}))
                        : iconButton(trashIcon({class: "w-3.5 h-3.5"}), `Delete ${grantName(grant)}`,
                            () => {
                                overlayS.val = {
                                    type: "confirm",
                                    title: "Delete grant",
                                    body: `Delete ${grantName(grant)}? It applies to ${users}.`,
                                    onConfirm: () => capi.postV1AccessGrantsDelete({id: grant.id}),
                                };
                            }, "hover:text-red-400"))),
        );
    };

    const matchesGrantSearch = (grant) => {
        const query = ruleSearch.val.trim().toLowerCase();
        if (!query) return true;
        const chip = describeGrant(grant, templatesById(), spaceNameMap());
        return [grant.name || "", describeGrantUsers(grant, userName), chip.label].some((text) => text.toLowerCase().includes(query));
    };

    const grantsSection = () => {
        if (!open.grants.val) return "";
        const grants = (authzGrantsS.val || []).filter(matchesGrantSearch);
        if (!grants.length) {
            return emptyLine(ruleSearch.val.trim() ? "No grants match your search."
                : "No grants. A grant applies a role or one rule to the users it selects.");
        }
        return div({class: "access-table-wrap"},
            table({class: "w-full table-fixed text-[13px]"},
                colgroup(col({style: "width:15%"}), col({style: "width:19%"}), col({style: "width:52%"}), col({style: "width:8%"}), col({style: "width:6%"})),
                headerRow(["Name"], ["Users"], ["Grants"], ["Status"], ["", "w-px"]),
                tbody(...grants.map(grantRow))));
    };

    const rulesPanel = div(
        {class: "flex h-full min-h-0 flex-col", "data-testid": "rules-tab-panel"},
        toolbar(
            searchBox(ruleSearch, "Search roles and grants"),
            div({class: "flex-1"}),
            toolbarButton("New role", () => { overlayS.val = {type: "template", record: null}; }, {"data-testid": "new-role-button"}, true),
            toolbarButton("New grant", () => { overlayS.val = {type: "grant"}; }, {"data-testid": "new-grant-button"})),
        div({class: "app-scroll flex flex-1 min-h-0 flex-col overflow-y-auto"},
            readingHint("rule or role name"),
            explorerBand(open.templates, "Roles", () => String((authzTemplatesS.val || []).length)),
            templatesSection,
            explorerBand(open.grants, "Grants", () => String((authzGrantsS.val || []).length)),
            grantsSection),
    );

    // --- tab strip ----------------------------------------------------------------

    const strip = tabStrip({label: "Users and roles"},
        tabButton({id: USERS, activeTab, title: "Users", testid: `users-tab-${USERS}`, count: () => String(sortedUsers().length)}),
        tabButton({id: RULES, activeTab, title: "Roles & grants", testid: `users-tab-${RULES}`, count: () => String((authzTemplatesS.val || []).length + (authzGrantsS.val || []).length)}),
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
                panel(RULES, rulesPanel),
                account ? panel(YOU, youPanel()) : "")),
        overlay,
    );
}
