import {applies, byId, covers, target as record, exact, grantName, rule, rulesOf, selects} from "./model.js";

const snake = name => name.replace(/([a-z])([A-Z])/g, "$1_$2").toLowerCase();
export const permissionId = (kind, permission) => snake(kind) + "." + snake(permission);

export function subjectRules(db, type, id) {
    const grants = db.grants.filter(g => selects(g, type, id));
    const rules = grants.filter(g => !g.disabled).flatMap(g => rulesOf(db, g).map(r => ({...r, origin: g, source: grantName(db, g)})));
    if (type === "accounts") {
        rules.push(rule("serviceAccount", ["View", "RunAs"], {accounts: exact(id), source: "Own account"}));
    }
    return {grants, rules};
}

// System ingress has no space. The wire query uses 0 to select it.
export function canRotateCustodialKeys(rules, spaceId, agent = false) {
    const relevant = rules.filter(r => r.kind === "custody" && r.permissions.includes("Rotate")
        && applies(r, agent) && (spaceId === 0 ? r.spaces.mode === "cluster" : covers(r.spaces, spaceId)));
    return relevant.length > 0 && !decision(relevant).denied;
}

export function decision(rules) {
    const allow = new Set();
    const deny = new Set();
    for (const r of rules) {
        if (r.source) (r.effect === "deny" ? deny : allow).add(r.source);
    }
    return {denied: rules.some(r => r.effect === "deny"), allow: [...allow], deny: [...deny],
        origins: new Set(rules.map(r => r.origin))};
}

function sameDecision(a, b) {
    return a.denied === b.denied && a.allow.join() === b.allow.join() && a.deny.join() === b.deny.join();
}

// Evaluate the default for this permission, then each explicitly named
// target against both its own rules and the default. Exact targets cannot
// grant permission to create another deployment or service account.
function entries(db, inputs, name, rules) {
    const general = [];
    const targets = new Map();
    for (const r of rules) {
        const target = r.deployments ?? r.accounts;
        if (!target || target.mode === "all") {
            general.push(r);
            continue;
        }
        const field = r.deployments ? "deployments" : "accounts";
        const names = target.mode === "input" ? ["$" + byId(inputs, target.id).name]
            : target.ids.map(id => record(db, field, id).name);
        for (const item of names) {
            if (!targets.has(item)) targets.set(item, []);
            targets.get(item).push(r);
        }
    }
    const rows = [];
    if (general.length) rows.push({name, ...decision(general)});
    for (const [target, specific] of targets) {
        const row = decision([...general, ...specific]);
        const same = rows.find(other => other.only && sameDecision(other, row)
            && other.origins.size === row.origins.size && [...row.origins].every(o => other.origins.has(o)));
        if (same) same.only.push(target);
        else rows.push({name, ...row, only: [target]});
    }
    return rows;
}

// All spaces is the open-ended default. Only a named scope or an exception
// needs its own column. Evaluate each name independently so a local deny
// can override a broad allow without duplicating unrelated permissions.
export function permissionColumns(db, rules, inputs, agent) {
    const byPermission = new Map();
    for (const r of rules) {
        if (!applies(r, agent)) continue;
        // Preserve the original rule (or grant) when splitting a scope into
        // individual deployments. The viewer highlights these exact sources.
        const scoped = {...r, origin: r.origin ?? r};
        for (const p of r.permissions) {
            const key = permissionId(r.kind, p);
            if (!byPermission.has(key)) byPermission.set(key, []);
            byPermission.get(key).push(scoped);
        }
    }
    const cluster = {title: "Cluster-wide", scope: "cluster", rows: []};
    const all = {title: "All spaces", scope: "all", rows: []};
    const named = new Map();
    function add(key, title, rows) {
        if (!named.has(key)) named.set(key, {title, scope: "space", rows: []});
        named.get(key).rows.push(...rows);
    }
    for (const [name, group] of [...byPermission].sort(([a], [b]) => a.localeCompare(b))) {
        if (!group[0].spaces && !group[0].deployments) {
            cluster.rows.push(...entries(db, inputs, name, group));
            continue;
        }
        const system = group.filter(r => r.spaces?.mode === "cluster");
        if (system.length) {
            named.set("system", {title: "System ingress", scope: "system", rows: entries(db, inputs, name, system)});
        }
        const wide = [];
        const specific = new Map();
        const argumentsById = new Map();
        function include(map, id, r) {
            if (!map.has(id)) map.set(id, []);
            map.get(id).push(r);
        }
        for (const r of group) {
            if (r.deployments?.mode === "input") {
                include(argumentsById, r.deployments.id, {...r, deployments: undefined});
            } else if (r.spaces?.mode === "input") {
                include(argumentsById, r.spaces.id, r);
            } else if (r.deployments?.mode === "exact") {
                for (const id of r.deployments.ids) {
                    const {space} = record(db, "deployments", id);
                    include(specific, space, {...r, deployments: exact(id)});
                }
            } else if (r.spaces.mode === "exact") {
                for (const id of r.spaces.ids) include(specific, id, r);
            } else {
                wide.push(r);
            }
        }
        const defaults = entries(db, inputs, name, wide);
        for (const [id, local] of specific) {
            const space = id === undefined ? {name: "Space unknown"} : record(db, "spaces", id);
            const scoped = entries(db, inputs, name, [...wide, ...local]);
            // Keep a shared decision in All spaces. A different outcome
            // belongs under this space, with its exception on the default.
            for (const row of defaults) {
                // A local rule needs a highlightable row even if a broad rule
                // already allows the action. Exclusions alone add no source.
                const match = scoped.findIndex(other => other.only?.join() === row.only?.join()
                    && sameDecision(other, row) && [...other.origins].every(o => row.origins.has(o)));
                if (match >= 0) scoped.splice(match, 1);
                else (row.except ??= []).push(space.name);
            }
            if (scoped.length) add(id, space.name, scoped);
        }
        all.rows.push(...defaults);
        for (const [id, local] of argumentsById) {
            const label = "$" + byId(inputs, id).name;
            add(label, label, entries(db, inputs, name, local));
        }
    }
    return [cluster, all, ...[...named.values()].sort((a, b) => a.title.localeCompare(b.title))];
}

// Resolve each session independently. A direct allow and an agent-only
// deny can coexist for the same permission on the same target.
export function viewerColumns(db, rules, inputs, service) {
    const columns = permissionColumns(db, rules, inputs, false);
    const agents = service ? [] : permissionColumns(db, rules, inputs, true);
    for (const {title, rows, scope} of agents) {
        let column = columns.find(c => c.title === title && c.scope === scope);
        if (!column) {
            column = {title, scope, rows: []};
            columns.push(column);
        }
        for (const agent of rows) {
            const match = column.rows.find(r => r.name === agent.name && r.denied === agent.denied
                && r.only?.join() === agent.only?.join() && !r.agent
                && (!r.except || r.except.every(space => agent.except?.includes(space))));
            if (match) match.agent = agent;
            else column.rows.push({...agent, agent, agentOnly: true});
        }
        column.rows.sort((a, b) => a.name.localeCompare(b.name));
    }
    const [cluster, all, ...named] = columns;
    return [cluster, all, ...named.sort((a, b) => a.title.localeCompare(b.title))].filter(c => c.rows.length);
}

const reasonOf = ({denied, deny, allow}) =>
    denied ? deny.join(", ") + (allow.length ? " overrides " + allow.join(", ") : "") : allow.join(", ");

// One badge per decision on a permission, with every scope it holds in. A
// named space that decides as all spaces do is part of all spaces.
export function flatBadges(columns) {
    const badges = new Map();
    for (const {title, scope, rows} of columns) {
        for (const row of rows) {
            const key = [row.name, row.denied, row.only, !!row.agent, !!row.agentOnly, scope === "system"].join("|");
            if (!badges.has(key)) {
                badges.set(key, {name: row.name, denied: row.denied, only: row.only, agent: !!row.agent,
                    agentOnly: !!row.agentOnly, scope: "cluster", spaces: [], except: [], reasons: [], origins: new Set()});
            }
            const badge = badges.get(key);
            if (scope === "all") {
                badge.scope = "all";
                badge.except = row.except ?? [];
            } else if (scope === "space" || scope === "system") {
                if (badge.scope === "cluster") badge.scope = "spaces";
                badge.spaces.push(title);
            }
            for (const part of [row, row.agent]) {
                if (!part) continue;
                for (const origin of part.origins) badge.origins.add(origin);
                const reason = reasonOf(part);
                if (reason && !badge.reasons.includes(reason)) badge.reasons.push(reason);
            }
        }
    }
    const list = [...badges.values()];
    for (const badge of list) {
        if (badge.scope !== "all") continue;
        badge.except = badge.except.filter(space => !badge.spaces.includes(space));
        badge.spaces = [];
    }
    return list.sort((a, b) => a.name.localeCompare(b.name) || a.denied - b.denied);
}

export const rowReason = reasonOf;
