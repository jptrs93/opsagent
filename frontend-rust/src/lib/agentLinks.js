// Pure helpers for agent links: the agent session invites of a user, which an
// agent follows to request a session. Kept free of VanJS and browser client imports so
// they can be unit tested outside a browser.

import {DEFAULT_LINK_USES, linkToken, linkUses} from "./userLinks.js";
export {inviteStatus as agentLinkStatus, inviteUses as agentLinkUses} from "./userLinks.js";

export const DEFAULT_AGENT_LINK_DAYS = 90;
export const DEFAULT_AGENT_LINK_REQUESTS = DEFAULT_LINK_USES;
export const MAX_AGENT_LINK_DAYS = 365;

const INSTRUCTIONS_PATH = "/agent-instructions.txt";

// The token of an agent link, from the link as the state holds it.
export const agentLinkToken = (link) => linkToken("ai_", link);

// The one line a user gives an agent: the URL of the instructions, which
// carries the token of the link.
export const agentLinkInstructionsUrl = (origin, token) =>
    `${String(origin || "").replace(/\/+$/, "")}${INSTRUCTIONS_PATH}?invite=${encodeURIComponent(token)}`;

// What a user pastes to an agent with the link: the URL and what to do with
// it.
export const agentLinkPrompt = (url) =>
    `Read the OpenDeploy API instructions at ${url} and follow them to request a session. Show me the approval code and wait for me to approve it. Keep the link and the token of the session private.`;

// The agent session invite a create states, from what the form gave, the
// user it is for and the key of its link.
export function agentLinkEntity({label, maxUses, expiresInDays}, userId, linkKey, now = Date.now()) {
    return {
        id: 0, label, linkKey, maxUses, uses: 0,
        expiresAt: new Date(Math.floor(now / 1000) * 1000 + expiresInDays * 86400000),
        revokedAt: undefined,
        userId: Number(userId),
    };
}

// What the create form states: a link always has a limit and always
// expires. It throws the sentence the form shows.
export function agentLinkRequest({label, maxUses, days}) {
    const request = {label: (label || "").trim(), maxUses: linkUses(maxUses, "requests")};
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
