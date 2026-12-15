import test from "node:test";
import assert from "node:assert/strict";
import {initial} from "../../fixtures/access/data.js";
import {catalogue, permission} from "./catalogue.js";
import {coverage, explainPermission} from "./explain.js";
import {subjectRules} from "./columns.js";
import {all, exact, inputRef, rule, rulesOf, subjects} from "./model.js";

const deletion = permission("deployment.delete");
const deploy = (permissions, options) => rule("deployment", permissions, options);
const checks = (rules, inputs = []) => coverage(initial, rules, inputs, deletion);
const statuses = results => results.map(r => r.status);

test("the catalogue describes every action and links only to known permissions", () => {
    for (const entry of catalogue) {
        assert.ok(entry.action, entry.id);
        if (entry.prerequisite) assert.equal(permission(entry.prerequisite[0]).kind, entry.kind);
        for (const name of entry.conditions?.match(/[a-z_]+\.[a-z_]+/g) ?? []) assert.ok(permission(name), name);
    }
    assert.equal(permission("deployment.view_logs").prerequisite, undefined);
    assert.equal(permission("secret.reveal").prerequisite, undefined);
});

test("a template input, bound grant and combined recipient view have different scopes", () => {
    const template = initial.templates.find(t => t.name === "space_admin");
    const grant = initial.grants.find(g => g.name === "dev_admins");
    const [line] = explainPermission(initial, template.rules, template.inputs, deletion.id);
    assert.equal(line.title, "$spaces");
    assert.equal(line.input.field, "spaces");
    assert.deepEqual(statuses(checks(template.rules, template.inputs)), ["covered", "covered"]);
    const [bound] = explainPermission(initial, rulesOf(initial, grant), [], deletion.id);
    assert.equal(bound.title, "development");
    const {rules} = subjectRules(initial, "users", 2);
    const [user] = explainPermission(initial, rules, [], deletion.id);
    assert.deepEqual([...user.direct.sources.allow], [grant]);
    assert.deepEqual([...user.agent.sources.allow], [grant]);
});

test("a narrow view grant does not cover every deployment or future deployments", () => {
    const inSpace = deploy(["Delete"], {spaces: exact(1)});
    const named = deploy(["View"], {deployments: exact(1, 2, 3)});
    assert.deepEqual(statuses(checks([inSpace, named])), ["partial"]);
    const one = deploy(["Delete"], {deployments: exact(1)});
    assert.deepEqual(statuses(checks([one, deploy(["View"], {spaces: exact(1)})])), ["covered"]);
    assert.deepEqual(statuses(checks([one, deploy(["View"], {spaces: exact(2)})])), ["missing"]);
});

test("an agent-only exception inherits the user's broader decision in the same row", () => {
    const rules = [
        deploy(["View", "Delete"], {spaces: all(), delegated: true}),
        deploy(["View"], {deployments: exact(2), delegated: true, effect: "deny"}),
    ];
    const results = checks(rules);
    assert.deepEqual(statuses(results), ["covered", "partial"]);
    assert.deepEqual(results[1].denied[0].only, ["checkout"]);
    const [, exception] = explainPermission(initial, rules, [], "deployment.view");
    assert.equal(exception.direct.denied, false);
    assert.equal(exception.agent.denied, true);
    rules.push(deploy(["Delete"], {deployments: exact(2), delegated: true, effect: "deny"}));
    assert.deepEqual(statuses(checks(rules)), ["covered", "covered"]);
});

test("the editor distinguishes missing direct, delegated and denied actions", () => {
    const rules = [deploy(["Delete"], {spaces: all(), delegated: true})];
    assert.deepEqual(statuses(checks(rules)), ["missing", "missing"]);
    rules.push(deploy(["View"], {spaces: all()}));
    assert.deepEqual(statuses(checks(rules)), ["covered", "missing"]);
    rules.push(deploy(["Delete"], {spaces: all(), effect: "deny"}));
    assert.deepEqual(checks(rules), []);
});

test("distinct template inputs may overlap after binding", () => {
    const inputs = [{id: 1, name: "services", field: "deployments"}, {id: 2, name: "readable", field: "spaces"}];
    const rules = [deploy(["Delete"], {deployments: inputRef(1)}), deploy(["View"], {spaces: inputRef(2)})];
    assert.deepEqual(statuses(checks(rules, inputs)), ["unknown"]);
    assert.deepEqual(statuses(checks([rules[0], deploy(["View"], {spaces: all()})], inputs)), ["covered"]);
});

test("a second enabled grant can supply a prerequisite without changing the first grant", () => {
    const grant = {id: 1, subject: subjects("users", 2), rules: [deploy(["Delete"], {spaces: exact(1)})]};
    const other = {id: 2, subject: subjects("users", 2), rules: [deploy(["View"], {spaces: all()})]};
    const combined = () => subjectRules({...initial, grants: [grant, other]}, "users", 2).rules;
    assert.deepEqual(statuses(checks(grant.rules)), ["missing"]);
    assert.deepEqual(statuses(checks(combined())), ["covered"]);
    other.disabled = true;
    assert.deepEqual(statuses(checks(combined())), ["missing"]);
});

test("service accounts have no agent column and can see their own account", () => {
    const {rules} = subjectRules(initial, "accounts", 1);
    rules.push(rule("serviceAccount", ["Manage"], {accounts: exact(1), delegated: true}));
    const [line] = explainPermission(initial, rules, [], "service_account.manage", true);
    assert.equal(line.agent, undefined);
    assert.deepEqual(statuses(coverage(initial, rules, [], permission("service_account.manage"), true)), ["covered"]);
});
