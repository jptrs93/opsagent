import test from "node:test";
import assert from "node:assert/strict";
import {accountKey, deploymentsRunningAs, grantsOfAccount, nameProblem, referenceKey, serviceAccountRef} from "./serviceAccounts.js";

const space = {id: 4, spaceId: 1, name: "deployer"};
const cluster = {id: 4, name: "deployer"};
const row = (id, name, serviceAccount) => ({config: {deployment: {id, name, spec: {serviceAccount}}}});

test("deployment references preserve account kind even when IDs and names coincide", () => {
    const local = {account: {value: {spaceServiceAccountId: 4}}};
    const global = {account: {value: {clusterServiceAccountId: 4}}};
    const rows = [row(1, "web", local), row(2, "api", undefined), row(3, "batch", local), row(4, "", global)];
    assert.deepEqual(serviceAccountRef(accountKey(space)), local);
    assert.deepEqual(serviceAccountRef(accountKey(cluster)), global);
    assert.equal(referenceKey(local), accountKey(space));
    assert.equal(referenceKey(global), accountKey(cluster));
    assert.equal(referenceKey(undefined), "");
    assert.deepEqual(deploymentsRunningAs(rows, space), ["batch", "web"]);
    assert.deepEqual(deploymentsRunningAs(rows, cluster), ["deployment 4"]);
    assert.deepEqual(deploymentsRunningAs(undefined, space), []);
    rows[0].instances = [row(1, "web", local), row(1, "web", global)];
    assert.deepEqual(deploymentsRunningAs(rows, cluster), ["deployment 4", "web"]);
    assert.deepEqual(deploymentsRunningAs(rows, space), ["batch", "web"]);
});

test("only a cluster account can be selected by both space and cluster grants", () => {
    const grants = [
        {id: 1, spaceId: 1, subjects: {value: {exactServiceAccounts: {serviceAccounts: [4,5]}}}},
        {id: 2, subjects: {value: {exactUsers: {users: [4]}}}},
        {id: 3, spaceId: 1, subjects: {value: {exactServiceAccounts: {serviceAccounts: [4]}}}, disabled: true},
        {id: 4, subjects: {value: {allUsers: {excluding: []}}}},
        {id: 5, spaceId: 2, subjects: {value: {exactClusterServiceAccounts: {serviceAccounts: [4]}}}},
        {id: 6, subjects: {value: {exactClusterServiceAccounts: {serviceAccounts: [4]}}}},
    ];
    assert.deepEqual(grantsOfAccount(grants, space).map((g) => g.id), [1, 3]);
    assert.deepEqual(grantsOfAccount(grants, cluster).map((g) => g.id), [5, 6]);
    assert.deepEqual(grantsOfAccount(grants, {id: 6}), []);
});

test("service account names are checked only within their owning scope", () => {
    const accounts = [space, cluster];
    assert.equal(nameProblem("", accounts), "Give the account a name.");
    assert.equal(nameProblem(" ci", accounts), "A name has no space at either end.");
    assert.equal(nameProblem("deployer", accounts), "Another service account has this name.");
    assert.equal(nameProblem("deployer", accounts, 4), "", "an account keeps its own name");
    assert.equal(nameProblem("ci runner", accounts), "");
    assert.equal(nameProblem("deployer", [space]), "");
    assert.equal(nameProblem("deployer", [cluster], 0, 1), "");
    assert.equal(nameProblem("deployer", accounts, 0, 2), "");
    assert.ok(nameProblem("deployer", accounts, 0, 1));
});
