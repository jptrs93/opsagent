// Pure helpers for the agent sessions list. Kept free of van and capi imports
// so they can be unit tested outside a browser.

// Mirrors the AgentSessionStatus enum in api-contract/model/sessions.proto. Duplicated
// rather than imported because the generated capi module reaches for `window`.
export const STATUS = {
    UNKNOWN: 0,
    PENDING: 1,
    APPROVED: 2,
    REJECTED: 3,
    REVOKED: 4,
};

// A request can be approved for REQUEST_TTL_MS and an approved session can
// be collected for PICKUP_TTL_MS (state.AgentSessionPendingTTL and
// agentSessionPickupTTL of the backend). Nothing writes an expiry: the time of
// the create or of the approval says that the session is closed.
export const REQUEST_TTL_MS = 10 * 60 * 1000;
export const PICKUP_TTL_MS = 15 * 60 * 1000;

const since = (date, now) => date instanceof Date && date.getTime() > 0 ? now - date.getTime() : 0;

export function requestExpired(session, now = Date.now()) {
    return session?.status === STATUS.PENDING && since(session.createdAt, now) >= REQUEST_TTL_MS;
}

export function sessionPending(session, now = Date.now()) {
    return session?.status === STATUS.PENDING && !requestExpired(session, now);
}

// The token is minted when the agent collects an approved session, so a
// pending or uncollected session has none.
export const sessionExpiresAt = (session) => {
    const expiresAt = session?.token?.expiresAt;
    return expiresAt instanceof Date && !Number.isNaN(expiresAt.getTime()) && expiresAt.getTime() !== 0 ? expiresAt : null;
};

// A pending or uncollected session has no expiry yet, so "no expiry" cannot
// mean expired: only an approved session with a date in the past has run out.
export function sessionExpired(session, now = Date.now()) {
    const expiresAt = sessionExpiresAt(session);
    return expiresAt !== null && expiresAt.getTime() <= now;
}

export function pickupExpired(session, now = Date.now()) {
    return session?.status === STATUS.APPROVED && sessionExpiresAt(session) === null && since(session.approvedAt, now) >= PICKUP_TTL_MS;
}

export function sessionLive(session, now = Date.now()) {
    return session?.status === STATUS.APPROVED && !sessionExpired(session, now) && !pickupExpired(session, now);
}

// Pending requests first because they are the only rows that need an action,
// then live sessions, then everything finished. The server already returns
// newest-first, so this is a stable partition rather than a re-sort.
export function orderSessions(sessions, now = Date.now()) {
    const pending = [];
    const live = [];
    const dead = [];
    for (const session of sessions || []) {
        if (sessionPending(session, now)) pending.push(session);
        else if (sessionLive(session, now)) live.push(session);
        else dead.push(session);
    }
    return [...pending, ...live, ...dead];
}

export function sessionStatus(session, now = Date.now()) {
    switch (session?.status) {
        case STATUS.PENDING:
            if (requestExpired(session, now)) return {label: "Expired", tone: "text-gray-500"};
            return {label: "Awaiting approval", tone: "text-amber-400"};
        case STATUS.REJECTED:
            return {label: "Rejected", tone: "text-gray-500"};
        case STATUS.REVOKED:
            return {label: "Revoked", tone: "text-gray-500"};
        case STATUS.APPROVED:
            if (sessionExpired(session, now)) return {label: "Expired", tone: "text-gray-500"};
            // Approved but never picked up. The distinction matters: the
            // operator did their part and the agent never came back.
            if (sessionExpiresAt(session) === null) {
                if (pickupExpired(session, now)) return {label: "Expired, not collected", tone: "text-gray-500"};
                return {label: "Approved, not collected", tone: "text-amber-400"};
            }
            return {label: "Active", tone: "text-green-400"};
        default:
            return {label: "Unknown", tone: "text-gray-500"};
    }
}

// Both a pending request and a live session can be stopped; a finished one
// cannot. The label differs because rejecting a request the operator never made
// is a different act from cutting off a session they approved.
export function sessionStoppable(session, now = Date.now()) {
    return sessionPending(session, now) || sessionLive(session, now);
}
