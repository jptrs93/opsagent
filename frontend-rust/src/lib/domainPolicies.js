const WILDCARD = "*.";

const LABEL = /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/;

// canonicalDomain returns a value as the server stores it (trimmed, lower
// case, no trailing dot), or null when it is neither a hostname nor "*." and
// a hostname. The 253 limit is on the hostname, as on the server.
export function canonicalDomain(raw) {
    const value = String(raw).trim().toLowerCase();
    const wildcard = value.startsWith(WILDCARD);
    const hostname = (wildcard ? value.slice(WILDCARD.length) : value).replace(/\.$/, "");
    if (!hostname || hostname.length > 253 || !hostname.split(".").every((label) => LABEL.test(label))) return null;
    return (wildcard ? WILDCARD : "") + hostname;
}

// parseDomains reads a typed list, one value per line or comma separated,
// into the canonical values without duplicates and the tokens that are not
// domains.
export function parseDomains(text) {
    const domains = [];
    const invalid = [];
    for (const token of String(text || "").split(/[\s,]+/).filter(Boolean)) {
        const domain = canonicalDomain(token);
        if (domain === null) invalid.push(token);
        else if (!domains.includes(domain)) domains.push(domain);
    }
    return {domains: domains.sort(), invalid};
}

// --- decision -------------------------------------------------------------------

// A "*." pattern covers every name below its suffix, not the suffix itself.
export const patternCovers = (pattern, hostname) =>
    pattern.startsWith(WILDCARD) ? hostname.endsWith(pattern.slice(1)) : pattern === hostname;

// Two suffix wildcards overlap if either covers the other's suffix.
export const overlaps = (left, right) =>
    left === right || patternCovers(left, right) || patternCovers(right, left);

export function allocationProblem(spaceId, parsed, allocations) {
    if (!spaceId) return "Choose a space.";
    if (parsed.invalid.length) return `Invalid domain pattern “${parsed.invalid[0]}”.`;
    if (!parsed.domains.length) return "Enter at least one hostname or wildcard.";
    for (const allocation of allocations || []) {
        if (Number(allocation.spaceId) === spaceId) continue;
        for (const held of allocation.domains) {
            if (parsed.domains.some(domain => overlaps(held, domain))) {
                return `The pattern ${held} already belongs to space #${allocation.spaceId}.`;
            }
        }
    }
    return "";
}
