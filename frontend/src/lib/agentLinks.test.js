import test from 'node:test';
import assert from 'node:assert/strict';
import {
    AGENT_LINK_TOKENS_KEY, DEFAULT_AGENT_LINK_DAYS, DEFAULT_AGENT_LINK_REQUESTS, agentLinkEntity, agentLinkInstructionsUrl, agentLinkName, agentLinkPrompt,
    agentLinkRequest, agentLinkSecret, agentLinkStatus, agentLinkToken, agentLinkUses, heldAgentLinkTokens, keepAgentLinkToken, pruneAgentLinkTokens,
    sessionLinkName,
} from './agentLinks.js';

const memoryStorage = (initial = {}) => {
    const data = new Map(Object.entries(initial));
    return {getItem: (key) => data.has(key) ? data.get(key) : null, setItem: (key, value) => { data.set(key, String(value)); }, data};
};

test('a new link expires in 90 days and takes 1000 requests unless the form says otherwise', () => {
    assert.equal(DEFAULT_AGENT_LINK_DAYS, 90);
    assert.equal(DEFAULT_AGENT_LINK_REQUESTS, 1000);
    assert.deepEqual(agentLinkRequest({label: '', maxUses: String(DEFAULT_AGENT_LINK_REQUESTS), days: String(DEFAULT_AGENT_LINK_DAYS)}),
        {label: '', maxUses: 1000, expiresInDays: 90});
});

test('the prompt for an agent holds the link and says what to do with it', () => {
    const url = agentLinkInstructionsUrl('https://deploy.example.com', 'ai_3.abc');
    const prompt = agentLinkPrompt(url);
    assert.ok(prompt.includes(url));
    assert.match(prompt, /approval code/);
    assert.ok(!prompt.includes('\n'));
});

test('a browser keeps the tokens of the links it made, for each user, until a link is closed', () => {
    const now = Date.UTC(2026, 11, 7, 12, 0, 0);
    const at = (hours) => new Date(now + hours * 3600e3);
    const storage = memoryStorage();
    assert.deepEqual(heldAgentLinkTokens(storage, 1), {});
    keepAgentLinkToken(storage, 1, 4, 'ai_4.a');
    keepAgentLinkToken(storage, 1, 5, 'ai_5.b');
    keepAgentLinkToken(storage, 1, 6, 'ai_6.c');
    keepAgentLinkToken(storage, 2, 7, 'ai_7.d');
    assert.deepEqual(heldAgentLinkTokens(storage, 1), {4: 'ai_4.a', 5: 'ai_5.b', 6: 'ai_6.c'});
    assert.deepEqual(heldAgentLinkTokens(storage, '2'), {7: 'ai_7.d'});

    assert.deepEqual(pruneAgentLinkTokens(storage, 1, [], now), {4: 'ai_4.a', 5: 'ai_5.b', 6: 'ai_6.c'}, 'an empty list drops nothing');
    const links = [{id: 4, uses: 0, expiresAt: at(24)}, {id: 5, uses: 0, expiresAt: at(24), revokedAt: at(-1)}, {id: 6, uses: 0, expiresAt: at(-1)}];
    assert.deepEqual(pruneAgentLinkTokens(storage, 1, links, now), {4: 'ai_4.a'});
    assert.deepEqual(heldAgentLinkTokens(storage, 1), {4: 'ai_4.a'});
    assert.deepEqual(heldAgentLinkTokens(storage, 2), {7: 'ai_7.d'});
    assert.deepEqual(pruneAgentLinkTokens(storage, 1, [{id: 4, uses: 1, maxUses: 1, expiresAt: at(24)}], now), {});
    assert.deepEqual(JSON.parse(storage.data.get(AGENT_LINK_TOKENS_KEY)), {2: {7: 'ai_7.d'}});

    assert.deepEqual(heldAgentLinkTokens(memoryStorage({[AGENT_LINK_TOKENS_KEY]: 'not json'}), 1), {});
    assert.deepEqual(heldAgentLinkTokens(undefined, 1), {});
    keepAgentLinkToken(undefined, 1, 4, 'ai_4.a');
});

test('the line for an agent is the instructions URL with the token of the link', () => {
    assert.equal(agentLinkInstructionsUrl('https://deploy.example.com', 'ai_3.abc'), 'https://deploy.example.com/v1/agent-sessions/instructions?invite=ai_3.abc');
    assert.equal(agentLinkInstructionsUrl('https://deploy.example.com/', 'ai_3.abc'), 'https://deploy.example.com/v1/agent-sessions/instructions?invite=ai_3.abc');
    assert.equal(agentLinkInstructionsUrl('http://10.0.0.1:8080', 'ai_3.a b&c'), 'http://10.0.0.1:8080/v1/agent-sessions/instructions?invite=ai_3.a%20b%26c');
    assert.ok(!agentLinkInstructionsUrl('https://deploy.example.com', 'ai_3.abc').includes('user_id'));
});

test('the create form states a limit only when it is filled, and always an expiry', () => {
    assert.deepEqual(agentLinkRequest({label: '  laptop ', maxUses: '', days: '7'}), {label: 'laptop', expiresInDays: 7});
    assert.deepEqual(agentLinkRequest({label: '', maxUses: ' 3 ', days: 30}), {label: '', maxUses: 3, expiresInDays: 30});
    for (const maxUses of ['0', '-1', '1.5', 'many']) assert.throws(() => agentLinkRequest({maxUses, days: '7'}), /number of requests/);
    for (const days of ['', '0', '366', '2.5', 'soon', undefined]) assert.throws(() => agentLinkRequest({days}), /expires in 1 to 365 days/);
});

test('the browser makes the secret of a token and the link states its hash and its user', () => {
    const secret = agentLinkSecret();
    assert.match(secret, /^[A-Za-z0-9_-]{43}$/);
    assert.notEqual(secret, agentLinkSecret());
    assert.equal(agentLinkToken(7, secret), `ai_7.${secret}`);

    const hash = new Uint8Array(32).fill(9);
    const at = Date.UTC(2026, 11, 7, 10, 0, 0, 250);
    assert.deepEqual(agentLinkEntity({label: 'laptop', maxUses: 3, expiresInDays: 2}, 4, hash, at),
        {id: 0, label: 'laptop', tokenHash: hash, maxUses: 3, uses: 0, expiresAt: new Date(Date.UTC(2026, 11, 9, 10, 0, 0)), revokedAt: undefined, userId: 4});
    assert.deepEqual(agentLinkEntity({label: '', expiresInDays: 7}, '4', hash, at),
        {id: 0, label: '', tokenHash: hash, maxUses: undefined, uses: 0, expiresAt: new Date(Date.UTC(2026, 11, 14, 10, 0, 0)), revokedAt: undefined, userId: 4});
});

test('a link is open until it is revoked, expires or is used up, in that order', () => {
    const now = Date.UTC(2026, 11, 7, 12, 0, 0);
    const at = (hours) => new Date(now + hours * 3600e3);
    const link = {id: 1, uses: 1, expiresAt: at(24)};
    assert.deepEqual([agentLinkStatus(link, now).label, agentLinkStatus(link, now).open], ['Open', true]);
    assert.equal(agentLinkStatus({...link, maxUses: 2}, now).label, 'Open');
    assert.deepEqual([agentLinkStatus({...link, maxUses: 1}, now).label, agentLinkStatus({...link, maxUses: 1}, now).open], ['Used up', false]);
    assert.equal(agentLinkStatus({...link, maxUses: 1, expiresAt: at(-1)}, now).label, 'Expired');
    assert.equal(agentLinkStatus({...link, expiresAt: new Date(now)}, now).label, 'Expired');
    assert.equal(agentLinkStatus({...link, maxUses: 1, expiresAt: at(-1), revokedAt: at(-2)}, now).label, 'Revoked');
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
