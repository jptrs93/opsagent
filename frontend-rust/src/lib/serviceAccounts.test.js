import test from "node:test";
import assert from "node:assert/strict";
import {allUsersExcludingSelector, exactServiceAccountsSelector, exactUsersSelector} from "./authz.js";
import {deploymentsRunningAs, grantsOfAccount, nameProblem, runsAs} from "./serviceAccounts.js";

const row = (id, name, serviceAccount) => ({config: {deployment: {id, name, spec: {serviceAccount}}}});

test("a deployment runs as the account its spec names", () => {
    const rows = [row(1, "web", 4), row(2, "api", undefined), row(3, "batch", 4), row(4, "", 5)];
    assert.deepEqual(rows.map(runsAs), [4, 0, 4, 5]);
    assert.deepEqual(deploymentsRunningAs(rows, 4), ["batch", "web"]);
    assert.deepEqual(deploymentsRunningAs(rows, 5), ["deployment 4"]);
    assert.deepEqual(deploymentsRunningAs(rows, 9), []);
    assert.deepEqual(deploymentsRunningAs(undefined, 4), []);
});

test("the grants of an account are the ones that select it, disabled or not", () => {
    const grants = [
        {id: 1, users: exactServiceAccountsSelector([4, 5])},
        {id: 2, users: exactUsersSelector([4])},
        {id: 3, users: exactServiceAccountsSelector([4]), disabled: true},
        {id: 4, users: allUsersExcludingSelector()},
    ];
    assert.deepEqual(grantsOfAccount(grants, 4).map((g) => g.id), [1, 3]);
    assert.deepEqual(grantsOfAccount(grants, 5).map((g) => g.id), [1]);
    assert.deepEqual(grantsOfAccount(grants, 6), []);
});

test("a name is not empty, has no space at either end and is not taken", () => {
    const accounts = [{id: 1, name: "deployer"}, {id: 2, name: "reader"}];
    assert.equal(nameProblem("", accounts), "Give the account a name.");
    assert.equal(nameProblem(" ci", accounts), "A name has no space at either end.");
    assert.equal(nameProblem("deployer", accounts), "Another service account has this name.");
    assert.equal(nameProblem("deployer", accounts, 1), "", "an account keeps its own name");
    assert.equal(nameProblem("ci runner", accounts), "");
});
