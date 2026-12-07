// Pure helpers for node invites and the requests for enrolment that follow
// them. Kept free of van and capi imports so they can be unit tested outside
// a browser.

export const NODE_ENROLLMENT_REQUESTED = 1;

export const MAX_NODE_INVITE_DAYS = 365;

// The link of a node invite, as the installer of a worker takes it:
// <web origin>/node-invite/<token>?ca=sha256:<hex>. The fingerprint is of the
// cluster CA, and the worker checks the certificate it is given against it.
export const nodeInviteLink = (origin, token, caFingerprint) =>
    `${String(origin || "").replace(/\/+$/, "")}/node-invite/${token}?ca=${caFingerprint}`;

const listenPort = (listen) => listen.slice(listen.lastIndexOf(":") + 1);
const hostPort = (host, port) => host.includes(":") && !host.startsWith("[") ? `[${host}]:${port}` : `${host}:${port}`;

// The address a worker dials for a listen address of the primary. A listen
// address with no host is reached at the host the browser reached.
export function dialAddress(listen, hostname) {
    const value = (listen || "").trim();
    if (!value) return "";
    if (value.startsWith(":") || value.startsWith("0.0.0.0:") || value.startsWith("[::]:")) {
        return hostname ? hostPort(hostname, listenPort(value)) : "";
    }
    return value;
}

// The command that installs a worker which requests enrolment with the
// invite. It is empty until every part is known.
export function secondaryInstallCommand({clusterAddr, link, version}) {
    if (!clusterAddr || !link || !version) return "";
    return `curl -fsSL https://raw.githubusercontent.com/jptrs93/opsagent/main/scripts/install_secondary.sh | bash -s -- \\
   --cluster-addr "${clusterAddr}" \\
   --invite "${link}" \\
   --version "${version}"`;
}

const NODE_INVITE_TOKEN_KIND = "n_";

// The secret of the token of a node invite, which the browser that creates
// the invite makes: 32 random bytes in the URL-safe base64 alphabet.
export function nodeInviteSecret() {
    const bytes = crypto.getRandomValues(new Uint8Array(32));
    return btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

// The token of a node invite: its id and its secret. The invite holds the
// SHA-256 of the secret, and the primary never receives the secret from the
// browser.
export const nodeInviteToken = (id, secret) => `${NODE_INVITE_TOKEN_KIND}${Number(id)}.${secret}`;

// The node invite a create states, from what the form gave and the hash of
// the secret of its token.
export function nodeInviteEntity({label, maxUses, expiresInDays}, tokenHash, now = Date.now()) {
    return {
        id: 0, label, tokenHash, maxUses, uses: 0,
        expiresAt: expiresInDays ? new Date(Math.floor(now / 1000) * 1000 + expiresInDays * 86400000) : undefined,
        revokedAt: undefined,
    };
}

// What the create form states. An empty limit or expiry is none. It throws
// the sentence the form shows.
export function nodeInviteRequest({label, maxUses, days}) {
    const request = {label: (label || "").trim()};
    const limit = String(maxUses ?? "").trim();
    if (limit) {
        const n = Number(limit);
        if (!(Number.isInteger(n) && n >= 1)) throw new Error("The number of nodes is a whole number of 1 or more, or empty for no limit.");
        request.maxUses = n;
    }
    const expiry = String(days ?? "").trim();
    if (expiry) {
        const n = Number(expiry);
        if (!(Number.isInteger(n) && n >= 1 && n <= MAX_NODE_INVITE_DAYS)) throw new Error(`The link expires in 1 to ${MAX_NODE_INVITE_DAYS} days, or never when empty.`);
        request.expiresInDays = n;
    }
    return request;
}
