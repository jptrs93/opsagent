// Editor model for datamodel/entities/core/authz*.dm. Each rule selects one
// resource. An input replaces a scope, never a permission or an effect.
export const resources = {
    deployment: {name: "Deployments", scopes: ["spaces", "deployments"],
        permissions: ["View", "ViewLogs", "Write", "Delete", "UseHostMounts", "UseHostNetwork", "UsePrivilegedPorts", "ManageIngress"]},
    secret: {name: "Secrets", scopes: ["spaces"], permissions: ["View", "Reveal", "Write", "Delete"]},
    plainValue: {name: "Plain values", scopes: ["spaces"], permissions: ["View", "Write", "Delete"]},
    asset: {name: "Assets", scopes: ["spaces"], permissions: ["View", "Write", "Delete"]},
    networkPolicy: {name: "Network policies", scopes: [], permissions: ["View", "Manage"]},
    serviceAccount: {name: "Service accounts", scopes: ["accounts"], permissions: ["View", "Manage", "RunAs"]},
    node: {name: "Nodes", scopes: [], permissions: ["View", "ViewLogs", "Enrol", "Update", "Evict", "Upgrade"]},
    space: {name: "Spaces", scopes: [], permissions: ["Manage"]},
    nodeAccessPolicy: {name: "Node access policies", scopes: [], permissions: ["View", "Manage"]},
    spaceDomainPolicy: {name: "Space domain policies", scopes: [], permissions: ["View", "Manage"]},
    cluster: {name: "Cluster", scopes: [], permissions: ["View", "Configure"]},
    user: {name: "Users", scopes: [], permissions: ["View"]},
    access: {name: "Access control", scopes: [], permissions: ["View", "Write"]},
    custody: {name: "Custodial keys", scopes: ["spaces"], permissions: ["Rotate"]},
};

export const scopeNames = {spaces: "Spaces", deployments: "Deployments", accounts: "Service accounts"};
export const permissionName = p => p.replace(/[A-Z]/g, (letter, i) => i ? " " + letter.toLowerCase() : letter);
export const byId = (list, id) => list.find(row => row.id === id);

// A visible grant or template can name a record outside the viewer's
// stream. Display its ID without adding it to the selectable catalogue.
const labels = {users: "User", accounts: "Service account", deployments: "Deployment", spaces: "Space"};
export function target(db, field, id) {
    return byId(db[field], id) ?? {id, name: labels[field] + " #" + id, hidden: true};
}

export const exact = (...ids) => ({mode: "exact", ids});
export const all = () => ({mode: "all"});
export const clusterScope = () => ({mode: "cluster"});
export const inputRef = id => ({mode: "input", id});
export const subjects = (type, ...ids) => ({type, ids});

export function rule(kind, permissions = [], fields = {}) {
    const r = {kind, permissions, effect: "allow", delegated: false};
    if (kind === "serviceAccount") r.accounts = all();
    if (resources[kind].scopes.includes("spaces") && !fields.deployments) r.spaces = exact();
    return {...r, ...fields};
}

export const scopeFields = r => resources[r.kind].scopes.filter(key => r[key]);

export function selects(grant, type, id) {
    const s = grant.subject;
    if (s.type === "everyone") return type === "users" && !s.ids.includes(id);
    return s.type === type && s.ids.includes(id);
}

export function rulesOf(db, grant) {
    if (!grant.template) return grant.rules;
    return byId(db.templates, grant.template).rules.map(r => {
        const expanded = {...r};
        for (const key of scopeFields(r)) {
            const scope = r[key];
            // In the editor, an unbound input still represents the template
            // scope. Saved grants have a nonempty binding for every input.
            if (scope.mode === "input" && grant.bindings[scope.id].length) {
                expanded[key] = exact(...grant.bindings[scope.id]);
            }
        }
        return expanded;
    });
}

// Summarise the stated rules. A permission may occur in both session types,
// in several spaces and on both sides of a deny. Count it once per effect.
export function ruleSummary(db, rules) {
    const actions = {allow: new Set(), deny: new Set()};
    const spaces = new Set();
    const accounts = new Set();
    let allSpaces = false;
    let cluster = false;
    let variable = false;
    for (const r of rules) {
        for (const p of r.permissions) actions[r.effect].add(r.kind + "." + p);
        if (scopeFields(r).some(k => r[k].mode === "input")) {
            variable = true;
        } else if (r.accounts?.mode === "exact") {
            for (const id of r.accounts.ids) accounts.add(id);
        } else if (r.spaces?.mode === "cluster" || !r.spaces && !r.deployments) {
            cluster = true;
        } else if (r.deployments?.mode === "exact") {
            for (const id of r.deployments.ids) spaces.add(target(db, "deployments", id).space);
        } else if (r.spaces.mode === "exact") {
            for (const id of r.spaces.ids) spaces.add(id);
        } else {
            allSpaces = true;
        }
    }
    const parts = [];
    if (variable) parts.push("Variable scope");
    else if (allSpaces) parts.push("All spaces");
    else if (spaces.has(undefined)) parts.push("Space unknown");
    else if (spaces.size) parts.push(countLabel(spaces.size, "space"));
    if (accounts.size) parts.push(countLabel(accounts.size, "service account"));
    if (cluster) parts.push("Cluster");
    return {permissions: actions.allow.size, denials: actions.deny.size, scope: parts.join(" · ")};
}

export const countLabel = (n, noun) => n + " " + noun + (n === 1 ? "" : "s");

export const inputsFor = template => template.inputs.filter(a =>
    template.rules.some(r => r[a.field]?.mode === "input" && r[a.field].id === a.id));

export function templateGrant(template, subject) {
    return {subject, template: template.id, bindings: Object.fromEntries(template.inputs.map(a => [a.id, []]))};
}

export function covers(scope, id) {
    if (scope.mode === "all" || scope.mode === "cluster") return true;
    return scope.mode === "exact" && scope.ids.includes(id);
}

export const applies = (r, agent) => r.effect === "allow" ? !agent || r.delegated : agent || !r.delegated;

export const grantName = (db, g) => g.name || (g.template ? byId(db.templates, g.template).name : "Direct grant #" + g.id);
export const references = (db, t) => db.grants.filter(g => g.template === t.id);
const identifier = /^[a-z][a-z0-9_]{0,63}$/;

export function inputProblem(inputs) {
    if (!inputs.every(a => identifier.test(a.name))) return "Give each input a lowercase identifier.";
    if (new Set(inputs.map(a => a.name)).size !== inputs.length) return "Use distinct input names.";
}

export function checkRule(db, r, inputs) {
    const {name, permissions} = resources[r.kind];
    if (!r.permissions.length || !r.permissions.every(p => permissions.includes(p))) return "Choose permissions for " + name + ".";
    if (r.kind === "access" && r.effect === "deny") return "Access control cannot be denied.";
    if (new Set(r.permissions).size !== r.permissions.length) return "Choose each permission once.";
    const keys = scopeFields(r);
    if (resources[r.kind].scopes.length && keys.length !== 1) return "Choose one scope for " + name + ".";
    for (const k of keys) {
        const s = r[k];
        if (s.mode === "input") {
            if (byId(inputs, s.id)?.field !== k) return "Choose a matching template input.";
        } else if (s.mode === "exact") {
            if (s.ids.length) continue;
            return "Select at least one item under " + scopeNames[k] + " for " + name + ".";
        } else if (s.mode === "cluster" && r.kind === "custody") {
            continue;
        } else if (s.mode !== "all" || k === "deployments") {
            return "Choose a scope for " + name + ".";
        }
    }

}

// Validate the proposed catalogue together. A change to a template affects
// every grant using it, including those currently disabled.
export function problem(db) {
    for (const list of [db.templates, db.grants]) {
        const names = new Set();
        for (const item of list) {
            if (item.inputs && !item.name) return "Give the template a name.";
            if (item.name && !identifier.test(item.name)) return "Use up to 64 lowercase letters, digits or underscores. Start with a letter.";
            if (item.name && names.has(item.name)) return "That name is already in use.";
            names.add(item.name);
            if (item.rules) {
                if (!item.rules.length) return "Add a rule.";
                for (const r of item.rules) {
                    const error = checkRule(db, r, item.inputs);
                    if (error) return error;
                }
            }
            if (item.inputs) {
                if (inputsFor(item).length !== item.inputs.length) return "Use each input in at least one rule.";
                const error = inputProblem(item.inputs);
                if (error) return error;
            }
        }
    }
    let admin = false;
    for (const g of db.grants) {
        if (g.subject.type !== "everyone" && !g.subject.ids.length) return "Choose who will receive this grant.";
        if (g.template) {
            const t = byId(db.templates, g.template);
            if (!t) return "Reassign or revoke grants using this template first.";
            if (Object.keys(g.bindings).length !== t.inputs.length || t.inputs.some(a => !(a.id in g.bindings))) {
                return "This changes the inputs of an assigned template. Duplicate it to create a new version.";
            }
            for (const a of t.inputs) {
                if (!g.bindings[a.id].length) return "Choose values for " + a.name + ".";
            }
        }
        for (const r of rulesOf(db, g)) {
            const error = checkRule(db, r, []);
            if (error) return error;
            if (r.kind === "access" && r.permissions.includes("Write") && !g.disabled
                && db.users.some(u => selects(g, "users", u.id))) admin = true;
        }
    }
    if (!admin) return "Keep at least one user with access.write. Grant another user this permission first.";
}
