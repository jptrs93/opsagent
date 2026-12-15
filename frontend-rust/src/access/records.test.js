import {test} from "node:test";
import assert from "node:assert/strict";
import {initial} from "./testdata/data.js";
import {readGrant, readTemplate, writeGrant, writeTemplate} from "./records.js";
import {all, exact, inputRef, rule, subjects} from "./model.js";

test("the editor round trips all grant scopes and template bindings through the WASM presentation shapes", () => {
    const templates = [...initial.templates, {id: 6, name: "runner", inputs: [{id: 3, field: "accounts", name: "identities"}],
        rules: [rule("serviceAccount", ["RunAs"], {accounts: inputRef(3)}),
            rule("deployment", ["Write"], {deployments: exact(2)}),
            rule("secret", ["Delete", "Write"], {spaces: exact(1, 2), effect: "deny", delegated: true})]}];
    for (const t of templates) {
        const decoded = readTemplate(writeTemplate(t));
        assert.deepEqual(decoded.rules, t.rules);
        assert.deepEqual(decoded.inputs, t.inputs);
    }
    const grants = [...initial.grants, {id: 9, subject: subjects("accounts", 2), template: 6, bindings: {3: [1]}},
        {id: 10, subject: subjects("everyone"), rules: [rule("serviceAccount", ["View"], {accounts: exact(1)}),
            rule("deployment", ["View"], {deployments: exact(2)}), rule("secret", ["Write", "Delete"], {spaces: exact(1)})]}];
    for (const g of grants) {
        const decoded = readGrant(writeGrant(g, templates));
        assert.deepEqual(decoded.subject, g.subject);
        assert.deepEqual(decoded.rules, g.rules);
        assert.deepEqual(decoded.bindings, g.bindings);
        assert.equal(decoded.template, g.template);
    }
    assert.deepEqual(writeGrant(grants.at(-1), templates).grant.value.rules.rules[2].kind.value.secret.permissions, [4, 6]);
});

test("a scope and the users of a grant are written as one case of a selection", () => {
    const body = r => Object.values(r.kind.value)[0];
    const direct = writeGrant({id: 11, subject: subjects("users", 1), rules: [rule("secret", ["View"], {spaces: all()}),
        rule("secret", ["View"], {spaces: exact(2)}), rule("deployment", ["View"], {spaces: all()}),
        rule("deployment", ["View"], {deployments: exact(3)}), rule("serviceAccount", ["View"]), rule("serviceAccount", ["View"], {accounts: exact(4)})]}, []);
    assert.deepEqual(direct.users, {value: {exactUsers: {users: [1]}}});
    assert.deepEqual(direct.grant.value.rules.rules.map(body), [
        {permissions: [1], spaces: {value: {allSpaces: {}}}},
        {permissions: [1], spaces: {value: {spaces: {values: [2]}}}},
        {permissions: [1], scope: {value: {allSpaces: {}}}},
        {permissions: [1], scope: {value: {deployments: {values: [3]}}}},
        {permissions: [1], serviceAccounts: {value: {allServiceAccounts: {}}}},
        {permissions: [1], serviceAccounts: {value: {serviceAccounts: {values: [4]}}}},
    ]);
    assert.deepEqual(writeGrant({subject: subjects("everyone", 5), rules: []}, []).users, {value: {allUsers: {excluding: [5]}}});
    assert.deepEqual(writeGrant({subject: subjects("accounts", 6), rules: []}, []).users, {value: {exactServiceAccounts: {serviceAccounts: [6]}}});
    const template = writeTemplate({id: 7, name: "t", inputs: [{id: 1, field: "accounts", name: "who"}], rules: [rule("serviceAccount", ["RunAs"], {accounts: inputRef(1)})]});
    assert.deepEqual(body(template.spec.rules[0]), {permissions: [3], serviceAccounts: {value: {argument: {argumentId: 1}}}});
});
