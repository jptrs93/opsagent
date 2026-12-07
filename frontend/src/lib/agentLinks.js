// Pure helpers for agent links: the agent session invites of a user, which an
// agent follows to request a session. Kept free of van and capi imports so
// they can be unit tested outside a browser.

export {nodeInviteSecret as agentLinkSecret} from "./nodeInvites.js";
export {inviteStatus as agentLinkStatus, inviteUses as agentLinkUses} from "./userLinks.js";

export const DEFAULT_AGENT_LINK_DAYS = 7;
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
