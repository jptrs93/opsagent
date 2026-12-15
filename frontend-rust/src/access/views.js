import van from "vanjs-core";
import {banIcon, checkIcon, closeIcon, editIcon, plusIcon, robotIcon, searchIcon} from "../lib/icons.js";
import {byId, target, countLabel, grantName, references, rulesOf, ruleSummary} from "./model.js";
import {flatBadges, rowReason, subjectRules, viewerColumns} from "./columns.js";
import {explanation} from "./explanationPanel.js";

export const {button, div, span, input, label, select, option, h2, h3, p, small} = van.tags;
export const block = (css, ...children) => div({class: css}, ...children);
export const action = (text, onclick, css = "", icon) => button({type: "button", class: "act " + css, onclick}, icon?.(), text);
export const iconButton = (title, icon, onclick) => button({type: "button", title, "aria-label": title, class: "icon", onclick}, icon());
export const field = (title, control, hint = "") => label({class: "field"}, span(title, hint ? [" ", hint] : ""), control);
export const choice = (name, value, entries, onChange) => select({"aria-label": name,
    onchange: e => onChange(e.target.value)}, entries.map(([v, title]) => option({value: v, selected: v === value}, title)));
export const segments = (entries, selected, onSelect) => block("segments", entries.map(([id, text]) =>
    button({type: "button", "aria-pressed": selected === id, onclick: () => onSelect(id)}, text)));
export const badge = (text, css = "") => span({class: "badge " + css}, text);
export const foot = (...children) => block("foot", ...children);
// The steps of a guided dialog. A step before the current one goes back to it.
export const stepper = (names, step, go) => names.map((name, i) => button({type: "button", disabled: i >= step,
    class: i === step ? "now" : i < step ? "done" : "", onclick: () => go(i)},
    span(i < step ? checkIcon() : String(i + 1)), name));
export const titleBar = (title, subtitle, close) => block("titlebar", div(h2(title), subtitle ? p(subtitle) : ""), iconButton("Close", closeIcon, close));

export function recipient(db, s) {
    if (s.type === "everyone") return s.ids.length ? "All users except " + names(db, "users", s.ids) : "All users";
    return names(db, s.type, s.ids);
}

function names(db, field, ids) {
    return ids.map(id => target(db, field, id).name).join(", ");
}

function decisionIcon(denied) {
    const icon = denied ? banIcon : checkIcon;
    return icon({class: denied ? "denied" : "allowed", role: "img", "aria-label": denied ? "Denied" : "Allowed"});
}

function agentMark(only) {
    const title = only ? "Agent sessions only" : "Also applies to agent sessions";
    return span({class: "agent-mark", role: "img", "aria-label": title, title},
        robotIcon({"aria-hidden": "true"}), only ? "only" : "");
}

// A permission as one badge: the decision, the name, where it holds and
// whether an agent session has it. A chip is [text, kind]. With `open`, the
// state of the permission a reader has opened, the badge is a button that
// opens its own.
export function permissionBadge({name, denied, chips = [], agent, agentOnly, reasons = [], origins}, selected, open, explain) {
    const [resource, verb] = name.split(".");
    function emphasis() {
        if (!selected?.val.size) return "";
        return [...origins].some(origin => selected.val.has(origin)) ? " highlight" : " muted";
    }
    const attrs = {class: () => "perm-badge" + (denied ? " deny" : "") + emphasis() + (open?.val === name ? " open" : ""),
        title: reasons.join(" · ")};
    const tag = explain ? props => button.bind(null, {...props, type: "button", "aria-pressed": () => open.val === name,
        onclick: () => explain(name)}) : props => span.bind(null, props);
    return tag(attrs)(
        decisionIcon(denied),
        van.tags.code(span({class: "perm-resource"}, resource + "."), verb),
        chips.map(([text, kind = ""]) => span({class: "perm-chip " + kind}, text)),
        agent ? agentMark(agentOnly) : "",
        selected && reasons.length ? small({class: "source"}, reasons.join(" · ")) : "");
}

const targets = only => (only ?? []).map(name => [name, name.startsWith("$") ? "input" : "target"]);
const scopeChip = title => [title, title.startsWith("$") ? "input" : ""];

function flatChips({scope, spaces, except, only}) {
    return [...(scope === "all" ? [["all spaces", "all"]] : spaces.map(scopeChip)),
        ...except.map(space => ["not " + space, "except"]), ...targets(only)];
}

// The badges of each scope column: [{title, note, badges}].
function groupBadges(columns) {
    return columns.map(({title, rows}) => {
        const except = rows[0].except;
        const shared = except && rows.every(r => r.except?.join() === except.join());
        return {title, note: shared ? "except " + except.join(", ") : "", badges: rows.map(row => {
            const reasons = [rowReason(row)].filter(Boolean);
            if (row.agent && rowReason(row.agent) !== rowReason(row)) reasons.push("Agent · " + rowReason(row.agent));
            const extra = row.agent?.except?.filter(space => !row.except?.includes(space)) ?? [];
            return {
                name: row.name, denied: row.denied, agent: !!row.agent, agentOnly: row.agentOnly, reasons,
                origins: new Set([...row.origins, ...(row.agent?.origins ?? [])]),
                chips: [...targets(row.only), ...(shared ? [] : (except ?? []).map(space => ["not " + space, "except"])),
                    ...extra.map(space => ["agents not " + space, "except"])],
            };
        })};
    });
}

function legend(columns, service) {
    const agentOnly = columns.some(c => c.rows.some(r => r.agentOnly));
    return block("permission-legend",
        span(decisionIcon(false), "Allowed"),
        span(decisionIcon(true), "Denied"),
        service ? "" : span(agentMark(false), "Also applies to agents"),
        agentOnly ? span(agentMark(true), "Agents only") : "",
        small("A deny overrides a matching allow."));
}

// What a reader narrowed a board to. An editor keeps one for its preview.
export const boardView = () => ({query: van.state(""), agents: van.state(false), open: van.state(null)});

// The decisions as badges that wrap, or the same badges under the scope
// they hold in. A search and the agents toggle narrow them. ctx.grouped is
// shared by every board of the page.
export function accessBoard(ctx, columns, {service, selected, title, counts, view = boardView(), explain}) {
    const flat = flatBadges(columns).map(badge => ({...badge, chips: flatChips(badge)}));
    const grouped = groupBadges(columns);
    const toggle = (state, ...content) => button({type: "button", class: "toggle", "aria-pressed": state,
        onclick: () => state.val = !state.val}, ...content);
    function body() {
        const words = view.query.val.toLowerCase().split(/\s+/).filter(Boolean);
        const shown = scope => badge => (!view.agents.val || badge.agent) && words.every(word =>
            [badge.name, scope, ...badge.chips.map(([text]) => text)].join(" ").toLowerCase().includes(word));
        const draw = badges => block("perm-flow", badges.map(badge => permissionBadge(badge, selected, view.open, explain)));
        const sections = grouped.map(group => ({...group, badges: group.badges.filter(shown(group.title))}))
            .filter(group => group.badges.length);
        const badges = flat.filter(shown(""));
        if (!(ctx.grouped.val ? sections : badges).length) return block("perm-empty", "No permission matches.");
        if (!ctx.grouped.val) return draw(badges);
        return block("perm-groups", sections.map(group => [h3(group.title, group.note ? small(group.note) : ""), draw(group.badges)]));
    }
    return block("permission-results",
        title ? h3({class: "board-title"}, title) : "",
        block("access-pane-title board-tools",
            label({class: "perm-filter"}, searchIcon(), input({type: "search", placeholder: "Filter permissions",
                "aria-label": "Filter permissions", value: view.query.val, oninput: e => view.query.val = e.target.value})),
            counts ?? "",
            block("wrap", selected ? label(input({type: "checkbox"}), "Show sources") : "",
                service ? "" : toggle(view.agents, robotIcon(), "Agents only"),
                toggle(ctx.grouped, "Group by space"))),
        columns.length ? body : block("perm-empty", "No permissions yet"),
        columns.length ? legend(columns, service) : "");
}

export function permissionCounts(db, rules) {
    const {permissions, denials, scope} = ruleSummary(db, rules);
    return span({class: "access-chip-detail"},
        permissions ? span({class: "access-chip-label"}, countLabel(permissions, "permission")) : "",
        permissions && denials ? " · " : "",
        denials ? span({class: "text-red-400"}, countLabel(denials, "denial")) : "",
        " · ", scope);
}

function grantMenu(db, grants, selected) {
    const enabled = grants.filter(item => !item.disabled);
    const allSelected = () => selected.val.size === enabled.length;

    function entry(item) {
        const on = () => selected.val.has(item);
        return button({
            type: "button", disabled: !!item.disabled, "aria-pressed": on,
            class: () => on() ? "access-token-on" : "access-token-off",
            onclick() {
                const next = new Set(selected.val);
                if (on()) next.delete(item);
                else next.add(item);
                selected.val = next;
            },
        }, span({class: "choice-name"}, item.template ? byId(db.templates, item.template).name : "Direct rules",
            item.disabled ? " · Disabled" : ""), item.name ? small(item.name) : "",
        permissionCounts(db, rulesOf(db, item)));
    }
    return block("permission-menu access-definition",
        block("access-pane-title", "From " + countLabel(enabled.length, "enabled grant"),
            enabled.length ? button({type: "button", class: "link",
                onclick: () => selected.val = new Set(allSelected() ? [] : enabled)},
                () => allSelected() ? "Clear all" : "Select all") : ""),
        block("permission-choices app-scroll", grants.map(entry)));
}

function permissionViewer(ctx, details) {
    const {rules, inputs, service, grants} = details;
    const columns = viewerColumns(ctx.db, rules, inputs, service);
    const selected = grants && van.state(new Set());
    const view = boardView();
    const explain = name => view.open.val = view.open.val === name ? null : name;
    const context = {...details, db: ctx.db, inspect: g => inspect(ctx, "grants", g)};
    return block("permission-viewer", grants ? grantMenu(ctx.db, grants, selected) : "",
        accessBoard(ctx, columns, {service, selected, view, explain, counts: grants ? "" : permissionCounts(ctx.db, rules)}),
        () => view.open.val ? explanation(view.open.val, context, () => view.open.val = null) : "");
}

export function inspect(ctx, type, row) {
    const {db, show, close, edit} = ctx;
    const template = type === "templates";
    const rules = template ? row.rules : rulesOf(db, row);
    const linked = template ? references(db, row) : [];
    const service = !template && row.subject.type === "accounts";
    const strong = text => van.tags.b(text);
    // A grant reads as one sentence: its label, what it gives and to whom.
    function sentence() {
        const {permissions, denials} = ruleSummary(db, rules);
        const what = row.template ? byId(db.templates, row.template).name
            : permissions && denials ? countLabel(permissions, "permission") + " and " + countLabel(denials, "denial")
            : countLabel(permissions || denials, "permission");
        const deny = !row.template && !permissions;
        return row.name ? [strong(row.name), deny ? " denies " : " grants ", strong(what), " to ", people(row.subject)]
            : [strong(what), deny ? " denied to " : " granted to ", people(row.subject)];
    }
    function people(subject) {
        if (subject.type === "everyone") return strong(recipient(db, subject).replace("All", "all"));
        const list = subject.ids.map(id => target(db, subject.type, id));
        if (list.length > 3) {
            return van.tags.b({title: list.map(person => person.name).join(", ")},
                list.length + (subject.type === "users" ? " people" : " service accounts"));
        }
        return list.map((person, i) => [i ? i === list.length - 1 ? " and " : ", " : "",
            person.hidden ? person.name : action(person.name, () => effective(ctx, subject.type, person), "link")]);
    }
    const title = template ? [strong(row.name), " grant template"] : sentence();
    const subtitle = template && row.builtin ? "Built-in" : !template && row.disabled ? "Disabled" : "";
    const actions = [];
    if (template) {
        actions.push(action("Duplicate", () => edit(type, {...structuredClone(row), builtin: false, id: undefined, name: ""})));
        actions.push(action("Use template", () => edit("grants", null, {template: row}), "primary", plusIcon));
    }
    if (!row.builtin) actions.push(action("Edit", () => edit(type, row), template ? "" : "primary", editIcon));
    show("detail", titleBar(title, subtitle, close),
        block("body",
            permissionViewer(ctx, {rules, inputs: row.inputs, service, template, disabled: row.disabled}),
            linked.length ? block("context-line", "Grants using this template",
                linked.map(g => action(recipient(db, g.subject) + (g.name ? " · " + g.name : ""), () => inspect(ctx, "grants", g), "link"))) : ""),
        foot(small(row.builtin ? "Built-in · read only" : row.disabled ? "This grant currently has no effect." : ""),
            block("wrap", ...actions)));
}

export function effective(ctx, type, person) {
    const {db, show, close, edit} = ctx;
    const service = type === "accounts";
    const {grants, rules} = subjectRules(db, type, person.id);
    show("detail", titleBar(["Permissions of ", van.tags.b(person.name)], service ? "Service account" : "User", close),
        block("body", permissionViewer(ctx, {rules, service, grants, person})),
        foot(small("Permission checks only. An operation can require several permissions."),
            action("New grant", () => edit("grants", null, {person, type}), "primary", plusIcon)));
}
