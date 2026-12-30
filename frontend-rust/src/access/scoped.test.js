import assert from 'node:assert/strict';
import test from 'node:test';
import {families, local, mayRotate, permittedRules, suggestion, termsFor} from './scoped.js';

const allow = {allow: {delegationAllowed: false}};
const deny = {deny: {delegatedOnly: false}};
const rule = (family, effect = allow, targets) => ({
    effect: {value: effect},
    kind: {value: {[family]: {permissions: [1], targets}}},
});
const subjects = {value: {exactUsers: {users: [7]}}};
const cluster = {subjects, terms: termsFor(0, 1)};
const space = {subjects, spaceId: 4, terms: termsFor(4, 1)};

test('a template ID is resolved within its series and permitted space', () => {
    const admin = {id: 1, scope: 'cluster', spec: {rules: [rule('clusterAccess')]}};
    const shared = {id: 1, scope: 'space', spec: {rules: [rule('spaceAccess')]}};
    const templates = [admin, shared];
    assert.deepEqual(permittedRules(cluster, templates), admin.spec.rules);
    assert.deepEqual(permittedRules(space, templates), shared.spec.rules);
    assert.deepEqual(permittedRules(space, [admin, {...shared, spaceId: 2}]), []);
    assert.deepEqual(permittedRules(space, [{...shared, spaceId: 4}]), shared.spec.rules);
    assert.deepEqual(permittedRules(cluster, [shared]), []);
});

test('each permission family can only be granted at its own scope', () => {
    for (const name of Object.keys(families)) {
        const scope = local.has(name) ? 4 : 0;
        const rules = [rule(name)];
        assert.deepEqual(permittedRules({terms: termsFor(scope, 0, rules)}, []), rules);
        assert.throws(() => termsFor(scope ? 0 : 4, 0, rules), /different scope/);
    }
    assert.throws(() => termsFor(0, 0, [rule('clusterAccess', deny)]), /only allow/);
    assert.throws(() => termsFor(4, 0, [rule('spaceAccess', deny)]), /only allow/);
    assert.throws(() => termsFor(4, 0, []), /at least one rule/);
});

for (const [family, binding] of [['deployment', 'deployments'], ['serviceAccount', 'serviceAccounts'], ['source', 'sources']]) {
    test(family + ' bindings narrow the template without changing other grants', () => {
        const rules = [rule(family, allow, {values: [1, 2]}), rule(family, deny), rule('secret')];
        const templates = [{scope: 'space', id: 1, spec: {rules}}];
        const bind = values => permittedRules({...space, terms: termsFor(4, 1, [], {[binding]: {values}})}, templates);
        assert.deepEqual(bind([2, 3]), [rule(family, allow, {values: [2]}), rule(family, deny, {values: [2, 3]}), rule('secret')]);
        assert.deepEqual(bind([3])[0].kind.value[family].targets.values, []);
        assert.deepEqual(permittedRules(space, templates), rules);
    });
}

test('custody rotation uses the current user, exact scope and direct denials', () => {
    const grant = (family, owner, effect) => ({subjects, spaceId: owner, terms: termsFor(owner, 0, [rule(family, effect)])});
    const grants = [grant('clusterCustody', 0), grant('custody', 4)];
    const can = (user, id) => mayRotate(grants, [], user, id);
    assert.equal(can(7, 4), true);
    assert.equal(can(7, 5), false);
    assert.equal(can(8, 4), false);
    grants.push(grant('custody', 4, {deny: {delegatedOnly: true}}));
    assert.equal(can(7, 4), true);
    grants.push(grant('custody', 4, deny));
    assert.equal(can(7, 4), false);
    assert.equal(can(7), true);
    grants.at(-1).disabled = true;
    assert.equal(can(7, 4), true);
    grants.push({...grants[1], subjects: {value: {allUsers: {excluding: [7]}}}});
    assert.equal(can(8, 4), true);
    assert.equal(can(undefined, 4), false);
});

test('invitation suggestions preserve the selected scope and bindings', () => {
    assert.deepEqual(suggestion(0, cluster.terms).suggestion.value, {clusterGrantTerms: cluster.terms});
    assert.deepEqual(suggestion(4, space.terms).suggestion.value, {suggestedSpaceGrant: {spaceId: 4, terms: space.terms}});
});
