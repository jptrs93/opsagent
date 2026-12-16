import test from 'node:test';
import assert from 'node:assert/strict';
import {dialAddress, nodeInviteEntity, nodeInviteLink, nodeInviteRequest, nodeInviteToken, secondaryInstallCommand} from './nodeInvites.js';

const fingerprint = 'sha256:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff';

test('the link of a node invite holds the token and the fingerprint of the cluster CA', () => {
    assert.equal(nodeInviteLink('https://deploy.example.com', 'n_3.abc', fingerprint), `https://deploy.example.com/node-invite/n_3.abc?ca=${fingerprint}`);
    assert.equal(nodeInviteLink('https://deploy.example.com/', 'n_3.abc', fingerprint), `https://deploy.example.com/node-invite/n_3.abc?ca=${fingerprint}`);
    assert.equal(nodeInviteLink('http://10.0.0.1:8080', 'n_3.abc', fingerprint), `http://10.0.0.1:8080/node-invite/n_3.abc?ca=${fingerprint}`);
});

test('signed node links put the seed and deferred write only in the fragment', () => {
    const genesis = 'f'.repeat(64);
    const link = new URL(nodeInviteLink('https://deploy.example.com', `signed.private.${genesis}`, fingerprint));
    assert.equal(link.pathname, '/node-invite/signed');
    assert.equal(link.searchParams.get('ca'), fingerprint);
    assert.equal(link.searchParams.get('genesis'), genesis);
    assert.equal(link.hash, '#private');
    assert.equal(new URL('/releases', link).href, 'https://deploy.example.com/releases');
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
    const link = nodeInviteLink('https://deploy.example.com', 'n_3.abc', fingerprint);
    const command = secondaryInstallCommand({clusterAddr: 'deploy.example.com:9443', link, version: 'v0.0.700'});
    assert.ok(command.includes('/download/opendeploy-node-$(uname -m)'));
    assert.ok(command.includes('sudo "$node" install worker'));
    assert.ok(command.includes('--cluster-addr "deploy.example.com:9443"'));
    assert.ok(command.includes(`--invite "${link}"`));
    assert.ok(command.endsWith('--version "v0.0.700"'));
    assert.ok(!command.includes('enrollment'));
    assert.match(command, /--underlay-address/);
    assert.doesNotMatch(secondaryInstallCommand({clusterAddr: 'a:1', link}), /--version/);
    for (const missing of ['clusterAddr', 'link']) {
        assert.equal(secondaryInstallCommand({clusterAddr: 'a:1', link, version: 'v1', [missing]: ''}), '');
    }
});

test('the create form always states a limit of 1 to 1000, and an expiry only when it is filled', () => {
    assert.deepEqual(nodeInviteRequest({label: '  rack 4 ', maxUses: '1000', days: ''}), {label: 'rack 4', maxUses: 1000});
    assert.deepEqual(nodeInviteRequest({label: '', maxUses: ' 3 ', days: '30'}), {label: '', maxUses: 3, expiresInDays: 30});
    for (const maxUses of ['', '0', '-1', '1.5', '1001', 'many', undefined]) assert.throws(() => nodeInviteRequest({maxUses}), /number of nodes is a whole number from 1 to 1000/);
    for (const days of ['0', '366', '2.5', 'soon']) assert.throws(() => nodeInviteRequest({maxUses: '1', days}), /expires in 1 to 365 days/);
});

test('the invite states the key of its link, and the token is read from the invite', () => {
    const key = 'k'.repeat(43);
    const at = Date.UTC(2026, 11, 6, 10, 0, 0, 250);
    const invite = nodeInviteEntity({label: 'rack 4', maxUses: 3, expiresInDays: 2}, key, at);
    assert.deepEqual(invite,
        {id: 0, label: 'rack 4', linkKey: key, maxUses: 3, uses: 0, expiresAt: new Date(Date.UTC(2026, 11, 8, 10, 0, 0)), revokedAt: undefined});
    assert.deepEqual(nodeInviteEntity({label: '', maxUses: 1}, key, at),
        {id: 0, label: '', linkKey: key, maxUses: 1, uses: 0, expiresAt: undefined, revokedAt: undefined});
    assert.equal(nodeInviteToken({...invite, id: 7}), `n_7.${key}`);
    assert.equal(nodeInviteToken({id: 7}), '', 'an invite of an earlier release holds no key and has no token');
});
