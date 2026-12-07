import test from 'node:test';
import assert from 'node:assert/strict';
import {dialAddress, nodeInviteEntity, nodeInviteLink, nodeInviteRequest, nodeInviteSecret, nodeInviteToken, secondaryInstallCommand} from './nodeInvites.js';

const fingerprint = 'sha256:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff';

test('the link of a node invite holds the token and the fingerprint of the cluster CA', () => {
    assert.equal(nodeInviteLink('https://deploy.example.com', 'n_3.abc', fingerprint), `https://deploy.example.com/node-invite/n_3.abc?ca=${fingerprint}`);
    assert.equal(nodeInviteLink('https://deploy.example.com/', 'n_3.abc', fingerprint), `https://deploy.example.com/node-invite/n_3.abc?ca=${fingerprint}`);
    assert.equal(nodeInviteLink('http://10.0.0.1:8080', 'n_3.abc', fingerprint), `http://10.0.0.1:8080/node-invite/n_3.abc?ca=${fingerprint}`);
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
    assert.match(command, /install_secondary\.sh \| bash -s -- \\\n/);
    assert.ok(command.includes('--cluster-addr "deploy.example.com:9443"'));
    assert.ok(command.includes(`--invite "${link}"`));
    assert.ok(command.endsWith('--version "v0.0.700"'));
    assert.ok(!command.includes('enrollment'));
    for (const missing of ['clusterAddr', 'link', 'version']) {
        assert.equal(secondaryInstallCommand({clusterAddr: 'a:1', link, version: 'v1', [missing]: ''}), '');
    }
});

test('the create form states a limit and an expiry only when they are filled', () => {
    assert.deepEqual(nodeInviteRequest({label: '  rack 4 ', maxUses: '', days: ''}), {label: 'rack 4'});
    assert.deepEqual(nodeInviteRequest({label: '', maxUses: ' 3 ', days: '30'}), {label: '', maxUses: 3, expiresInDays: 30});
    assert.deepEqual(nodeInviteRequest({}), {label: ''});
    for (const maxUses of ['0', '-1', '1.5', 'many']) assert.throws(() => nodeInviteRequest({maxUses}), /number of nodes/);
    for (const days of ['0', '366', '2.5', 'soon']) assert.throws(() => nodeInviteRequest({days}), /expires in 1 to 365 days/);
});

test('the browser makes the secret of a token and the invite states its hash', () => {
    const secret = nodeInviteSecret();
    assert.match(secret, /^[A-Za-z0-9_-]{43}$/);
    assert.notEqual(secret, nodeInviteSecret());
    assert.equal(nodeInviteToken(7, secret), `n_7.${secret}`);

    const hash = new Uint8Array(32).fill(9);
    const at = Date.UTC(2026, 11, 6, 10, 0, 0, 250);
    assert.deepEqual(nodeInviteEntity({label: 'rack 4', maxUses: 3, expiresInDays: 2}, hash, at),
        {id: 0, label: 'rack 4', tokenHash: hash, maxUses: 3, uses: 0, expiresAt: new Date(Date.UTC(2026, 11, 8, 10, 0, 0)), revokedAt: undefined});
    assert.deepEqual(nodeInviteEntity({label: ''}, hash, at),
        {id: 0, label: '', tokenHash: hash, maxUses: undefined, uses: 0, expiresAt: undefined, revokedAt: undefined});
});
