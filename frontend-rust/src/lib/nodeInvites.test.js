import test from 'node:test';
import assert from 'node:assert/strict';
import {dialAddress, nodeInviteEntity, nodeInviteLink, nodeInviteRequest, secondaryInstallCommand} from './nodeInvites.js';

const genesis = 'f'.repeat(64);

test('the registered node copy and seed stay in the URL fragment', () => {
    const token = Buffer.alloc(80, 1).toString('base64url');
    const link = new URL(nodeInviteLink('https://10.0.0.1:8040/', token));
    assert.equal(link.pathname, '/node-invite/');
    assert.equal(link.search, '');
    assert.equal(link.hash, '#' + token);
    assert.equal(new URL('/releases', link).href, 'https://10.0.0.1:8040/releases');
});

test('a listen address with no host is dialled at the host of the browser', () => {
    assert.equal(dialAddress(':9443', 'deploy.example.com'), 'deploy.example.com:9443');
    assert.equal(dialAddress('0.0.0.0:9443', 'deploy.example.com'), 'deploy.example.com:9443');
    assert.equal(dialAddress('[::]:9443', '2001:db8::1'), '[2001:db8::1]:9443');
    assert.equal(dialAddress(' 10.0.0.11:9443 ', 'deploy.example.com'), '10.0.0.11:9443');
    assert.equal(dialAddress('', 'deploy.example.com'), '');
    assert.equal(dialAddress(':9443', ''), '');
});

test('the install command states the cluster address, the invite and the version', () => {
    const link = nodeInviteLink('https://deploy.example.com', 'private');
    const command = secondaryInstallCommand({clusterAddr: 'deploy.example.com:9443', link, genesis, version: 'v0.0.700'});
    assert.ok(command.includes('/download/opendeploy-node-$(uname -m)'));
    assert.ok(command.includes('sudo "$node" install worker'));
    assert.ok(command.includes('--cluster-addr "deploy.example.com:9443"'));
    assert.ok(command.includes(`--invite "${link}"`));
    assert.ok(command.includes(`--trusted-genesis "${genesis}"`));
    assert.doesNotMatch(command, /--verify-history/);
    assert.match(secondaryInstallCommand({clusterAddr: 'a:1', link, genesis, verifyHistory: true}), /--verify-history/);
    assert.ok(command.endsWith('--version "v0.0.700"'));
    assert.ok(!command.includes('enrollment'));
    assert.match(command, /--underlay-address/);
    assert.doesNotMatch(secondaryInstallCommand({clusterAddr: 'a:1', link, genesis}), /--version/);
    for (const missing of ['clusterAddr', 'link', 'genesis']) {
        assert.equal(secondaryInstallCommand({clusterAddr: 'a:1', link, genesis, version: 'v1', [missing]: ''}), '');
    }
});

test('the create form always states a limit of 1 to 1000, and an expiry only when it is filled', () => {
    assert.deepEqual(nodeInviteRequest({label: '  rack 4 ', maxUses: '1000', days: ''}), {label: 'rack 4', maxUses: 1000});
    assert.deepEqual(nodeInviteRequest({label: '', maxUses: ' 3 ', days: '30'}), {label: '', maxUses: 3, expiresInDays: 30});
    for (const maxUses of ['', '0', '-1', '1.5', '1001', 'many', undefined]) assert.throws(() => nodeInviteRequest({maxUses}), /number of nodes is a whole number from 1 to 1000/);
    for (const days of ['0', '366', '2.5', 'soon']) assert.throws(() => nodeInviteRequest({maxUses: '1', days}), /expires in 1 to 365 days/);
});

test('the parent invite holds the use budget and no bearer credential', () => {
    const at = Date.UTC(2026, 11, 6, 10, 0, 0, 250);
    const invite = nodeInviteEntity({label: 'rack 4', maxUses: 3, expiresInDays: 2}, at);
    assert.deepEqual(invite,
        {id: 0, label: 'rack 4', maxUses: 3, uses: 0, expiresAt: new Date(Date.UTC(2026, 11, 8, 10, 0, 0)), status: 1});
    assert.deepEqual(nodeInviteEntity({label: '', maxUses: 1}, at),
        {id: 0, label: '', maxUses: 1, uses: 0, expiresAt: undefined, status: 1});
});
