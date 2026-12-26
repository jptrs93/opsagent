import van from "vanjs-core";
import {alertCircleIcon, banIcon, checkIcon, closeIcon, robotIcon} from "../lib/icons.js";
import {permission} from "./catalogue.js";
import {coverage, explainPermission, sameSources} from "./explain.js";
import {permissionId} from "./columns.js";
import {grantName, resources} from "./model.js";

const {button, code, div, h3, li, p, small, span, table, tbody, td, th, thead, tr, ul} = van.tags;
const link = (text, click) => button({class: "link", type: "button", onclick: click}, text);
const token = id => code({class: "permission-id"}, id);
const yes = () => checkIcon({class: "allowed", "aria-hidden": "true"});
const no = () => banIcon({class: "denied", "aria-hidden": "true"});
const warning = () => alertCircleIcon({"aria-hidden": "true"});

function linkedText(text, follow) {
    return text.split(/([a-z_]+\.[a-z_]+)/).map(part => permission(part) ? link(token(part), () => follow(part)) : part);
}

function possibleScopes(entry) {
    const choices = resources[entry.kind].scopes;
    if (!choices.length) return [];
    const noun = entry.resource.toLowerCase();
    return [h3("How can this permission be scoped?"),
        entry.kind === "custody" ? p(entry.reach) : choices.includes("spaces") ? [
            ul(li("All " + noun + " in all spaces."), li("All " + noun + " in selected spaces."),
                entry.kind === "deployment" ? li("Specific deployments.") : ""),
            p("Space rules also cover new " + noun + " created in those spaces."),
            entry.id === "deployment.write" ? p("Creating a deployment requires a space scope.") : "",
        ] : p(entry.reach)];
}

function result(side) {
    if (!side) return span({class: "none"}, "No rule");
    return span({class: "explain-cell"}, side.denied ? no() : yes(), side.denied ? "Denied" : "Allowed");
}

function extent(line, lines) {
    if (line.only) return line.only.join(", ");
    if (line.input) return {
        deployments: "Deployments selected at grant time", accounts: "Accounts selected at grant time",
        spaces: "All deployments in the selected spaces",
    }[line.input.field];
    return lines.some(other => other.only && (line.general || line.space === other.space)) ? "Other deployments" : "All deployments";
}

function scopeDetails(entry, context, lines, denied) {
    const {person, template, service} = context;
    const mixed = lines.some(l => l.direct?.denied !== lines[0].direct?.denied || l.agent?.denied !== lines[0].agent?.denied);
    const decisions = !!person || mixed;
    const scoped = resources[entry.kind].scopes.length > 0;
    const owner = template ? "template" : "grant";
    const noun = entry.resource.toLowerCase();
    const heading = person ? "Where does this apply to " + person.name + "?"
        : "Which " + noun + " does this " + owner + " cover?";
    const line = lines[0];
    const deployments = entry.kind === "deployment";
    const accounts = entry.kind === "serviceAccount";
    const showTargets = deployments && lines.some(l => l.only || l.input?.field === "deployments");
    const title = l => {
        if (accounts && l.only) return l.only.join(", ");
        if (l.general && lines.length > 1) {
            if (accounts) return "Other accounts";
            if (lines.some(other => !other.general && !other.only && !other.system)) return "Other spaces";
        }
        return l.title;
    };
    const scope = [];
    if (scoped && !decisions && lines.length === 1 && !line.only) {
        let text;
        if (line.input) {
            text = line.input.field === "spaces"
                ? ["All " + noun + " in the spaces chosen for ", code(line.title), " when the template is granted."]
                : ["Only the " + noun + " chosen for ", code(line.title), " when the template is granted."];
        } else if (accounts) text = "All existing and future service accounts.";
        else text = ["All " + noun + " in ", line.general ? "all spaces" : code(line.title), ", including those created later."];
        scope.push(h3(heading), p(text));
    } else if (scoped || decisions) {
        scope.push(h3(scoped ? heading : "Who can use this permission?"));
        if (!decisions && lines.every(l => l.only)) scope.push(p("Only the " + noun + " listed below."));
        else if (!decisions && lines.every(l => !l.only && !l.input && !l.general)) {
            scope.push(p("All " + noun + " in the following spaces, including those created later."));
        }
        const header = lines.every(l => l.input) ? "Template input" : accounts ? "Service accounts"
            : lines.some(l => l.input || l.system) ? "Scope" : "Space";
        scope.push(table({class: "explain-table"},
            thead(tr(scoped ? th(header) : "", showTargets ? th("Deployments") : "",
                decisions ? th(service ? "Account" : "User") : "", decisions && !service ? th(robotIcon(), "Agent") : "")),
            tbody(lines.map(l => tr(scoped ? td(title(l)) : "", showTargets ? td(extent(l, lines)) : "",
                decisions ? td(result(l.direct)) : "", decisions && !service ? td(result(l.agent)) : "")))));
        if (lines.some(l => l.input)) scope.push(small("Inputs beginning with $ are chosen when granting the template."));
    }
    if (!service && !decisions) {
        const agent = line.agent;
        let message;
        if (denied) message = line.direct ? "Yes. The denial applies to users and their agents." : "Only agent sessions are blocked.";
        else if (agent?.denied) message = "No. This " + owner + " explicitly denies it to agents.";
        else message = agent ? "Yes. Agent sessions are included." : "No. This " + owner + " gives access only to users acting directly.";
        scope.push(h3(denied ? "Does this denial apply to agents?" : "Can agents use this permission?"), p(message));
    }
    return scope;
}

function why(lines, ctx) {
    function sources(grants) {
        return [...grants].flatMap((g, i) => [i ? ", " : "",
            g ? link(grantName(ctx.db, g), () => ctx.inspect(g)) : "the account’s own permissions"]);
    }
    function reason(side) {
        const {allow, deny} = side.sources;
        if (!side.denied) return ["Allowed by ", sources(allow)];
        return ["Denied by ", sources(deny), allow.size ? [", overriding ", sources(allow)] : ""];
    }
    const causes = lines.map(line => {
        const same = sameSources(line.direct, line.agent);
        const label = line.only ? line.title + " · " + line.only.join(", ") : line.title;
        const both = line.direct && line.agent && !same;
        return li(lines.length > 1 ? small(label) : "",
            line.direct ? div(both ? "User · " : "", reason(line.direct)) : "",
            line.agent && !same ? div("Agent · ", reason(line.agent)) : "");
    });
    return [h3("Which grants decide this?"), ul(causes)];
}

function statusMessage(result, context, separate) {
    const {status, agent, missing, denied} = result;
    const who = context.person ? context.person.name : context.template ? "This template" : "This grant";
    const session = separate ? agent ? "Agent · " : "User · " : "";
    if (status === "unknown") return session + "Coverage depends on the selected inputs or on targets outside your view.";
    if (status === "partial") {
        if (missing.some(l => l.general)) return session + "Only part of this scope is covered.";
        const where = missing.flatMap(l => l.only ? l.only.map(n => n + " (" + l.title + ")") : l.title);
        return session + (denied.length === missing.length ? "Denied for " : "Missing for ") + where.join(", ") + ".";
    }
    if (denied.length === missing.length) return session + "The required permission is explicitly denied.";
    return session + who + (context.person ? " lacks" : " does not include") + " this permission.";
}

function requirements(entry, context, follow) {
    const body = [];
    if (entry.prerequisite) {
        const [needed, operation, scope] = entry.prerequisite;
        body.push(p(operation + " also requires ", link(token(needed), () => follow(needed)), scope ? " " + scope + "." : "."));
        if (context) {
            const checks = coverage(context.db, context.rules, context.inputs, entry, context.service);
            const [user, agent] = checks;
            const together = agent && user.status === agent.status && user.missing.length === agent.missing.length &&
                user.missing.every((p, i) => p === agent.missing[i]) && user.denied.length === agent.denied.length;
            for (const check of together ? [user] : checks) {
                if (check.status === "covered") continue;
                body.push(div({class: "coverage"}, warning(),
                    span(statusMessage(check, context, checks.length === 2 && !together))));
            }
            if (checks.some(c => c.denied.length)) {
                body.push(small("Another grant cannot override a matching denial."));
            } else if (!context.person && checks.some(c => c.missing.length && c.status !== "unknown")) {
                body.push(small("The recipient may already have it through another grant."));
            }
        }
    }
    if (entry.conditions) body.push(p(linkedText(entry.conditions, follow)));
    return body.length ? [h3(entry.prerequisite ? "What else is required?" : "Related permissions"), body] : [];
}

function content(id, context, follow) {
    const entry = permission(id);
    const lines = context && explainPermission(context.db, context.rules, context.inputs, id, context.service);
    const denied = lines && lines.every(l => l.direct?.denied !== false && l.agent?.denied !== false);
    const individual = context?.person;
    const actor = individual?.name ?? "the holder";
    const message = denied ? "This rule denies permission to " : "Allows " + actor + " to ";
    let action = entry.action;
    if (lines?.every(l => l.only || l.input && l.input.field !== "spaces")) {
        if (id === "deployment.write") action = "update, start, stop and restart the selected deployments";
        if (id === "service_account.manage") action = "update and delete the selected service accounts";
    }
    return div({class: "explain-body app-scroll"},
        h3(denied ? "What does this rule prevent?" : "What does this permission allow?"),
        p(message + action + "."),
        context?.disabled ? p({class: "notice"}, "This grant is disabled. Its rules currently have no effect.") : "",
        context ? scopeDetails(entry, context, lines, denied) : possibleScopes(entry),
        individual ? why(lines, context) : "",
        denied ? "" : requirements(entry, context, follow));
}

function panel(id, context, dismiss, follow) {
    return div({class: "perm-explain"},
        div({class: "access-pane-title"}, token(id), dismiss),
        content(id, context, follow));
}

// The breakdown keeps its own panel open when a related permission is read.
export function explanation(id, context, close) {
    return panel(id, context, link("Hide", close), related => permissionDialog(related));
}

// Editors already have two panes. Open details over them so the draft,
// keyboard focus and scroll position survive browsing related permissions.
export function permissionDialog(id, context) {
    const dialog = van.tags.dialog({class: "access-ui", "data-layout": "explanation", onclose: () => dialog.remove()});
    const history = [];
    function show(name, details) {
        dialog.setAttribute("aria-label", name + " explanation");
        const follow = next => {
            history.push([name, details]);
            show(next);
        };
        const close = button({type: "button", class: "icon", "aria-label": "Close the explanation",
            onclick: () => dialog.close()}, closeIcon());
        dialog.replaceChildren(panel(name, details, close, follow));
        if (history.length) dialog.append(div({class: "foot"}, link("Back to " + history.at(-1)[0], () => show(...history.pop()))));
        dialog.querySelector("button").focus({preventScroll: true});
    }
    document.body.append(dialog);
    show(id, context);
    dialog.showModal();
}

export function prerequisiteWarnings(context) {
    const ids = new Set(context.rules.flatMap(r => r.permissions.map(p => permissionId(r.kind, p))));
    const warnings = [];
    for (const id of ids) {
        const entry = permission(id);
        if (!entry.prerequisite) continue;
        const [required, operation] = entry.prerequisite;
        const gaps = coverage(context.db, context.rules, context.inputs, entry, context.service).filter(c => c.status !== "covered");
        if (!gaps.length) continue;
        const detail = gaps.every(g => g.agent) ? " for agents" : "";
        const note = gaps.some(g => g.denied.length) ? " A rule explicitly denies it."
            : gaps.some(g => g.status === "unknown") ? " Check the scope when granting." : "";
        warnings.push(li(link(token(id), () => permissionDialog(id, context)), " · ", operation + " also requires ",
            link(token(required), () => permissionDialog(required)), detail + "." + note));
    }
    return warnings.length ? div({class: "prerequisites"}, h3(warning(), "Check related permissions"), ul(warnings),
        small("You can still save. Check the recipient’s other grants for coverage.")) : "";
}
