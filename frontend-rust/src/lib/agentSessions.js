// Pure helpers for the agent sessions list. Kept free of VanJS and browser client imports
// so they can be unit tested outside a browser.

// AgentSessionStatus in the Rust data model.
export const STATUS = {
    UNKNOWN: 0,
    PENDING: 1,
    APPROVED: 2,
    REJECTED: 3,
    REVOKED: 4,
    ACTIVE: 5,
};

// Pending and approved sessions expire relative to the acceptance
// times of their creation and approval versions respectively.
export const REQUEST_TTL_MS = 10 * 60 * 1000;
export const PICKUP_TTL_MS = 15 * 60 * 1000;

const since = (date, now) => date instanceof Date && date.getTime() > 0 ? now - date.getTime() : 0;

export function requestExpired(session, now = Date.now()) {
    return session?.status === STATUS.PENDING && since(session.createdAt, now) >= REQUEST_TTL_MS;
}

export function sessionPending(session, now = Date.now()) {
    return session?.status === STATUS.PENDING && !!session.token && !!session.requestedSigningKey && !requestExpired(session, now);
}

// The bearer is prepared with the request. Its lifetime starts when
// the Active version is accepted.
export function sessionExpiresAt(session) {
    if (session?.status !== STATUS.ACTIVE || !session.token) return null;
    const time = session.updatedAt?.getTime();
    const lifetime = session.token.lifetime;
    return Number.isFinite(time) && lifetime > 0 ? new Date(time + lifetime) : null;
}

// Pending and approved sessions have their own deadlines before collection.
export function sessionExpired(session, now = Date.now()) {
    const expiresAt = sessionExpiresAt(session);
    return expiresAt !== null && expiresAt.getTime() <= now;
}

export function pickupExpired(session, now = Date.now()) {
    return session?.status === STATUS.APPROVED && since(session.updatedAt, now) >= PICKUP_TTL_MS;
}

export function sessionLive(session, now = Date.now()) {
    const expiresAt = sessionExpiresAt(session);
    return expiresAt !== null && expiresAt.getTime() > now;
}

// Show pending requests first, then approvals awaiting collection and
// live sessions, then finished sessions. Preserve the server's order within each group.
export function orderSessions(sessions, now = Date.now()) {
    const pending = [];
    const live = [];
    const dead = [];
    for (const session of sessions || []) {
        if (sessionPending(session, now)) pending.push(session);
        else if (sessionStoppable(session, now)) live.push(session);
        else dead.push(session);
    }
    return [...pending, ...live, ...dead];
}

export function sessionStatus(session, now = Date.now()) {
    if ((session?.status === STATUS.PENDING || session?.status === STATUS.APPROVED) && (!session.token || !session.requestedSigningKey)) {
        return {label: "New request required", tone: "text-gray-500"};
    }
    switch (session?.status) {
        case STATUS.PENDING:
            if (requestExpired(session, now)) return {label: "Expired", tone: "text-gray-500"};
            return {label: "Awaiting approval", tone: "text-amber-400"};
        case STATUS.REJECTED:
            return {label: "Rejected", tone: "text-gray-500"};
        case STATUS.REVOKED:
            return {label: "Revoked", tone: "text-gray-500"};
        case STATUS.APPROVED:
            if (pickupExpired(session, now)) return {label: "Expired, not collected", tone: "text-gray-500"};
            return {label: "Approved, not collected", tone: "text-amber-400"};
        case STATUS.ACTIVE:
            if (!sessionExpiresAt(session)) return {label: "Unknown", tone: "text-gray-500"};
            if (sessionExpired(session, now)) return {label: "Expired", tone: "text-gray-500"};
            return {label: "Active", tone: "text-green-400"};
        default:
            return {label: "Unknown", tone: "text-gray-500"};
    }
}

// A user can stop a request before approval, before pickup or while it is active.
export function sessionStoppable(session, now = Date.now()) {
    return sessionPending(session, now) || sessionLive(session, now) ||
        (session?.status === STATUS.APPROVED && !!session.token && !pickupExpired(session, now));
}
