// Pure helpers for agent links: the agent session invites of a user, which an
// agent follows to request a session. Kept free of van and capi imports so
// they can be unit tested outside a browser.

export {nodeInviteSecret as agentLinkSecret} from "./nodeInvites.js";
import {inviteStatus} from "./userLinks.js";
export {inviteStatus as agentLinkStatus, inviteUses as agentLinkUses} from "./userLinks.js";

export const DEFAULT_AGENT_LINK_DAYS = 90;
export const DEFAULT_AGENT_LINK_REQUESTS = 1000;
export const MAX_AGENT_LINK_DAYS = 365;

const INSTRUCTIONS_PATH = "/v1/agent-sessions/instructions";
const AGENT_LINK_TOKEN_KIND = "ai_";

// The token of an agent link: its id and its secret. The link holds the
// SHA-256 of the secret, and the primary never receives the secret from the
// browser.
export const agentLinkToken = (id, secret) => `${AGENT_LINK_TOKEN_KIND}${Number(id)}.${secret}`;

// The one line a user gives an agent: the URL of the instructions, which
// carries the token of the link.
export const agentLinkInstructionsUrl = (origin, token) =>
    `${String(origin || "").replace(/\/+$/, "")}${INSTRUCTIONS_PATH}?invite=${encodeURIComponent(token)}`;

// What a user pastes to an agent with the link: the URL and what to do with
// it.
export const agentLinkPrompt = (url) =>
    `Read the OpenDeploy API instructions at ${url} and follow them to request a session. Show me the approval code and wait for me to approve it. Keep the link and the token of the session private.`;

// The tokens of the links a browser made, which it keeps so that a link can
// be copied again: {user id: {link id: token}} under one key of its storage.
// The primary holds the hash of a token alone, so another browser cannot
// show the link.
export const AGENT_LINK_TOKENS_KEY = "opsagent_agent_link_tokens";

const readTokens = (storage) => {
    try {
        const all = JSON.parse(storage?.getItem(AGENT_LINK_TOKENS_KEY) || "{}");
        return all && typeof all === "object" && !Array.isArray(all) ? all : {};
    } catch {
        return {};
    }
};

const writeTokens = (storage, all) => {
    try { storage?.setItem(AGENT_LINK_TOKENS_KEY, JSON.stringify(all)); } catch {}
};

// The tokens the storage holds for the links of a user, by link id.
export const heldAgentLinkTokens = (storage, userId) => {
    const held = readTokens(storage)[Number(userId)];
    return held && typeof held === "object" ? held : {};
};

export function keepAgentLinkToken(storage, userId, linkId, token) {
    const all = readTokens(storage);
    all[Number(userId)] = {...heldAgentLinkTokens(storage, userId), [Number(linkId)]: token};
    writeTokens(storage, all);
}

// Drops the tokens of the links of a user that can no longer be followed:
// the ones the list holds as revoked, expired or used up. A token whose
// link the list does not hold stays, since the list is empty until the
// state has loaded. It returns the tokens left.
export function pruneAgentLinkTokens(storage, userId, links, now = Date.now()) {
    const held = heldAgentLinkTokens(storage, userId);
    const closed = new Set((links || []).filter((link) => !inviteStatus(link, now).open).map((link) => String(Number(link.id))));
    const left = Object.fromEntries(Object.entries(held).filter(([id]) => !closed.has(id)));
    if (Object.keys(left).length !== Object.keys(held).length) {
        const all = readTokens(storage);
        if (Object.keys(left).length) all[Number(userId)] = left;
        else delete all[Number(userId)];
        writeTokens(storage, all);
    }
    return left;
}

// The agent session invite a create states, from what the form gave, the
// user it is for and the hash of the secret of its token.
export function agentLinkEntity({label, maxUses, expiresInDays}, userId, tokenHash, now = Date.now()) {
    return {
        id: 0, label, tokenHash, maxUses, uses: 0,
        expiresAt: new Date(Math.floor(now / 1000) * 1000 + expiresInDays * 86400000),
        revokedAt: undefined,
        userId: Number(userId),
    };
}

// What the create form states. An empty limit is none, and a link always
// expires. It throws the sentence the form shows.
export function agentLinkRequest({label, maxUses, days}) {
    const request = {label: (label || "").trim()};
    const limit = String(maxUses ?? "").trim();
    if (limit) {
        const n = Number(limit);
        if (!(Number.isInteger(n) && n >= 1)) throw new Error("The number of requests is a whole number of 1 or more, or empty for no limit.");
        request.maxUses = n;
    }
    const n = Number(String(days ?? "").trim() || NaN);
    if (!(Number.isInteger(n) && n >= 1 && n <= MAX_AGENT_LINK_DAYS)) throw new Error(`The link expires in 1 to ${MAX_AGENT_LINK_DAYS} days.`);
    request.expiresInDays = n;
    return request;
}

export const agentLinkName = (link, id = link?.id) => link?.label || `link #${Number(id)}`;

// The link a session was requested through, as its row names it: empty for
// a session that came through none.
export const sessionLinkName = (session, links) => {
    const id = Number(session?.invite || 0);
    return id ? agentLinkName((links || []).find((link) => Number(link.id) === id), id) : "";
};
