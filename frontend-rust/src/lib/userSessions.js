// Pure helpers for the user sessions list. Kept free of VanJS and browser client
// imports so they can be unit tested outside a browser.

import {PICKUP_TTL_MS} from "./agentSessions.js";

const USER_SESSION_REVOKED = 2;
const AGENT_KEY_AWAITING_COLLECTION = 1;
const deadline = (accepted, lifetime) => accepted instanceof Date && accepted.getTime() > 0 && lifetime > 0
    ? new Date(accepted.getTime() + lifetime)
    : null;

export const userSessionExpiresAt = (session) => deadline(session?.createdAt, session?.lifetime);

// A pending agent key has a collection deadline. Its lifetime starts
// with the acceptance of the active version.
const awaitingCollection = key => key.agent && key.status === AGENT_KEY_AWAITING_COLLECTION;
export const signingKeyExpiresAt = key => deadline(key.acceptedAt, awaitingCollection(key) ? PICKUP_TTL_MS : key.lifetime);

export function signingKeyStatus(key, now = Date.now()) {
    const pending = awaitingCollection(key);
    const expires = signingKeyExpiresAt(key);
    if (!expires) return {label: "Unknown", tone: "text-gray-500"};
    if (expires.getTime() <= now) {
        return {label: pending ? "Collection expired" : "Expired", tone: "text-gray-500"};
    }
    if (pending) return {label: "Awaiting collection", tone: "text-amber-400"};
    return {label: "Active", tone: "text-green-400"};
}

export function userSessionStatus(session, now = Date.now()) {
    if (session?.status === USER_SESSION_REVOKED) return {label: "Revoked", tone: "text-gray-500"};
    const expires = userSessionExpiresAt(session);
    if (!expires) return {label: "Unknown", tone: "text-gray-500"};
    if (expires.getTime() <= now) {
        return {label: "Expired", tone: "text-gray-500"};
    }
    return {label: "Active", tone: "text-green-400"};
}

export const userSessionLive = (session, now = Date.now()) => userSessionStatus(session, now).label === "Active";

export function summarizeUserAgent(ua) {
    if (!ua) return "Unknown device";
    const os = /iPhone/.test(ua) ? "iPhone"
        : /iPad/.test(ua) ? "iPad"
            : /Android/.test(ua) ? "Android"
                : /Mac OS X|Macintosh/.test(ua) ? "macOS"
                    : /Windows/.test(ua) ? "Windows"
                        : /Linux|X11/.test(ua) ? "Linux"
                            : "";
    let browser = "";
    let match;
    if ((match = /Edg(?:e|A|iOS)?\/(\d+)/.exec(ua))) browser = `Edge ${match[1]}`;
    else if ((match = /OPR\/(\d+)/.exec(ua))) browser = `Opera ${match[1]}`;
    else if ((match = /Firefox\/(\d+)/.exec(ua))) browser = `Firefox ${match[1]}`;
    else if ((match = /Chrome\/(\d+)/.exec(ua))) browser = `Chrome ${match[1]}`;
    else if (/Safari\//.test(ua)) {
        const version = /Version\/(\d+)/.exec(ua);
        browser = version ? `Safari ${version[1]}` : "Safari";
    }
    if (browser && os) return `${browser} · ${os}`;
    return browser || os || ua.slice(0, 40);
}
