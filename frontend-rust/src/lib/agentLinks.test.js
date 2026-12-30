import test from 'node:test';
import assert from 'node:assert/strict';
import {
    DEFAULT_AGENT_LINK_DAYS, DEFAULT_AGENT_LINK_REQUESTS, agentLinkEntity, agentLinkInstructionsUrl, agentLinkName, agentLinkPrompt,
    agentLinkRequest, agentLinkStatus, agentLinkUses, sessionLinkName,
} from './agentLinks.js';

test('a new link expires in 90 days and takes 1000 requests unless the form says otherwise', () => {
    assert.equal(DEFAULT_AGENT_LINK_DAYS, 90);
    assert.equal(DEFAULT_AGENT_LINK_REQUESTS, 1000);
    assert.deepEqual(agentLinkRequest({label: '', maxUses: String(DEFAULT_AGENT_LINK_REQUESTS), days: String(DEFAULT_AGENT_LINK_DAYS)}),
        {label: '', maxUses: 1000, expiresInDays: 90});
});

const token = 'ai_' + Buffer.alloc(80, 5).toString('base64url');

test('the prompt for an agent holds the link and says what to do with it', () => {
    const url = agentLinkInstructionsUrl('https://deploy.example.com', token);
    const prompt = agentLinkPrompt(url);
    assert.ok(prompt.includes(url));
    assert.match(prompt, /approval code/);
    assert.ok(!prompt.includes('\n'));
});

test('an independent copy puts its cluster, IDs and seed only in the URL fragment', () => {
    const origin = 'https://deploy.example.com';
    const url = new URL(agentLinkInstructionsUrl(origin + '/', token));
    assert.equal(url.pathname, '/agent-instructions.txt');
    assert.equal(url.search, '');
    assert.equal(url.hash, '#invite=' + token);
    const next = 'ai_' + Buffer.alloc(80, 6).toString('base64url');
    assert.notEqual(agentLinkInstructionsUrl(origin, next), url.href);
    assert.equal(agentLinkInstructionsUrl(origin, token), url.href);
});

test('the create form always states a limit of 1 to 1000 and an expiry', () => {
    assert.deepEqual(agentLinkRequest({label: '  laptop ', maxUses: '1000', days: '7'}), {label: 'laptop', maxUses: 1000, expiresInDays: 7});
    assert.deepEqual(agentLinkRequest({label: '', maxUses: ' 3 ', days: 30}), {label: '', maxUses: 3, expiresInDays: 30});
    for (const maxUses of ['', '0', '-1', '1.5', '1001', 'many', undefined]) assert.throws(() => agentLinkRequest({maxUses, days: '7'}), /number of requests is a whole number from 1 to 1000/);
    for (const days of ['', '0', '366', '2.5', 'soon', undefined]) assert.throws(() => agentLinkRequest({maxUses: '1', days}), /expires in 1 to 365 days/);
});

test('an agent invitation holds the shared usage limit and no copy key', () => {
    const at = Date.UTC(2026, 11, 7, 10, 0, 0, 250);
    const link = agentLinkEntity({label: 'laptop', maxUses: 3, expiresInDays: 2}, '4', at);
    assert.deepEqual(link,
        {id: 0, label: 'laptop', maxUses: 3, uses: 0, expiresAt: new Date(Date.UTC(2026, 11, 9, 10, 0, 0)), status: 1, userId: 4});
    assert.equal(agentLinkStatus(link, at).open, true);
});

test('a link is open until it is revoked, expires or is used up, in that order', () => {
    const now = Date.UTC(2026, 11, 7, 12, 0, 0);
    const at = (hours) => new Date(now + hours * 3600e3);
    const link = {id: 1, uses: 1, status: 1, expiresAt: at(24)};
    assert.deepEqual([agentLinkStatus(link, now).label, agentLinkStatus(link, now).open], ['Open', true]);
    assert.equal(agentLinkStatus({...link, maxUses: 2}, now).label, 'Open');
    assert.deepEqual([agentLinkStatus({...link, maxUses: 1}, now).label, agentLinkStatus({...link, maxUses: 1}, now).open], ['Used up', false]);
    assert.equal(agentLinkStatus({...link, maxUses: 1, expiresAt: at(-1)}, now).label, 'Expired');
    assert.equal(agentLinkStatus({...link, expiresAt: new Date(now)}, now).label, 'Expired');
    assert.equal(agentLinkStatus({...link, maxUses: 1, expiresAt: at(-1), status: 2}, now).label, 'Revoked');
    assert.equal(agentLinkUses(link), '1');
    assert.equal(agentLinkUses({...link, maxUses: 5}), '1 of 5');
});

test('a link is named by its label, and a session by the link it came through', () => {
    const links = [{id: 1, label: 'laptop'}, {id: 2, label: ''}];
    assert.equal(agentLinkName(links[0]), 'laptop');
    assert.equal(agentLinkName(links[1]), 'link #2');
    assert.equal(sessionLinkName({invite: 1}, links), 'laptop');
    assert.equal(sessionLinkName({invite: 2}, links), 'link #2');
    assert.equal(sessionLinkName({invite: 9}, links), 'link #9');
    assert.equal(sessionLinkName({}, links), '');
    assert.equal(sessionLinkName({invite: 3}, undefined), 'link #3');
});
