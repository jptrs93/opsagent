import {test} from "node:test";
import assert from "node:assert/strict";
import {initial} from "../../fixtures/access/data.js";
import {decodeAuthzGrant, encodeAuthzGrant, decodeAuthzGrantTemplate, encodeAuthzGrantTemplate} from "../capi/model.js";
import {readGrant, readTemplate, writeGrant, writeTemplate} from "./records.js";
import {exact, inputRef, rule, subjects} from "./model.js";

test("the editor round trips all grant scopes and template bindings through the Go browser codec", () => {
    const templates = [...initial.templates, {id: 6, name: "runner", inputs: [{id: 3, field: "accounts", name: "identities"}],
        rules: [rule("serviceAccount", ["RunAs"], {accounts: inputRef(3)}),
            rule("deployment", ["Write"], {deployments: exact(2)}),
            rule("secret", ["Delete", "Write"], {spaces: exact(1, 2), effect: "deny", delegated: true})]}];
    for (const t of templates) {
        const decoded = readTemplate(decodeAuthzGrantTemplate(encodeAuthzGrantTemplate(writeTemplate(t))));
        assert.deepEqual(decoded.rules, t.rules);
        assert.deepEqual(decoded.inputs, t.inputs);
    }
    const grants = [...initial.grants, {id: 9, subject: subjects("accounts", 2), template: 6, bindings: {3: [1]}},
        {id: 10, subject: subjects("everyone"), rules: [rule("serviceAccount", ["View"], {accounts: exact(1)}),
            rule("deployment", ["View"], {deployments: exact(2)}), rule("secret", ["Write", "Delete"], {spaces: exact(1)})]}];
    for (const g of grants) {
        const decoded = readGrant(decodeAuthzGrant(encodeAuthzGrant(writeGrant(g, templates))));
        assert.deepEqual(decoded.subject, g.subject);
        assert.deepEqual(decoded.rules, g.rules);
        assert.deepEqual(decoded.bindings, g.bindings);
        assert.equal(decoded.template, g.template);
    }
    assert.deepEqual(writeGrant(grants.at(-1), templates).grant.value.rules.rules[2].kind.value.secret.permissions, [4, 6]);
});
