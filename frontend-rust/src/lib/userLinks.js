// Pure helpers for users as the pages read them: the status of a user, and
// the state of an invite or of a recovery link. Kept free of VanJS and browser client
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

// Every invite states how many times it may be followed, up to this many.
export const MAX_LINK_USES = 1000;
export const DEFAULT_LINK_USES = 1000;

// The limit a create form states. It throws the sentence the form shows.
export function linkUses(value, what) {
    const n = Number(String(value ?? "").trim() || NaN);
    if (!(Number.isInteger(n) && n >= 1 && n <= MAX_LINK_USES)) throw new Error(`The number of ${what} is a whole number from 1 to ${MAX_LINK_USES}.`);
    return n;
}

// The key of a new link, which the browser that creates the link makes: 32
// random bytes in the URL-safe base64 alphabet. The entity holds it in the
// clear, so whoever is sent the entity reads the link again.
export function newLinkKey() {
    const bytes = crypto.getRandomValues(new Uint8Array(32));
    return btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

// The token of a link: its kind, the id of its entity, a dot and its key.
// It is empty for an entity that holds no key, which a release up to
// v0.0.644 made and which can no longer be followed.
export const linkToken = (kind, entity) => entity?.linkKey ? `${kind}${Number(entity.id)}.${entity.linkKey}` : "";
export const userInviteToken = (invite) => linkToken("i_", invite);
export const recoveryToken = (recovery) => linkToken("r_", recovery);

export const linkUrl = (kind, token, origin) => {
    const path = kind === "recovery" ? "recover" : "invite";
    const suffix = token.startsWith("signed.") ? "signed#" + token.slice(7) : token;
    return `${origin}/${path}/${suffix}`;
};

export const daysLeft = (expiresAt, now = Date.now()) => Math.max(1, Math.round((new Date(expiresAt).getTime() - now) / 864e5));
