import test from 'node:test';
import assert from 'node:assert/strict';
import {laws} from './lawTable.js';
import {ACCESS, BUSY, GROUP, LAWS, RULE_UNCHANGED, STALE, WriteRefused, breaksLaw, lawName, pathText, refusalOf, refusedBy} from './writeRefusal.js';

const identityOf = (name) => {
    const [key] = Object.entries(laws).find(([, v]) => v[1] === name);
    const [module, level, owner, ownerN, kind, n] = key.split('.').map(Number);
    return {module, level, owner, ownerN, kind, n};
};

test('a law is named as the data model names it', () => {
    const [name, identity] = lawName(identityOf('Deployment.volume_held_once'));
    assert.equal(name, 'Deployment.volume_held_once');
    assert.match(identity, /^core\.entity\.Deployment@R1\.\d+$/);
    assert.equal(lawName({module: 9, level: 1, owner: 1, ownerN: 1, kind: 1, n: 1})[0], 'law 9.1.1.1.1.1');
});

test('a law the data model implies is named by its identity', () => {
    const [key, [identity]] = Object.entries(laws).find(([, v]) => v[1] === '' && v[0].endsWith('.key'));
    const [module, level, owner, ownerN, kind, n] = key.split('.').map(Number);
    assert.deepEqual(lawName({module, level, owner, ownerN, kind, n}), [identity, identity]);
});

test('a path is written by its tags', () => {
    const path = {steps: [{kind: 1, n: 5}, {kind: 4, n: 2}, {kind: 1, n: 3}, {kind: 2, n: 0}, {kind: 3, n: 0, key: new TextEncoder().encode('PORT')}]};
    assert.equal(pathText(path), '5|2.3[0]{PORT}');
});

test('each class of refusal is read', () => {
    const group = new WriteRefused({rejection: {value: {group: {group: 1, rule: RULE_UNCHANGED, mutations: [0], entities: []}}}});
    assert.equal(group.refusal.class, GROUP);
    assert.equal(refusedBy(group, RULE_UNCHANGED), true);
    assert.equal(refusedBy(new Error('x'), RULE_UNCHANGED), false);
    assert.equal(refusalOf({rejection: {value: {access: {items: [{mutation: 0, paths: [], verb: 2, kind: 1}]}}}}).class, ACCESS);
    assert.equal(refusalOf({rejection: {value: {stale: {mutations: [1]}}}}).class, STALE);
    assert.equal(refusalOf({rejection: {value: {busy: {}}}}).class, BUSY);

    const law = identityOf('Deployment.volume_held_once');
    const broken = new WriteRefused({rejection: {value: {laws: {truncated: true, mutations: [{violations: []}, {violations: [{law, paths: [{steps: [{kind: 1, n: 7}]}]}]}]}}}});
    assert.equal(broken.refusal.class, LAWS);
    assert.equal(broken.refusal.violations[0].mutation, 1);
    assert.equal(broken.message, 'The write breaks a rule: Deployment.volume_held_once (at 7).');
    assert.equal(breaksLaw(broken, 'Deployment.volume_held_once'), true);
    assert.equal(breaksLaw(broken, 'Space.space_name'), false);
});
