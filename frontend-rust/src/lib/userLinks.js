// Pure helpers for users as the pages read them: the status of a user, and
// the state of an invite or of a recovery link. Kept free of VanJS and browser client
// imports so they can be unit tested outside a browser.

// User, node and agent invites share the same status numbers. Only
// recovery links can be redeemed.
export const LINK_ACTIVE = 1, LINK_REVOKED = 2, RECOVERY_REDEEMED = 3;
export const USER_ACTIVE = 1, USER_UNAPPROVED_LOCKED = 2, USER_RECOVERING_LOCKED = 3, USER_REJECTED = 4;

export const userUnapproved = (user) => Number(user?.status || 0) === USER_UNAPPROVED_LOCKED;
export const userRecovering = (user) => Number(user?.status || 0) === USER_RECOVERING_LOCKED;
// A rejected user stays in the state and no page lists it.
export const userRejected = (user) => Number(user?.status || 0) === USER_REJECTED;
export const userLocked = (user) => userUnapproved(user) || userRecovering(user);

const validTime = (value) => value instanceof Date && value.getTime() > 0;
const past = (value, now) => validTime(value) && value.getTime() <= now;

// An invite can be followed until it is revoked, expires, or has made as many
// users as it allows.
export function inviteStatus(invite, now = Date.now()) {
    if (invite?.status === LINK_REVOKED) return {label: "Revoked", open: false, tone: "text-gray-500"};
    if (past(invite?.expiresAt, now)) return {label: "Expired", open: false, tone: "text-gray-500"};
    if (invite?.maxUses != null && Number(invite.uses || 0) >= Number(invite.maxUses)) return {label: "Used up", open: false, tone: "text-gray-400"};
    return {label: "Open", open: true, tone: "text-green-400"};
}

export const inviteUses = (invite) => invite?.maxUses != null ? `${Number(invite.uses || 0)} of ${Number(invite.maxUses)}` : String(Number(invite?.uses || 0));

// A recovery link is followed once.
export function recoveryStatus(recovery, now = Date.now()) {
    if (recovery?.status === RECOVERY_REDEEMED) return {label: "Used", open: false, tone: "text-gray-400"};
    if (recovery?.status === LINK_REVOKED) return {label: "Revoked", open: false, tone: "text-gray-500"};
    if (past(recovery?.expiresAt, now)) return {label: "Expired", open: false, tone: "text-gray-500"};
    return {label: "Unused", open: true, tone: "text-amber-300"};
}

// Every invite states how many times it may be followed, up to this many.
export const MAX_LINK_USES = 1000;
export const DEFAULT_LINK_USES = 1000;

// The limit a create form states. It throws the sentence the form shows.
export function linkUses(value, what) {
    const n = Number(String(value ?? "").trim() || NaN);
    if (!(Number.isInteger(n) && n >= 1 && n <= MAX_LINK_USES)) throw new Error(`The number of ${what} is a whole number from 1 to ${MAX_LINK_USES}.`);
    return n;
}

// The private copy key belongs in the fragment, outside the HTTP request.
export const linkUrl = (kind, token, origin) => {
    if (!/^signed\.[a-zA-Z0-9_-]+$/.test(token)) throw new Error("Invalid signed link.");
    return `${origin}/${kind === "recovery" ? "recover" : "invite"}/signed#${token.slice(7)}`;
};
