import van from "vanjs-core";
import {AUTHZ_GRANT, AUTHZ_GRANT_TEMPLATE} from "../state/tree.js";
import {create, update, write} from "../state/write.js";
import {spinnerButton} from "./spinnerbutton.js";
import {ruleDisplay} from "./ruleDisplay.js";
import {userUnapproved} from "../lib/userLinks.js";
import {checkIcon, chevronDownIcon, closeIcon, plusIcon} from "../lib/icons.js";
import {
    ARGUMENT_KINDS,
    ENTITY_TYPES,
    POSITIONS,
    VERBS,
    allExcludingSelector,
    allUsersExcludingSelector,
    allowEffect,
    argumentBinding,
    argumentSelector,
    denyEffect,
    exactSelector,
    exactServiceAccountsSelector,
    exactUsersSelector,
    formatRef,
    grantExcludedUserIds,
    grantForAllUsers,
    grantForServiceAccounts,
    grantServiceAccountIds,
    grantUserIds,
    parseEntityRefs,
    positionValueName,
    readSelector,
    refTargetForEntityType,
    ruleEffect,
    ruleGrantSource,
    templateArguments,
    templateGrantSource,
    templateSelector,
} from "../lib/authz.js";

const {div, span, p, h2, input, button, select, option} = van.tags;

// Template arguments are shared across all rules of a template, so the UI
// assigns one fixed argument per position kind: choosing "Argument" for the
// spaces position of any rule references the same ${spaces} argument.
const TEMPLATE_ARGUMENTS = {
    permissions: {id: 1, name: "permissions", kind: ARGUMENT_KINDS.permissions},
    spaces: {id: 2, name: "spaces", kind: ARGUMENT_KINDS.spaces},
    entityTypes: {id: 3, name: "entity_types", kind: ARGUMENT_KINDS.entityTypes},
    entityRefs: {id: 4, name: "entity_refs", kind: ARGUMENT_KINDS.entityRefs},
};

const ARG_NAMES = new Map(Object.values(TEMPLATE_ARGUMENTS).map((a) => [a.id, a.name]));

const REFS_PLACEHOLDER = "deployment#4, deployment#7";

const positionOptions = (kind, spaces) => {
    if (kind === "permissions") return VERBS.map((v) => ({id: v.id, label: v.name}));
    if (kind === "entityTypes") return ENTITY_TYPES.map((e) => ({id: e.id, label: e.name}));
    if (kind === "spaces") {
        return (spaces || [])
            .filter((s) => s && !s.deleted)
            .map((s) => ({id: Number(s.id), label: s.name || `space ${s.id}`}));
    }
    return [];
};

// mode: "any" (everything), "arg" (template argument), or "list" (specific
// values; entity refs keep free text since they are typed ids). A record
// that excludes values edits as "any": the editor has no exclusion control.
const newPositionState = (kind, sel) => {
    const st = {kind, mode: van.state("any"), values: van.state([]), refsText: van.state("")};
    if (!sel) return st;
    const view = readSelector(sel, kind);
    if (view.mode === "arg") {
        st.mode.val = "arg";
    } else if (view.mode === "list" || view.mode === "none") {
        st.mode.val = "list";
        if (kind === "entityRefs") st.refsText.val = view.values.map(formatRef).join(", ");
        else st.values.val = view.values.map(Number);
    }
    return st;
};

// A bare id in the refs position names an instance of the one entity type
// the rule selects, when it selects exactly one; otherwise refs are typed.
const defaultRefTarget = (rs) => {
    const types = rs.positions.entityTypes;
    return types.mode.val === "list" && types.values.val.length === 1 ? refTargetForEntityType(types.values.val[0]) : null;
};

const selectorFromState = (st, refTarget) => {
    if (st.mode.val === "any") return allExcludingSelector(st.kind);
    if (st.mode.val === "arg") return argumentSelector(TEMPLATE_ARGUMENTS[st.kind].id);
    const values = st.kind === "entityRefs" ? parseEntityRefs(st.refsText.val, refTarget) : [...st.values.val];
    return exactSelector(st.kind, values);
};

export const newRuleState = (rule) => ({
    positions: Object.fromEntries(POSITIONS.map(({key}) => [key, newPositionState(key, rule?.selector?.[key])])),
    delegation: van.state(ruleEffect(rule).delegationAllowed),
});

// ruleFromState builds an allow rule from the editor: a plain AuthzRule, or
// an AuthzTemplateRule whose positions are arguments or wrapped records.
const ruleFromState = (rs, {template = false} = {}) => {
    const refTarget = defaultRefTarget(rs);
    const position = (key) => {
        const sel = selectorFromState(rs.positions[key], refTarget);
        return template && !sel.value ? templateSelector(sel) : sel;
    };
    return {
        effect: allowEffect(rs.delegation.val),
        selector: Object.fromEntries(POSITIONS.map(({key}) => [key, position(key)])),
    };
};

const positionFace = (st, spaceNames) => {
    if (st.mode.val === "any") return "Any (*)";
    if (st.mode.val === "arg") return "${" + TEMPLATE_ARGUMENTS[st.kind].name + "}";
    if (st.kind === "entityRefs") return st.refsText.val.trim() || "refs…";
    const values = st.values.val;
    if (!values.length) return "None";
    return values.map((v) => positionValueName(st.kind, v, spaceNames)).join(", ");
};

// Room a menu wants below its trigger before it drops downward — a little more
// than the tallest menu (every entity type, plus "Any" and "Argument"). With
// less than this below and more above, it flips up, so a full list of options
// is reachable without scrolling anything.
const MENU_DROP_SPACE = 330;

// The menus are fixed rather than absolutely positioned: the dialog body
// scrolls, and an absolute menu inside it is clipped by that scroll container,
// which is what forced scrolling to reach the lower options.
const menuShell = (trigger, ...children) => {
    const el = div({
        class: "app-scroll fixed z-[60] flex w-max min-w-48 max-w-80 flex-col overflow-y-auto " +
            "access-menu rounded-md border border-gray-600 p-1 shadow-2xl slate:border-[#2a3443] graphite:border-[#3a3e46]",
        onclick: (e) => e.stopPropagation(),
    }, ...children);
    const rect = trigger.getBoundingClientRect();
    const below = window.innerHeight - rect.bottom - 12;
    const above = rect.top - 12;
    if (below < MENU_DROP_SPACE && above > below) {
        el.style.bottom = `${window.innerHeight - rect.top + 6}px`;
        el.style.maxHeight = `${above}px`;
    } else {
        el.style.top = `${rect.bottom + 6}px`;
        el.style.maxHeight = `${below}px`;
    }
    el.style.left = `${Math.max(8, Math.min(rect.left, window.innerWidth - 320))}px`;
    return el;
};

const menuRow = (onclick, ...children) => button({
    type: "button",
    class: "flex items-center gap-2 rounded px-2 py-1.5 text-left text-xs text-gray-200 hover:bg-surface-hover cursor-pointer",
    onclick,
}, ...children);

const menuCheck = (on) => checkIcon({class: `w-3.5 h-3.5 flex-none text-brand ${on ? "" : "invisible"}`});
const menuDivider = () => div({class: "my-1 border-t border-gray-700"});

const fieldLabel = (text) => span({class: "text-[10px] uppercase tracking-wider text-gray-500 slate:text-[11px] slate:font-medium slate:normal-case slate:tracking-normal slate:text-gray-400"}, text);

const positionEditor = ({st, label, allowArgument, spaces, spaceNames, openMenu, menuKey}) => {
    const options = () => positionOptions(st.kind, spaces());
    const toggleValue = (id) => {
        const next = new Set(st.values.val);
        next.has(id) ? next.delete(id) : next.add(id);
        st.values.val = [...next];
        st.mode.val = next.size ? "list" : "any";
    };
    const trigger = button({
        type: "button",
        "aria-haspopup": "true",
        "aria-expanded": () => String(openMenu.val === menuKey),
        "aria-label": label,
        class: () => `flex w-full items-center justify-between gap-1.5 rounded px-2 py-1.5 text-xs cursor-pointer border transition-colors ` +
            (st.mode.val !== "any" ? "text-gray-100 border-brand" : "text-gray-300 border-gray-600 hover:bg-surface-hover"),
        onclick: (e) => {
            e.stopPropagation();
            openMenu.val = openMenu.val === menuKey ? null : menuKey;
        },
    },
    () => span({class: `truncate ${st.mode.val === "arg" ? "font-mono text-amber-300" : ""}`}, positionFace(st, spaceNames())),
    chevronDownIcon({class: "w-3 h-3 flex-none"}));

    const menu = () => {
        if (openMenu.val !== menuKey) return "";
        return menuShell(trigger,
            menuRow(() => {
                st.mode.val = "any";
                st.values.val = [];
                st.refsText.val = "";
            }, menuCheck(st.mode.val === "any"), "Any (*)"),
            ...(st.kind === "entityRefs" ? [
                menuDivider(),
                div({class: "px-2 py-1"},
                    input({
                        class: "text-input w-44 text-xs",
                        placeholder: REFS_PLACEHOLDER,
                        value: st.refsText,
                        oninput: (e) => {
                            st.refsText.val = e.target.value;
                            st.mode.val = e.target.value.trim() ? "list" : "any";
                        },
                    })),
            ] : options().length ? [
                menuDivider(),
                ...options().map((o) => menuRow(() => toggleValue(o.id),
                    menuCheck(st.mode.val === "list" && st.values.val.includes(o.id)),
                    span({class: "font-mono"}, o.label))),
            ] : []),
            ...(allowArgument ? [
                menuDivider(),
                menuRow(() => {
                    st.mode.val = "arg";
                    st.values.val = [];
                    st.refsText.val = "";
                }, menuCheck(st.mode.val === "arg"),
                span({class: "text-amber-300"}, "Argument "),
                span({class: "font-mono text-amber-300 text-[11px]"}, "${" + TEMPLATE_ARGUMENTS[st.kind].name + "}")),
            ] : []),
        );
    };
    return div({class: "flex min-w-40 flex-1 flex-col gap-1"}, fieldLabel(label), trigger, menu);
};

// A labelled on/off control sitting in the same row as the position editors:
// an allow rule uses it for delegability, a deny rule for who the deny hits.
const toggleEditor = ({label, state, onText, offText, title}) => div({class: "flex w-36 flex-none flex-col gap-1"},
    fieldLabel(label),
    button({
        type: "button",
        title,
        class: () => `flex w-full items-center justify-center rounded px-2 py-1.5 text-xs cursor-pointer border transition-colors ` +
            (state.val ? "text-teal-300 border-teal-700" : "text-gray-400 border-gray-600 hover:bg-surface-hover"),
        onclick: () => { state.val = !state.val; },
    }, () => state.val ? onText : offText));

// One rule editor: the four selector positions, its toggle, and a live reading
// of the rule underneath in the same chip form the tables use, so what the
// dialog shows while editing matches what the page shows afterwards.
const ruleEditorCard = ({heading, positions, toggle, preview, onRemove, removeLabel}) => div(
    {class: "access-card flex flex-col gap-3 p-3"},
    div({class: "flex items-center gap-2"},
        span({class: "text-[10px] font-semibold uppercase tracking-wider text-gray-500 slate:text-[11px] slate:font-medium slate:normal-case slate:tracking-normal slate:text-gray-400"}, heading),
        div({class: "flex-1"}),
        onRemove ? button({
            type: "button",
            title: "Remove rule",
            "aria-label": removeLabel,
            class: "inline-flex h-6 w-6 items-center justify-center rounded text-gray-500 hover:bg-surface slate:hover:bg-white/[0.06] graphite:hover:bg-white/[0.06] hover:text-red-400 cursor-pointer",
            onclick: onRemove,
        }, closeIcon({class: "w-3.5 h-3.5"})) : ""),
    div({class: "flex flex-wrap items-end gap-2"}, ...positions, toggle),
    div({class: "access-dialog-line border-t pt-2"}, preview),
);

const ruleEditorRow = ({rs, index, heading, menuPrefix, allowArgument, spaces, spaceNames, openMenu, onRemove}) => ruleEditorCard({
    heading: heading || `Rule ${index + 1}`,
    positions: POSITIONS.map(({key, label}) => positionEditor({
        st: rs.positions[key],
        label,
        allowArgument,
        spaces,
        spaceNames,
        openMenu,
        menuKey: `${menuPrefix || "rule"}${index}:${key}`,
    })),
    toggle: toggleEditor({
        label: "Agents",
        state: rs.delegation,
        onText: "agents ✓",
        offText: "agents ✗",
        title: "Whether an agent session inherits this rule",
    }),
    preview: () => ruleDisplay(ruleFromState(rs, {template: allowArgument}), {spaceNames: spaceNames(), argNames: ARG_NAMES}),
    onRemove,
    removeLabel: `Remove rule ${index + 1}`,
});

// The dialog keeps a fixed frame — header, scrolling body, footer — and a floor
// under its height so the rule editors always have room to breathe and their
// menus have somewhere to drop.
const overlayShell = ({title, subtitle, body, actions, backdrop}) => div(
    {class: "fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"},
    div({class: "dialog access-dialog flex w-full max-w-5xl max-h-[88vh] min-h-[min(88vh,34rem)] flex-col overflow-hidden"},
        div({class: "access-dialog-line flex-none border-b px-4 py-3"},
            h2({class: "text-base font-semibold"}, title),
            subtitle ? p({class: "mt-1 text-sm text-gray-400"}, subtitle) : ""),
        div({class: "app-scroll flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-4 py-4"}, ...body),
        div({class: "access-dialog-line flex flex-none flex-col gap-2 border-t px-4 py-3"}, ...actions),
        backdrop || ""),
);

const overlayActions = ({error, saveLabel, onSave, onClose, saving, disabled}) => [
    () => error.val ? p({class: "text-sm text-red-400"}, error.val) : "",
    div({class: "flex items-center justify-end gap-2"},
        button({
            type: "button",
            class: "text-xs px-3 py-1 rounded-md font-medium bg-gray-700 text-gray-200 hover:bg-gray-600 cursor-pointer",
            onclick: () => { if (!saving.val) onClose(); },
        }, "Cancel"),
        spinnerButton(saveLabel, onSave,
            "text-xs px-3 py-1 rounded-md font-medium bg-brand/15 text-gray-300 outline outline-gray-600 -outline-offset-1 hover:bg-brand/30 hover:text-gray-100",
            "button", () => saving.val || (disabled ? disabled() : false)),
    ),
];

const menuBackdrop = (openMenu) => () => openMenu.val
    ? div({class: "fixed inset-0 z-[55]", onclick: () => { openMenu.val = null; }})
    : "";

const choiceButton = (state, value, text, attrs = {}) => button({
    type: "button",
    class: () => `rounded px-2.5 py-1 text-xs border cursor-pointer transition-colors ` +
        (state.val === value ? "border-brand text-gray-100 bg-brand/15" : "border-gray-600 text-gray-400 hover:bg-surface-hover"),
    onclick: () => { state.val = value; },
    ...attrs,
}, text);

const nameField = (name, placeholder) => div({class: "flex items-center gap-3"},
    fieldLabel("Name"),
    input({
        class: "text-input max-w-xs",
        placeholder,
        value: name,
        oninput: (e) => { name.val = e.target.value; },
    }));

// grantTemplateOverlay creates a template, or edits `record` when given.
export function grantTemplateOverlay({record, spaces, spaceNames, onClose}) {
    const editing = Boolean(record);
    const name = van.state(record?.name || "");
    const ruleStates = van.state((record?.spec?.rules || [null]).map(newRuleState));
    const error = van.state(null);
    const saving = van.state(false);
    const openMenu = van.state(null);

    const buildSpec = () => {
        const rules = ruleStates.val.map((rs) => ruleFromState(rs, {template: true}));
        const usedKinds = new Set();
        for (const rule of rules) {
            for (const {key} of POSITIONS) {
                if (readSelector(rule.selector[key], key).mode === "arg") usedKinds.add(key);
            }
        }
        return {
            arguments: [...usedKinds].map((kind) => ({...TEMPLATE_ARGUMENTS[kind]})),
            rules,
        };
    };

    const save = async () => {
        if (saving.val) return;
        try {
            saving.val = true;
            error.val = null;
            const payload = {name: name.val.trim(), spec: buildSpec()};
            if (editing) {
                await write(update(AUTHZ_GRANT_TEMPLATE, record.id, entity => ({...entity, ...payload})));
            } else {
                await write(create(AUTHZ_GRANT_TEMPLATE, {id: 0, builtin: false, ...payload}));
            }
            onClose();
        } catch (e) {
            error.val = e.message;
        } finally {
            saving.val = false;
        }
    };

    return overlayShell({
        title: editing ? `Edit grant template ${record.name}` : "New grant template",
        subtitle: "A grant template is a named set of rules. Positions set to an argument are filled in when the template is granted.",
        body: [
            nameField(name, "template_name"),
            () => div({class: "flex flex-col gap-3"},
                ...ruleStates.val.map((rs, i) => ruleEditorRow({
                    rs,
                    index: i,
                    allowArgument: true,
                    spaces,
                    spaceNames,
                    openMenu,
                    onRemove: ruleStates.val.length > 1
                        ? () => { ruleStates.val = ruleStates.val.filter((r) => r !== rs); }
                        : null,
                }))),
            div({class: "flex items-center gap-2"},
                button({
                    type: "button",
                    class: "inline-flex items-center gap-1 text-xs px-2 py-1 rounded-md border border-gray-600 text-gray-300 hover:bg-surface-hover cursor-pointer",
                    onclick: () => { ruleStates.val = [...ruleStates.val, newRuleState(null)]; },
                }, plusIcon({class: "w-3 h-3"}), "Add rule")),
        ],
        actions: overlayActions({
            error,
            saveLabel: editing ? "Save grant template" : "Create grant template",
            onSave: save,
            onClose,
            saving,
            disabled: () => !name.val.trim(),
        }),
        backdrop: menuBackdrop(openMenu),
    });
}

const bindingValueChips = (kind, valuesState, spaces, spaceNames) => {
    const options = () => positionOptions(kind, spaces());
    return div({class: "flex flex-wrap items-center gap-1.5"},
        ...(kind === "entityRefs" ? [] : [() => div({class: "flex flex-wrap items-center gap-1.5"},
            ...options().map((o) => button({
                type: "button",
                class: () => `rounded px-2 py-0.5 text-xs border cursor-pointer transition-colors font-mono ` +
                    (valuesState.values.val.includes(o.id)
                        ? "border-brand text-gray-100 bg-brand/15"
                        : "border-gray-600 text-gray-400 hover:bg-surface-hover"),
                onclick: () => {
                    const next = new Set(valuesState.values.val);
                    next.has(o.id) ? next.delete(o.id) : next.add(o.id);
                    valuesState.values.val = [...next];
                },
            }, o.label)))]),
        ...(kind === "entityRefs" ? [input({
            class: "text-input max-w-56 text-xs",
            placeholder: REFS_PLACEHOLDER,
            value: valuesState.refsText,
            oninput: (e) => { valuesState.refsText.val = e.target.value; },
        })] : []),
    );
};

const previewPanel = (label, ...children) => div(
    {class: "access-inset flex flex-col gap-1.5 rounded-md border px-3 py-2"},
    fieldLabel(label),
    ...children,
);

// One grant's editor: build() returns the grant source or throws when no grant template is chosen.
// With allowDeny the direct rule may also be a deny.
export function grantEditor({templates, spaces, spaceNames, openMenu, menuPrefix = "direct", allowDeny = false}) {
    const usable = () => (templates() || []).filter((t) => t && !t.deleted);
    const mode = van.state("template");
    const templateId = van.state(usable()[0]?.id || 0);
    const bindingStates = new Map();
    const directRule = newRuleState(null);
    const effect = van.state("allow");
    const delegatedOnly = van.state(false);

    const buildDirectRule = () => {
        const rule = ruleFromState(directRule);
        return effect.val === "deny" ? {effect: denyEffect(delegatedOnly.val), selector: rule.selector} : rule;
    };

    const selectedTemplate = () => usable().find((t) => Number(t.id) === Number(templateId.val)) || null;

    const bindingState = (arg) => {
        const key = `${templateId.val}:${arg.id}`;
        if (!bindingStates.has(key)) {
            bindingStates.set(key, {values: van.state([]), refsText: van.state("")});
        }
        return bindingStates.get(key);
    };

    const build = () => {
        if (mode.val !== "template") return ruleGrantSource(buildDirectRule());
        const template = selectedTemplate();
        if (!template) throw new Error("Choose a grant template");
        const args = templateArguments(template.spec).map((arg) => {
            const st = bindingState(arg);
            const values = arg.kind === "entityRefs" ? parseEntityRefs(st.refsText.val) : [...st.values.val];
            return argumentBinding(arg.id, arg.kind, values);
        });
        return templateGrantSource(template.id, args);
    };

    const modeButton = (value, text) => choiceButton(mode, value, text);

    const directEditor = () => allowDeny
        ? div({class: "flex flex-col gap-3"},
            div({class: "flex items-center gap-2"}, choiceButton(effect, "allow", "Allow"), choiceButton(effect, "deny", "Deny")),
            () => ruleEditorCard({
                heading: effect.val === "deny" ? "Denies" : "Allows",
                positions: POSITIONS.map(({key, label}) => positionEditor({
                    st: directRule.positions[key],
                    label,
                    allowArgument: false,
                    spaces,
                    spaceNames,
                    openMenu,
                    menuKey: `${menuPrefix}:${key}`,
                })),
                toggle: effect.val === "deny"
                    ? toggleEditor({
                        label: "Applies to",
                        state: delegatedOnly,
                        onText: "agents only ✓",
                        offText: "agents only ✗",
                        title: "Only deny delegated agent sessions",
                    })
                    : toggleEditor({
                        label: "Agents",
                        state: directRule.delegation,
                        onText: "agents ✓",
                        offText: "agents ✗",
                        title: "Whether an agent session inherits this rule",
                    }),
                preview: () => ruleDisplay(buildDirectRule(), {spaceNames: spaceNames()}),
                onRemove: null,
            }))
        : ruleEditorRow({
            rs: directRule,
            index: 0,
            heading: "Rule",
            menuPrefix,
            allowArgument: false,
            spaces,
            spaceNames,
            openMenu,
            onRemove: null,
        });

    // The rules of the chosen template, so a grant is never made blind: bound
    // arguments still read as ${name} here since the binding applies per user.
    const templateRules = (template) => {
        const argNames = new Map(templateArguments(template.spec).map((a) => [a.id, a.name]));
        const rules = template.spec?.rules || [];
        if (!rules.length) return "";
        return previewPanel("Rules",
            ...rules.map((rule) => ruleDisplay(rule, {spaceNames: spaceNames(), argNames})));
    };

    const node = div({class: "flex flex-col gap-4"},
        div({class: "flex items-center gap-2"}, modeButton("template", "From grant template"), modeButton("direct", "Direct rule")),
        () => mode.val === "template"
            ? div({class: "flex flex-col gap-3"},
                div({class: "flex items-center gap-3"},
                    fieldLabel("Grant template"),
                    select({
                        class: "input min-w-56 text-sm",
                        onchange: (e) => { templateId.val = Number(e.target.value); },
                    }, ...usable().map((t) => option({value: t.id, selected: Number(t.id) === Number(templateId.val)}, t.name)))),
                () => {
                    const template = selectedTemplate();
                    if (!template) return p({class: "text-sm text-gray-400"}, "No grant templates available.");
                    const args = templateArguments(template.spec);
                    return div({class: "flex flex-col gap-3"},
                        args.length
                            ? div({class: "flex flex-col gap-2"},
                                ...args.map((arg) => div({class: "flex flex-col gap-1"},
                                    fieldLabel("${" + arg.name + "}"),
                                    bindingValueChips(arg.kind, bindingState(arg), spaces, spaceNames))))
                            : p({class: "text-sm text-gray-400"}, "This grant template takes no arguments."),
                        templateRules(template));
                })
            : directEditor());
    return {node, build};
}

// The users of a grant: the ones picked, or everyone but the ones picked, or
// the service accounts picked.
const userSelectorEditor = ({mode, picked, users, serviceAccounts}) => {
    const toggle = (id) => {
        const next = new Set(picked.val);
        next.has(id) ? next.delete(id) : next.add(id);
        picked.val = [...next];
    };
    // Switching between the picked and the left-out reading starts from an
    // empty list, so a pick never turns into an exclusion by accident.
    const choose = (value) => () => {
        if (mode.val === value) return;
        mode.val = value;
        picked.val = [];
    };
    return div({class: "flex flex-col gap-2"},
        div({class: "flex items-center gap-3"},
            fieldLabel("Users"),
            choiceButton(mode, "exact", "Selected users", {"data-testid": "grant-users-exact", onclick: choose("exact")}),
            choiceButton(mode, "all", "All users", {"data-testid": "grant-users-all", onclick: choose("all")}),
            choiceButton(mode, "accounts", "Service accounts", {"data-testid": "grant-users-accounts", onclick: choose("accounts")})),
        () => div({class: "flex flex-col gap-1.5"},
            p({class: "text-xs text-gray-500"}, mode.val === "all"
                ? "Applies to every approved user, including ones approved later, and to no service account. Pick users to leave out."
                : mode.val === "accounts" ? "Applies to the service accounts picked here: a deployment that runs as one acts with this grant."
                    : "Applies to the users picked here. A user who waits for an approval is given grants in the approval."),
            mode.val === "accounts" && !(serviceAccounts() || []).length
                ? p({class: "text-xs text-gray-400"}, "No service accounts visible. Make one on the Service accounts tab.") : "",
            div({class: "flex flex-wrap items-center gap-1.5"},
                ...(mode.val === "accounts" ? serviceAccounts() || [] : (users() || []).filter((user) => mode.val !== "exact" || !userUnapproved(user))).map((user) => button({
                    type: "button",
                    "data-testid": mode.val === "accounts" ? `grant-account-${user.id}` : `grant-user-${user.id}`,
                    class: () => `rounded px-2 py-0.5 text-xs border cursor-pointer transition-colors ` +
                        (!picked.val.includes(user.id) ? "border-gray-600 text-gray-400 hover:bg-surface-hover"
                            : mode.val === "all" ? "border-red-500/60 text-red-300 bg-red-500/10 line-through"
                                : "border-brand text-gray-100 bg-brand/15"),
                    onclick: () => toggle(user.id),
                }, user.name || `${mode.val === "accounts" ? "service account" : "user"} ${user.id}`)))));
};

// grantOverlay creates a grant, or edits `record` when given. A grant applies
// a grant template (with argument bindings) or one rule to the users it selects. `user`
// starts a new grant with that one user picked, and `serviceAccount` with that
// one service account.
export function grantOverlay({record, user, serviceAccount, users, serviceAccounts = () => [], templates, spaces, spaceNames, onClose}) {
    const editing = Boolean(record);
    const error = van.state(null);
    const saving = van.state(false);
    const openMenu = van.state(null);
    const name = van.state(record?.name || "");
    const enabled = van.state(!record?.disabled);
    const userMode = van.state(grantForAllUsers(record) ? "all" : grantForServiceAccounts(record) || serviceAccount ? "accounts" : "exact");
    const picked = van.state(editing
        ? (grantForAllUsers(record) ? grantExcludedUserIds(record) : grantForServiceAccounts(record) ? grantServiceAccountIds(record) : grantUserIds(record))
        : user ? [Number(user.id)] : serviceAccount ? [Number(serviceAccount.id)] : []);
    // An existing grant keeps what it grants unless the editor is opened:
    // the editor cannot show every rule a grant may hold.
    const replacing = van.state(!editing);
    const editor = grantEditor({templates, spaces, spaceNames, openMenu, allowDeny: true});

    const save = async () => {
        if (saving.val) return;
        try {
            saving.val = true;
            error.val = null;
            const payload = {
                name: name.val.trim() || undefined,
                disabled: !enabled.val,
                users: userMode.val === "all" ? allUsersExcludingSelector(picked.val)
                    : userMode.val === "accounts" ? exactServiceAccountsSelector(picked.val) : exactUsersSelector(picked.val),
                grant: replacing.val ? editor.build() : record.grant,
            };
            if (editing) {
                await write(update(AUTHZ_GRANT, record.id, entity => ({...entity, ...payload}), {blockSeq: record.blockSeq}));
            } else {
                await write(create(AUTHZ_GRANT, {id: 0, builtin: 0, ...payload}));
            }
            onClose();
        } catch (e) {
            error.val = e.message;
        } finally {
            saving.val = false;
        }
    };

    const current = () => {
        const templateId = Number(record?.grant?.value?.template?.templateId || 0);
        const template = templateId ? (templates() || []).find((t) => Number(t.id) === templateId) : null;
        const rule = record?.grant?.value?.rule;
        return previewPanel("Grants",
            rule ? ruleDisplay(rule, {spaceNames: spaceNames()})
                : p({class: "text-sm text-gray-300"}, `Grant template ${template?.name || templateId}`),
            div({class: "flex items-center"},
                button({
                    type: "button",
                    "data-testid": "grant-replace-source",
                    class: "text-xs px-2 py-1 rounded-md border border-gray-600 text-gray-300 hover:bg-surface-hover cursor-pointer",
                    onclick: () => { replacing.val = true; },
                }, "Replace what it grants")));
    };

    const title = editing ? `Edit grant ${record.name || record.id}`
        : user ? `Grant access to ${user.name || `user ${user.id}`}`
            : serviceAccount ? `Grant access to service account ${serviceAccount.name}` : "New grant";

    return overlayShell({
        title,
        subtitle: "A grant applies a grant template or one rule to the users or the service accounts it selects. A deny beats every allow, except for managing access.",
        body: [
            div({class: "flex flex-wrap items-center gap-x-6 gap-y-3"},
                nameField(name, "optional_name"),
                div({class: "flex items-center gap-3"},
                    fieldLabel("Status"),
                    choiceButton(enabled, true, "Enabled", {"data-testid": "grant-enabled"}),
                    choiceButton(enabled, false, "Disabled", {"data-testid": "grant-disabled"}))),
            userSelectorEditor({mode: userMode, picked, users, serviceAccounts}),
            () => replacing.val ? editor.node : current(),
        ],
        actions: overlayActions({
            error,
            saveLabel: editing ? "Save grant" : "Grant",
            onSave: save,
            onClose,
            saving,
            disabled: () => userMode.val !== "all" && !picked.val.length,
        }),
        backdrop: menuBackdrop(openMenu),
    });
}

export {menuBackdrop};
