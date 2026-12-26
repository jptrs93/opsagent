import {test} from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {initial} from "./testdata/data.js";
import {writeSource} from "./records.js";
import {clusterScope, applies, byId, checkRule, covers, grantName, selects, exact, all as allSpaces, scopeFields, inputRef, inputsFor, problem, resources, rule, rulesOf, ruleSummary, subjects, templateGrant} from "./model.js";
import {explainPermission} from "./explain.js";
import {canRotateCustodialKeys, flatBadges, permissionColumns, permissionId, subjectRules, viewerColumns} from "./columns.js";
import {catalogue, search} from "./catalogue.js";

// Evaluate one concrete target per resource, retaining the reasons for each
// result. An absent deployment or account means no exact ID (e.g. creation).
function decisions(db, type, id, agent, targets) {
    const rows = {};
    function record(kind, permission, effect, source) {
        const row = rows[kind] ??= {};
        const reasons = row[permission] ??= {allow: [], deny: []};
        reasons[effect].push(source);
    }
    if (type === "accounts" && id === targets.accounts) {
        for (const p of ["View", "RunAs"]) record("serviceAccount", p, "allow", "Own account");
    }
    for (const grant of db.grants) {
        if (grant.disabled || !selects(grant, type, id)) continue;
        for (const r of rulesOf(db, grant)) {
            if (!applies(r, agent) || !scopeFields(r).every(k => covers(r[k], targets[k]))) continue;
            for (const p of r.permissions) record(r.kind, p, r.effect, grantName(db, grant));
        }
    }
    return rows;
}

const production = {spaces: 1, deployments: 0, accounts: 0};
const allowed = (row, p) => !!row?.[p]?.allow.length && !row[p].deny.length;

test("the editor offers the permission lists in the data model", () => {
    const dm = readFileSync(new URL("../../../datamodel/entities/core/authz.dm", import.meta.url), "utf8");
    const enums = [...dm.matchAll(/enum Authz(\w+)Permission \{([^}]+)\}/g)];
    assert.equal(Object.keys(resources).length, enums.length);
    for (const [, type, body] of enums) {
        const cases = body.replace(/\/\/.*$/gm, "");
        const kind = type[0].toLowerCase() + type.slice(1);
        const tags = [...cases.matchAll(/(?:^|\|)\s*(\w+)@(\d+)/gm)];
        const names = tags.map(m => m[1]);
        assert.deepEqual(resources[kind].permissions, names);
        const source = writeSource({rules: [rule(kind, names)]});
        assert.deepEqual(source.value.rules.rules[0].kind.value[kind].permissions, tags.map(m => Number(m[2])));
    }
    assert.equal(problem(initial), undefined);
});

test("the preview only offers grantable spaces and the admin template covers all of them", () => {
    assert.ok(initial.spaces.every(space => space.id !== 0 && space.name !== "_system"));
    for (const r of byId(initial.templates, 1).rules) {
        if (r.spaces) assert.deepEqual(r.spaces, r.kind === "custody" ? clusterScope() : allSpaces());
    }
});

test("user and agent portions of the built-ins have different permissions", () => {
    const direct = decisions(initial, "users", 1, false, production);
    const agent = decisions(initial, "users", 1, true, production);
    for (const [k, r] of Object.entries(resources)) {
        for (const p of r.permissions) assert.ok(allowed(direct[k], p), k + "." + p);
    }
    assert.ok(allowed(agent.secret, "Write"));
    assert.ok(allowed(agent.secret, "Write"));
    assert.ok(!allowed(agent.secret, "Reveal"));
    assert.ok(!allowed(agent.deployment, "ViewLogs"));
    assert.ok(!allowed(agent.deployment, "ManageIngress"));
    assert.ok(!allowed(agent.access, "Write"));
    assert.equal(agent.networkPolicy, undefined);
    assert.equal(decisions(initial, "users", 2, false, {...production, spaces: 3}).networkPolicy, undefined);
    assert.ok(allowed(agent.user, "View"));
});

test("a deny records both sources and stops taking effect when disabled", () => {
    const db = structuredClone(initial);
    const user = () => decisions(db, "users", 2, false, production);
    assert.deepEqual(user().deployment.ViewLogs, {allow: ["web_releases"], deny: ["restrict_prod_logs"]});
    byId(db.grants, 8).disabled = true;
    assert.ok(allowed(user().deployment, "ViewLogs"));
});

test("the same input can bind multiple rules, exact targets exclude creates", () => {
    const reader = byId(initial.grants, 6);
    assert.deepEqual(rulesOf(initial, reader)[0].deployments, exact(1, 2));
    assert.ok(!allowed(decisions(initial, "users", 4, false, production).deployment, "View"));
    assert.ok(allowed(decisions(initial, "users", 4, false, {...production, deployments: 1}).deployment, "View"));
    assert.ok(rulesOf(initial, byId(initial.grants, 7)).every(r => r.spaces.ids.join(",") === "1,2"));
});

test("service accounts inherit no all-user grants and can be denied self permissions", () => {
    const db = structuredClone(initial);
    const account = () => decisions(db, "accounts", 1, false, {...production, accounts: 1});
    assert.equal(account().user, undefined);
    assert.ok(allowed(account().serviceAccount, "RunAs"));
    db.grants.push({subject: subjects("accounts", 1), rules: [rule("serviceAccount", ["RunAs"], {effect: "deny", accounts: exact(1)})]});
    assert.ok(!allowed(account().serviceAccount, "RunAs"));
});

test("agent-only denies and all-user exclusions", () => {
    const db = structuredClone(initial);
    db.grants.push({subject: subjects("everyone", 1), rules: [rule("user", ["View"], {effect: "deny", delegated: true})]});
    assert.ok(allowed(decisions(db, "users", 2, false, production).user, "View"));
    assert.ok(!allowed(decisions(db, "users", 2, true, production).user, "View"));
    assert.ok(allowed(decisions(db, "users", 1, true, production).user, "View"));
});

test("the proposal keeps an admin, prevents access denies and protects bindings", () => {
    const db = structuredClone(initial);
    byId(db.grants, 2).disabled = true;
    assert.match(problem(db), /access.write/);
    const admin = rule("access", ["Write"], {effect: "deny"});
    db.grants.push({subject: subjects("users", 4), rules: [admin]});
    assert.match(problem(db), /cannot be denied/);
    admin.effect = "allow";
    assert.equal(problem(db), undefined);
    const t = byId(db.templates, 3);
    t.inputs.push({id: 2, field: "spaces", name: "other"});
    t.rules[0].spaces = inputRef(2);
    assert.equal(inputsFor(t).length, 2);
    assert.match(problem(db), /assigned template/);
});

test("summary counts distinct permissions across resources, scopes and sessions", () => {
    const rules = [
        rule("secret", ["View", "Write"], {spaces: exact(1, 2)}),
        rule("secret", ["Write"], {spaces: exact(2, 3), delegated: true}),
        rule("deployment", ["View"], {spaces: exact(1)}),
        rule("secret", ["Write"], {spaces: exact(1), effect: "deny"}),
        rule("secret", ["Write"], {spaces: exact(3), effect: "deny", delegated: true}),
    ];
    assert.deepEqual(ruleSummary(initial, rules), {permissions: 3, denials: 1, scope: "3 spaces"});
});

test("a variable template resolves to its grant scope, including exact deployments", () => {
    const template = byId(initial.templates, 4);
    const grant = {...byId(initial.grants, 6), bindings: {1: [1, 2], 2: [1, 2]}};
    assert.equal(ruleSummary(initial, template.rules).scope, "Variable scope");
    assert.deepEqual(ruleSummary(initial, rulesOf(initial, grant)), {permissions: 2, denials: 0, scope: "1 space"});
});

test("deployment scope is one choice and the removed secret permission is rejected", () => {
    assert.match(checkRule(initial, rule("deployment", ["View"], {spaces: exact(1), deployments: exact(2)}), []), /one scope/);
    assert.match(checkRule(initial, rule("secret", ["Use"], {spaces: exact(1)}), []), /permissions/);
    assert.deepEqual(ruleSummary(initial, byId(initial.templates, 1).rules),
        {permissions: 40, denials: 0, scope: "All spaces · Cluster"});
});

test("summary distinguishes service account targets and cluster permissions", () => {
    const rules = [rule("serviceAccount", ["RunAs"], {accounts: exact(1)})];
    assert.equal(ruleSummary(initial, rules).scope, "1 service account");
    assert.equal(ruleSummary(initial, byId(initial.templates, 5).rules).scope, "Cluster");
    assert.deepEqual(ruleSummary(initial, byId(initial.grants, 8).rules),
        {permissions: 0, denials: 1, scope: "1 space"});
});

test("columns use the model's permission spelling and keep unresolved inputs visible", () => {
    assert.equal(permissionId("deployment", "UseHostMounts"), "deployment.use_host_mounts");
    assert.equal(permissionId("serviceAccount", "RunAs"), "service_account.run_as");
    const template = byId(initial.templates, 4);
    const columns = permissionColumns(initial, template.rules, template.inputs, false);
    assert.deepEqual(columns.map(c => c.title), ["Cluster-wide", "All spaces", "$services"]);
    assert.equal(columns[2].rows[0].only, undefined);
    const grant = byId(initial.grants, 6);
    const bound = permissionColumns(initial, rulesOf(initial, grant), [], false);
    assert.equal(bound[2].title, "production");
    assert.deepEqual(bound[2].rows[0].only, ["payments-api", "checkout"]);
});

test("the named columns show local denies with both sources and preserve the default elsewhere", () => {
    const rules = [
        rule("deployment", ["ViewLogs"], {spaces: allSpaces(), source: "base"}),
        rule("deployment", ["ViewLogs"], {spaces: exact(1), effect: "deny", source: "lock"}),
    ];
    const [, all, prod] = permissionColumns(initial, rules, [], false);
    assert.deepEqual(all.rows[0].except, ["production"]);
    assert.equal(prod.title, "production");
    assert.deepEqual(prod.rows[0], {name: "deployment.view_logs", denied: true, allow: ["base"], deny: ["lock"], origins: new Set(rules)});
});

test("the scope columns agree with individual checks for every sample identity and target", () => {
    const db = structuredClone(initial);
    db.grants.push({name: "special_cases", subject: subjects("everyone"), rules: [
        rule("deployment", ["Write"], {spaces: allSpaces()}),
        rule("deployment", ["Write"], {effect: "deny", deployments: exact(1)}),
        rule("secret", ["Write"], {effect: "deny", spaces: allSpaces(), delegated: true}),
    ]});
    for (const type of ["users", "accounts"]) {
        for (const person of db[type]) {
            const {rules} = subjectRules(db, type, person.id);
            for (const agent of type === "users" ? [true, false] : [false]) {
                const [cluster, all, ...named] = permissionColumns(db, rules, [], agent);
                for (const space of db.spaces) {
                    const local = named.find(c => c.title === space.name);
                    const rows = [...cluster.rows, ...all.rows.filter(r => !r.except?.includes(space.name)), ...local?.rows ?? []];
                    const deployments = db.deployments.filter(d => d.space === space.id);
                    for (const target of [null, ...deployments, ...db.accounts]) {
                        const targets = {spaces: space.id, deployments: target?.space ? target.id : 0,
                            accounts: target && !target.space ? target.id : 0};
                        const expected = decisions(db, type, person.id, agent, targets);
                        const actual = new Map();
                        for (const r of rows) {
                            if (r.only && !r.only.includes(target?.name)) continue;
                            actual.set(r.name, r.denied || !!actual.get(r.name));
                        }
                        const wanted = new Map();
                        for (const [kind, permissions] of Object.entries(expected)) {
                            for (const [p, reason] of Object.entries(permissions)) {
                                wanted.set(permissionId(kind, p), reason.deny.length > 0);
                            }
                        }
                        assert.deepEqual(actual, wanted, [person.name, agent, space.name, target?.name].join(" "));
                    }
                }
            }
        }
    }
});

test("the viewer drops empty scopes and keeps agent-only columns", () => {
    const titles = (rules, service = false) => viewerColumns(initial, rules, [], service).map(c => c.title);
    assert.deepEqual(titles([]), []);
    assert.deepEqual(titles([rule("node", ["View"])]), ["Cluster-wide"]);
    assert.deepEqual(titles(byId(initial.grants, 5).rules, true), ["staging"]);
    const deny = rule("secret", ["Reveal"], {spaces: allSpaces(), delegated: true, effect: "deny"});
    assert.deepEqual(titles([deny]), ["All spaces"]);
});

test("highlighting keeps the direct and agent contributions to one permission distinct", () => {
    const {rules, inputs} = byId(initial.templates, 1);
    const [, all, ...named] = viewerColumns(initial, rules, inputs, false);
    assert.deepEqual(named.map(c => c.scope), ["system"]);
    assert.equal(named[0].rows[0].agent, undefined);
    const write = all.rows.find(r => r.name === "deployment.write");
    const deployments = rules.filter(r => r.kind === "deployment");
    assert.deepEqual(write.origins, new Set(deployments));
    assert.deepEqual(write.agent.origins, new Set(deployments.filter(r => r.delegated)));
    assert.equal(write.agent.except, undefined);
    assert.equal(all.rows.find(r => r.name === "deployment.view_logs").agent, undefined);
});

test("a named allow stays highlightable alongside the broad rule and an agent-only deny", () => {
    const broad = rule("secret", ["Write"], {spaces: allSpaces(), delegated: true});
    const prod = rule("secret", ["Write"], {spaces: exact(1)});
    const deny = rule("secret", ["Write"], {spaces: exact(1), delegated: true, effect: "deny"});
    const [all, local] = viewerColumns(initial, [broad, prod, deny], [], false);
    assert.deepEqual(all.rows[0].origins, new Set([broad]));
    assert.deepEqual(all.rows[0].except, ["production"]);
    assert.deepEqual(local.rows[0].origins, new Set([broad, prod]));
    assert.equal(local.rows[0].denied, false);
    assert.equal(local.rows[1].denied, true);
    assert.equal(local.rows[1].agentOnly, true);
    assert.deepEqual(local.rows[1].origins, new Set([broad, deny]));
});

test("the user list includes disabled grants while highlights reflect enabled grants only", () => {
    const {rules, grants} = subjectRules(initial, "users", 6);
    const disabled = byId(initial.grants, 3);
    assert.ok(grants.includes(disabled));
    const [cluster] = viewerColumns(initial, rules, [], false);
    assert.ok(cluster.rows.every(r => !r.origins.has(disabled)));
    const lena = subjectRules(initial, "users", 2);
    const prod = viewerColumns(initial, lena.rules, [], false).find(c => c.title === "production");
    const logs = prod.rows.find(r => r.name === "deployment.view_logs");
    assert.equal(logs.denied, true);
    assert.deepEqual(logs.origins, new Set([byId(initial.grants, 7), byId(initial.grants, 8)]));
    assert.deepEqual(logs.agent.origins, new Set([byId(initial.grants, 8)]));
});

test("a grant draft previews unbound scopes and resolves each input as it is assigned", () => {
    const template = byId(initial.templates, 4);
    const grant = templateGrant(template, subjects("users", 2));
    const preview = () => viewerColumns(initial, rulesOf(initial, grant), template.inputs, false)[0];
    assert.equal(preview().title, "$services");
    assert.match(problem({...initial, grants: [...initial.grants, grant]}), /Choose values for services/);
    grant.bindings[2] = [1, 4];
    assert.equal(preview().title, "production");
    assert.deepEqual(preview().rows[0].only, ["payments-api"]);
    assert.equal(problem({...initial, grants: [...initial.grants, grant]}), undefined);
    assert.deepEqual(template.rules[0].deployments, inputRef(2));
});

test("the search finds a permission by its id, its words and its resource", () => {
    assert.equal(catalogue.length, 40);
    assert.ok(catalogue.every(entry => entry.hint));
    const ids = query => search(query).map(entry => entry.id);
    assert.deepEqual(ids("logs"), ["deployment.view_logs", "node.view_logs"]);
    assert.deepEqual(ids("deployment.view"), ["deployment.view", "deployment.view_logs", "secret.view"]);
    assert.deepEqual(ids("read the value"), ["secret.reveal"]);
    assert.deepEqual(ids("Plain values"), ["plain_value.view", "plain_value.write", "plain_value.delete"]);
    assert.equal(ids("").length, 40);
    assert.deepEqual(ids("no such permission"), []);
});

test("a flat badge names every space a decision holds in and keeps a deny apart", () => {
    const {rules} = subjectRules(initial, "users", 2);
    const badges = flatBadges(viewerColumns(initial, rules, [], false));
    const logs = badges.filter(badge => badge.name === "deployment.view_logs");
    assert.deepEqual(logs.map(badge => [badge.denied, badge.spaces, badge.agent]),
        [[false, ["development", "staging"], false], [true, ["production"], true]]);
    assert.deepEqual(logs[1].reasons, ["restrict_prod_logs overrides web_releases", "restrict_prod_logs"]);
    const user = badges.find(badge => badge.name === "user.view");
    assert.deepEqual([user.scope, user.spaces, user.agent], ["cluster", [], true]);
    assert.equal(new Set(badges.map(badge => badge.name)).size, 16);
});

test("a flat badge of all spaces takes in the spaces that decide the same and names the others", () => {
    const rules = [
        rule("secret", ["View"], {spaces: allSpaces()}),
        rule("secret", ["View"], {spaces: exact(2)}),
        rule("secret", ["View"], {spaces: exact(1), effect: "deny"}),
    ];
    const badges = flatBadges(viewerColumns(initial, rules, [], true));
    assert.deepEqual(badges.map(badge => [badge.denied, badge.scope, badge.spaces, badge.except]),
        [[false, "all", [], ["production"]], [true, "spaces", ["production"], []]]);
    const template = byId(initial.templates, 4);
    const [view] = flatBadges(viewerColumns(initial, template.rules, template.inputs, false));
    assert.deepEqual([view.spaces, view.only], [["$services"], undefined]);
});

test("the explanation of a permission sets the user and the agent decision of each scope side by side", () => {
    const {rules} = subjectRules(initial, "users", 2);
    const logs = explainPermission(initial, rules, [], "deployment.view_logs");
    assert.deepEqual(logs.map(line => [line.title, line.direct?.denied, line.agent?.denied]),
        [["development", false, undefined], ["production", true, true], ["staging", false, undefined]]);
    assert.deepEqual([logs[1].direct.deny, logs[1].direct.allow, logs[1].agent.allow],
        [["restrict_prod_logs"], ["web_releases"], []]);
    const [user] = explainPermission(initial, rules, [], "user.view");
    assert.deepEqual([user.title, user.direct.denied, user.agent.denied], ["Cluster-wide", false, false]);
    assert.deepEqual(explainPermission(initial, rules, [], "node.view"), []);
    assert.ok(catalogue.every(entry => entry.reach));
});

test("a visible grant can refer to a deployment outside the viewer's stream", () => {
    const db = {...initial, deployments: [], spaces: []};
    const rules = [rule("deployment", ["ViewLogs"], {deployments: exact(102)})];
    assert.equal(ruleSummary(db, rules).scope, "Space unknown");
    const [column] = viewerColumns(db, rules, [], false);
    assert.equal(column.title, "Space unknown");
    assert.deepEqual(column.rows[0].only, ["Deployment #102"]);
    assert.deepEqual(db.deployments, []);
});

test("custody rotation separates system ingress from spaces and obeys denials and delegation", () => {
    const rotation = (spaces, fields) => rule("custody", ["Rotate"], {spaces, ...fields});
    const admin = subjectRules(initial, "users", 1).rules;
    assert.equal(canRotateCustodialKeys(admin, 0), true);
    assert.equal(canRotateCustodialKeys(admin, 1, true), false);
    assert.equal(canRotateCustodialKeys([rotation(allSpaces())], 0), false);
    assert.equal(canRotateCustodialKeys([rotation(exact(1))], 2), false);
    assert.equal(canRotateCustodialKeys([rotation(exact(1))], 1), true);
    assert.match(checkRule(initial, rule("secret", ["Write"], {spaces: clusterScope()}), []), /scope/);
    const rules = [rotation(clusterScope(), {delegated: true}), rotation(allSpaces(), {effect: "deny"})];
    assert.equal(canRotateCustodialKeys(rules, 0, true), true);
    assert.equal(canRotateCustodialKeys(rules, 1, true), false);
    const columns = viewerColumns(initial, rules, [], false);
    assert.deepEqual(columns.map(c => [c.title, c.rows[0].denied]), [["All spaces", true], ["System ingress", false]]);
    assert.deepEqual(flatBadges(columns).map(b => [b.spaces, b.denied]), [[["System ingress"], false], [[], true]]);
    const lines = explainPermission(initial, rules, [], "custody.rotate");
    assert.deepEqual(lines.map(l => [l.title, l.direct.denied, l.agent.denied]),
        [["All spaces", true, true], ["System ingress", false, false]]);
});
