import {test} from "node:test";
import assert from "node:assert/strict";
import {
    allUsersExcludingSelector, describeGrantUsers, exactUsersSelector, grantExcludedUserIds, grantForAllUsers,
    grantRevokeBlock, grantSelectsUser, grantsHeldBy, grantUserIds, groupGrantsByUser, isClusterAdminGrant, templateGrantSource,
} from "./authz.js";

const spaceAdminTemplate = {id: 2, name: "space_admin", builtin: true};
const clusterAdminTemplate = {id: 1, name: "cluster_admin", builtin: true, spec: {rules: []}};
const TEMPLATES = new Map([[1, clusterAdminTemplate], [2, spaceAdminTemplate]]);
const adminGrant = (id, ...userIds) => ({id, users: exactUsersSelector(userIds), grant: templateGrantSource(1, [])});

test("isClusterAdminGrant identifies the builtin grant template, id-only when unresolved", () => {
    assert.equal(isClusterAdminGrant(adminGrant(1, 7), TEMPLATES), true);
    assert.equal(isClusterAdminGrant({id: 2, users: exactUsersSelector([7]), grant: templateGrantSource(2, [])}, TEMPLATES), false);
    assert.equal(isClusterAdminGrant({id: 3, users: exactUsersSelector([7]), grant: {value: {rules: {rules: []}}}}, TEMPLATES), false);
    assert.equal(isClusterAdminGrant(adminGrant(4, 7), new Map()), true);
    // A non-builtin grant template that merely borrows the name is not the real thing.
    const impostor = new Map([[5, {id: 5, name: "cluster_admin", builtin: false}]]);
    assert.equal(isClusterAdminGrant({id: 6, users: exactUsersSelector([7]), grant: templateGrantSource(5, [])}, impostor), false);
});

test("grantRevokeBlock protects your own and the last cluster_admin", () => {
    const grants = [adminGrant(1, 7), adminGrant(2, 8)];
    const opts = {grants, templatesById: TEMPLATES, selfUserId: 7};
    assert.match(grantRevokeBlock(grants[0], opts), /your own/);
    assert.match(grantRevokeBlock(grants[0], {...opts, userId: 7}), /your own/);
    assert.equal(grantRevokeBlock(grants[1], opts), null);
    assert.match(grantRevokeBlock(grants[1], {...opts, grants: [grants[1]]}), /last cluster_admin/);
    // Other grant templates are never blocked, even as the only grant a user holds.
    const other = {id: 3, users: exactUsersSelector([8]), grant: templateGrantSource(2, [])};
    assert.equal(grantRevokeBlock(other, {grants: [other], templatesById: TEMPLATES, selfUserId: 8}), null);
});

test("grantRevokeBlock reads a grant that lists several users by the user it is taken from", () => {
    const shared = adminGrant(1, 7, 8, 9);
    const opts = {grants: [shared], templatesById: TEMPLATES, selfUserId: 7};
    assert.equal(grantRevokeBlock(shared, {...opts, userId: 8}), null);
    assert.match(grantRevokeBlock(shared, {...opts, userId: 7}), /your own/);
    assert.match(grantRevokeBlock(shared, opts), /your own/);
    assert.match(grantRevokeBlock(shared, {...opts, selfUserId: 4}), /last cluster_admin/);
    // A disabled admin grant gives nothing, so it protects nothing and is not protected.
    const disabled = {...adminGrant(2, 8), disabled: true};
    assert.equal(grantRevokeBlock(disabled, {...opts, grants: [shared, disabled]}), null);
    const single = adminGrant(3, 8);
    assert.match(grantRevokeBlock(single, {grants: [single, disabled], templatesById: TEMPLATES, selfUserId: 4, userId: 8}), /last cluster_admin/);
});

test("a grant selects the users it lists, or all but the ones it lists", () => {
    const exact = {id: 1, users: exactUsersSelector([7, 8])};
    const all = {id: 2, users: allUsersExcludingSelector([8])};
    const everyone = {id: 3, users: allUsersExcludingSelector()};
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
        {id: 1, users: exactUsersSelector([7])},
        {id: 2, users: exactUsersSelector([8, 7])},
        {id: 3, users: allUsersExcludingSelector()},
    ];
    const byUser = groupGrantsByUser(grants);
    assert.deepEqual([...byUser.keys()], [7, 8]);
    assert.deepEqual(byUser.get(7).map((g) => g.id), [1, 2]);
    assert.deepEqual(byUser.get(8).map((g) => g.id), [2]);
    assert.equal(groupGrantsByUser(null).size, 0);
});
