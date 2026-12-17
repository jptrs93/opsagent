// Pure helpers for node invites and the requests for enrolment that follow
// them. Kept free of VanJS and browser client imports so they can be unit tested outside
// a browser.

import {linkToken, linkUses} from "./userLinks.js";

export const NODE_ENROLLMENT_REQUESTED = 1;

export const MAX_NODE_INVITE_DAYS = 365;

// The signed create and private seed stay in the fragment. The CA pin
// is also covered by the signed create.
export function nodeInviteLink(origin, token, caFingerprint) {
    const base = String(origin || "").replace(/\/+$/, "") + "/node-invite/";
    if (token.startsWith("signed.")) {
        const [, fragment, genesis] = token.split(".");
        return `${base}signed?ca=${caFingerprint}&genesis=${genesis}#${fragment}`;
    }
    return `${base}${token}?ca=${caFingerprint}`;
}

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
    if (!clusterAddr || !link) return "";
    return `node=$(mktemp) && \\
   curl -fsSL "${new URL(link).origin}/download/opendeploy-node-$(uname -m)" -o "$node" && chmod +x "$node" && \\
   sudo "$node" install worker \\
   --cluster-addr "${clusterAddr}" \\
   --invite "${link}" \\
   --underlay-address "$(hostname -I | awk '{print $1}')"` + (version ? ` \\
   --version "${version}"` : "");
}

// The token of a node invite, from the invite as the state holds it.
export const nodeInviteToken = (invite) => linkToken("n_", invite);

// The node invite a create states, from what the form gave and the key of
// its link.
export function nodeInviteEntity({label, maxUses, expiresInDays}, linkKey, now = Date.now()) {
    return {
        id: 0, label, linkKey, maxUses, uses: 0,
        expiresAt: expiresInDays ? new Date(Math.floor(now / 1000) * 1000 + expiresInDays * 86400000) : undefined,
        revokedAt: undefined,
    };
}

// What the create form states: an invite always has a limit, and an empty
// expiry is none. It throws the sentence the form shows.
export function nodeInviteRequest({label, maxUses, days}) {
    const request = {label: (label || "").trim(), maxUses: linkUses(maxUses, "nodes")};
    const expiry = String(days ?? "").trim();
    if (expiry) {
        const n = Number(expiry);
        if (!(Number.isInteger(n) && n >= 1 && n <= MAX_NODE_INVITE_DAYS)) throw new Error(`The link expires in 1 to ${MAX_NODE_INVITE_DAYS} days, or never when empty.`);
        request.expiresInDays = n;
    }
    return request;
}
