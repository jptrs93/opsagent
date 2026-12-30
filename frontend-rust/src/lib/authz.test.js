import {test} from "node:test";
import assert from "node:assert/strict";
import {checkAccountGrant, permittedRules, termsFor} from "../access/scoped.js";
import {
    describeGrantUsers, grantTemplateKey, templateKey, grantExcludedUserIds, grantForAllUsers,
    grantRevokeBlock, grantSelectsUser, grantsHeldBy, grantUserIds, groupGrantsByUser, isClusterAdminGrant,
} from "./authz.js";

const exactUsersSelector = users => ({value: {exactUsers: {users}}});
const allUsersExcludingSelector = (excluding = []) => ({value: {allUsers: {excluding}}});
const adminGrant = (id, ...users) => ({id, subjects: exactUsersSelector(users), terms: termsFor(0, 1)});

test("a space template with the same ID as cluster_admin grants no cluster authority", () => {
    const cluster = adminGrant(1, 7);
    const space = {id: 1, spaceId: 3, subjects: cluster.subjects, terms: termsFor(3, 1)};
    assert.equal(isClusterAdminGrant(cluster), true);
    assert.equal(isClusterAdminGrant(space), false);
    assert.equal(grantTemplateKey(cluster), templateKey({scope: "cluster", id: 1}));
    assert.equal(grantTemplateKey(space), templateKey({scope: "space", id: 1}));
    assert.notEqual(grantTemplateKey(cluster), grantTemplateKey(space));
    assert.equal(grantTemplateKey({terms: {grant: {value: {spaceRules: {rules: []}}}}}), undefined);
});

test("grantRevokeBlock protects your own and the last cluster_admin", () => {
    const grants = [adminGrant(1, 7), adminGrant(2, 8)];
    const opts = {grants, selfUserId: 7};
    assert.match(grantRevokeBlock(grants[0], opts), /your own/);
    assert.match(grantRevokeBlock(grants[0], {...opts, userId: 7}), /your own/);
    assert.equal(grantRevokeBlock(grants[1], opts), null);
    assert.match(grantRevokeBlock(grants[1], {...opts, grants: [grants[1]]}), /last cluster_admin/);
    // Other grant templates are never blocked, even as the only grant a user holds.
    const other = {id: 3, subjects: exactUsersSelector([8]), terms: termsFor(0, 2)};
    assert.equal(grantRevokeBlock(other, {grants: [other], selfUserId: 8}), null);
});

test("grantRevokeBlock reads a grant that lists several users by the user it is taken from", () => {
    const shared = adminGrant(1, 7, 8, 9);
    const opts = {grants: [shared], selfUserId: 7};
    assert.equal(grantRevokeBlock(shared, {...opts, userId: 8}), null);
    assert.match(grantRevokeBlock(shared, {...opts, userId: 7}), /your own/);
    assert.match(grantRevokeBlock(shared, opts), /your own/);
    assert.match(grantRevokeBlock(shared, {...opts, selfUserId: 4}), /last cluster_admin/);
    // A disabled admin grant gives nothing, so it protects nothing and is not protected.
    const disabled = {...adminGrant(2, 8), disabled: true};
    assert.equal(grantRevokeBlock(disabled, {...opts, grants: [shared, disabled]}), null);
    const single = adminGrant(3, 8);
    assert.match(grantRevokeBlock(single, {grants: [single, disabled], selfUserId: 4, userId: 8}), /last cluster_admin/);
});

test("a grant selects the users it lists, or all but the ones it lists", () => {
    const exact = {id: 1, subjects: exactUsersSelector([7, 8])};
    const all = {id: 2, subjects: allUsersExcludingSelector([8])};
    const everyone = {id: 3, subjects: allUsersExcludingSelector()};
    assert.equal(grantForAllUsers(exact), false);
    assert.equal(grantForAllUsers(everyone), true);
    assert.deepEqual([7, 8, 9].map((id) => grantSelectsUser(exact, id)), [true, true, false]);
    assert.deepEqual([7, 8, 9].map((id) => grantSelectsUser(all, id)), [true, false, true]);
    assert.equal(grantSelectsUser(everyone, 0), false);
    assert.deepEqual(grantUserIds(exact), [7, 8]);
    assert.deepEqual(grantExcludedUserIds(all), [8]);
    const names = (id) => ({7: "ana", 8: "ben"}[id] || `user ${id}`);
    assert.equal(describeGrantUsers(exact, names), "ana, ben");
    assert.equal(describeGrantUsers(all, names), "all users except ben");
    assert.equal(describeGrantUsers(everyone, names), "all users");
    assert.deepEqual(grantsHeldBy([exact, all, {...everyone, disabled: true}], 7).map((g) => g.id), [1, 2]);
    assert.deepEqual(grantsHeldBy([exact, all, everyone], 8).map((g) => g.id), [1, 3]);
});

test("groupGrantsByUser indexes the grants that list users by each user", () => {
    const grants = [
        {id: 1, subjects: exactUsersSelector([7])},
        {id: 2, subjects: exactUsersSelector([8, 7])},
        {id: 3, subjects: allUsersExcludingSelector()},
    ];
    const byUser = groupGrantsByUser(grants);
    assert.deepEqual([...byUser.keys()], [7, 8]);
    assert.deepEqual(byUser.get(7).map((g) => g.id), [1, 2]);
    assert.deepEqual(byUser.get(8).map((g) => g.id), [2]);
    assert.equal(groupGrantsByUser(null).size, 0);
});

test("service account grants distinguish subject kind and target scope", () => {
    const space = {subjects: {value: {exactServiceAccounts: {serviceAccounts: [7]}}}};
    const cluster = {subjects: {value: {exactClusterServiceAccounts: {serviceAccounts: [7]}}}};
    assert.equal(describeGrantUsers(space), "service account 7");
    assert.equal(describeGrantUsers(cluster), "cluster service account 7");
    assert.deepEqual(grantsHeldBy([space, cluster], 7), []);
    const rule = family => ({effect: {value: {allow: {}}}, kind: {value: {[family]: {permissions: [3], targets: {values: [7]}}}}});
    const run = rule("clusterServiceAccount");
    const terms = termsFor(0, 0, [run]);
    assert.deepEqual(permittedRules({terms}, []), [run]);
    assert.doesNotThrow(() => checkAccountGrant({...cluster, terms}, []));
    assert.throws(() => checkAccountGrant({...space, terms}, []), /space grant/);
    assert.throws(() => termsFor(1, 0, [run]), /different scope/);
    assert.throws(() => termsFor(0, 0, [rule("serviceAccount")]), /different scope/);
    const local = termsFor(1, 0, [rule("serviceAccount")]);
    for (const subject of [space, cluster])
        assert.doesNotThrow(() => checkAccountGrant({...subject, terms: local, spaceId: 1}, []));
});

test("access management and recovery are user-only for direct and template grants", () => {
    const subjects = {value: {exactClusterServiceAccounts: {serviceAccounts: [7]}}};
    for (const [family, permission, spaceId] of [["clusterAccess", 2, 0], ["spaceAdministration", 1, 0], ["spaceAccess", 2, 1]]) {
        const rule = {effect: {value: {allow: {}}}, kind: {value: {[family]: {permissions: [permission]}}}};
        const templates = [{id: 1, scope: spaceId ? "space" : "cluster", spec: {rules: [rule]}}];
        for (const terms of [termsFor(spaceId, 0, [rule]), termsFor(spaceId, 1)]) {
            assert.throws(() => checkAccountGrant({subjects, terms, spaceId}, templates), /Only users/);
            assert.doesNotThrow(() => checkAccountGrant({subjects: exactUsersSelector([7]), terms, spaceId}, templates));
        }
    }
});
