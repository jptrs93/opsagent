// Pure helpers for users as the pages read them: the status of a user, and
// the state of an invite or of a recovery link. Kept free of van and capi
// imports so they can be unit tested outside a browser.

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
    if (validTime(invite?.revokedAt)) return {label: "Revoked", open: false, tone: "text-gray-500"};
    if (past(invite?.expiresAt, now)) return {label: "Expired", open: false, tone: "text-gray-500"};
    if (invite?.maxUses != null && Number(invite.uses || 0) >= Number(invite.maxUses)) return {label: "Used up", open: false, tone: "text-gray-400"};
    return {label: "Open", open: true, tone: "text-green-400"};
}

export const inviteUses = (invite) => invite?.maxUses != null ? `${Number(invite.uses || 0)} of ${Number(invite.maxUses)}` : String(Number(invite?.uses || 0));

// A recovery link is followed once.
export function recoveryStatus(recovery, now = Date.now()) {
    if (validTime(recovery?.redeemedAt)) return {label: "Used", open: false, tone: "text-gray-400"};
    if (validTime(recovery?.revokedAt)) return {label: "Revoked", open: false, tone: "text-gray-500"};
    if (past(recovery?.expiresAt, now)) return {label: "Expired", open: false, tone: "text-gray-500"};
    return {label: "Unused", open: true, tone: "text-amber-300"};
}

export const linkUrl = (kind, token, origin) => `${origin}/${kind === "recovery" ? "recover" : "invite"}/${token}`;

export const daysLeft = (expiresAt, now = Date.now()) => Math.max(1, Math.round((new Date(expiresAt).getTime() - now) / 864e5));
