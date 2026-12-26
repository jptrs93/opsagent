// A named exception in either session needs its own row, even if the other
// session gets its decision from an all-spaces rule. Keep IDs until display.
import {applies, byId, covers, target} from "./model.js";
import {decision} from "./columns.js";
import {permission} from "./catalogue.js";

function matching(rules, id) {
    const entry = permission(id);
    return rules.filter(r => r.kind === entry.kind && r.permissions.includes(entry.permission));
}

// Each rule changes the answer at a space, an exact target or an input.
// The default represents everything else, including future records.
function scopes(db, rules, inputs) {
    const points = new Map();
    for (const r of rules) {
        const scope = r.spaces ?? r.deployments ?? r.accounts;
        if (scope?.mode === "cluster") points.set("system", {system: true, title: "System ingress"});
        if (!scope || scope.mode === "all" || scope.mode === "cluster") {
            points.set("default", {general: true, title: r.spaces ? "All spaces" : r.accounts ? "All accounts" : "Cluster-wide"});
        } else if (scope.mode === "input") {
            const input = byId(inputs, scope.id);
            points.set("$" + input.id, {input, title: "$" + input.name});
        } else if (r.spaces) {
            for (const space of scope.ids) points.set("s" + space, {space, title: target(db, "spaces", space).name});
        } else {
            const field = r.deployments ? "deployments" : "accounts";
            for (const id of scope.ids) {
                const item = target(db, field, id);
                const title = r.accounts ? "Service accounts" : item.hidden ? "Space unknown" : target(db, "spaces", item.space).name;
                points.set("t" + id, {id, space: item.space, title, only: [item.name], hidden: item.hidden});
            }
        }
    }
    return [...points.values()].sort((a, b) => Number(!!b.general) - Number(!!a.general) || a.title.localeCompare(b.title));
}

function includes(r, point) {
    const scope = r.spaces ?? r.deployments ?? r.accounts;
    if (point.system) return scope?.mode === "cluster";
    if (!scope || scope.mode === "all" || scope.mode === "cluster") return true;
    if (scope.mode === "input") return scope.id === point.input?.id;
    return covers(scope, r.spaces ? point.space : point.id);
}

function at(rules, point, agent) {
    const selected = rules.filter(r => applies(r, agent) && includes(r, point));
    if (!selected.length) return;
    const sources = {allow: new Set(), deny: new Set()};
    for (const r of selected) sources[r.effect].add(r.origin);
    return {...decision(selected), sources};
}

export function sameSources(a, b) {
    if (!a || !b) return a === b;
    return a.sources.allow.size === b.sources.allow.size && a.sources.deny.size === b.sources.deny.size &&
        [...a.sources.allow].every(origin => b.sources.allow.has(origin)) &&
        [...a.sources.deny].every(origin => b.sources.deny.has(origin));
}

export function explainPermission(db, rules, inputs, name, service = false) {
    const group = matching(rules, name);
    const lines = [];
    for (const point of scopes(db, group, inputs)) {
        const direct = at(group, point, false);
        const agent = service ? undefined : at(group, point, true);
        if (!direct && !agent) continue;
        const row = point.only && lines.find(l => l.only && l.title === point.title && sameSources(l.direct, direct) && sameSources(l.agent, agent));
        if (row) row.only.push(...point.only);
        else lines.push({...point, direct, agent});
    }
    return lines;
}

// Compare allowed targets with the prerequisite in the same session.
// Check exceptions introduced by either permission, including a deny that
// names one deployment inside an otherwise covered space.
export function coverage(db, rules, inputs, entry, service = false) {
    const action = matching(rules, entry.id);
    const required = matching(rules, entry.prerequisite[0]);
    const points = scopes(db, [...action, ...required], inputs);
    const results = [];
    for (const agent of service ? [false] : [false, true]) {
        const allowed = points.filter(p => at(action, p, agent)?.denied === false);
        if (!allowed.length) continue;
        const missing = [];
        const denied = [];
        for (const point of allowed) {
            const check = at(required, point, agent);
            if (!check || check.denied) missing.push(point);
            if (check?.denied) denied.push(point);
        }
        // Two different inputs can resolve to overlapping lists. A hidden
        // deployment's space can also determine whether a rule covers it.
        const depends = points.some(p => p.input || p.hidden) && points.length > 1 &&
            required.some(r => applies(r, agent) && (r.effect === "deny" || missing.length && !includes(r, {})));
        const status = depends ? "unknown" : !missing.length ? "covered"
            : missing.length === allowed.length ? "missing" : "partial";
        results.push({agent, status, missing, denied});
    }
    return results;
}
