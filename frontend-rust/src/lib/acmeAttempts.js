import {formatDate, formatDateTime} from './date.js';
import {acmeFailureReasonText} from './reconcileFailure.js';

export const ACME_REQUESTED = 1, ACME_CHALLENGE_POSTED = 2, ACME_CHALLENGE_READY = 3, ACME_ISSUED = 4, ACME_FAILED = 5;
export const ACME_TLS_ALPN_01 = 2;

const open = state => state === ACME_REQUESTED || state === ACME_CHALLENGE_POSTED || state === ACME_CHALLENGE_READY;
const millis = value => value instanceof Date ? value.getTime() : Number(value || 0);

export const acmeMethodName = method => Number(method) === ACME_TLS_ALPN_01 ? 'tls-alpn-01' : 'http-01';

// The hostnames of a deployment's HTTPS routes whose certificate is obtained
// by ACME: a route with no certificate source, or with the acme source.
export function acmeHostnamesOfRoutes(routes) {
    const out = new Set();
    for (const route of routes || []) {
        const https = route?.config?.value?.https;
        if (!https || https.certSource?.value?.secret) continue;
        const hostname = String(route.hostname || '').trim().toLowerCase().replace(/\.$/, '');
        if (hostname) out.add(hostname);
    }
    return [...out].sort();
}

// The primary keeps two attempts of a hostname at most: the last issued one
// and the last one.
export function acmeStatusOf(attempts, hostname) {
    let issued, last;
    for (const attempt of attempts || []) {
        if (attempt.hostname !== hostname) continue;
        if (!last || attempt.id > last.id) last = attempt;
        if (Number(attempt.state) === ACME_ISSUED && (!issued || attempt.id > issued.id)) issued = attempt;
    }
    return {hostname, issued, last};
}

const waiting = (attempt, nodeName) => {
    const state = Number(attempt.state);
    const initiator = nodeName(attempt.initiator);
    if (state === ACME_REQUESTED) return `${initiator} is opening an order`;
    if (state === ACME_CHALLENGE_READY) return `${initiator} asked the CA to validate`;
    const reported = new Set((attempt.readyReports || []).map(report => Number(report.node)));
    const pending = (attempt.answeringNodes || []).filter(id => !reported.has(Number(id))).map(nodeName);
    return pending.length ? `waiting for ${pending.join(', ')} to serve the answer` : 'every node serves the answer';
};

// One line for a hostname: the certificate it has, and what the last attempt
// is doing or why it failed and when the next one is due.
export function describeAcmeStatus(status, opts = {}) {
    const now = millis(opts.now ?? Date.now());
    const nodeName = opts.nodeName || (id => `node ${id}`);
    const {issued, last} = status;
    const parts = [];
    let tone = 'muted';
    if (issued) {
        const notAfter = millis(issued.certificate?.notAfter);
        if (notAfter && notAfter <= now) {
            parts.push(`certificate expired ${formatDate(new Date(notAfter))}`);
            tone = 'attention';
        } else {
            parts.push(notAfter ? `certificate valid until ${formatDate(new Date(notAfter))}` : 'certificate issued');
            tone = 'ok';
        }
    } else {
        parts.push('no certificate yet');
    }
    if (last && last !== issued) {
        const state = Number(last.state);
        const label = `attempt ${last.attempt} (${acmeMethodName(last.method)})`;
        if (open(state)) {
            parts.push(`${label}: ${waiting(last, nodeName)}`);
        } else if (state === ACME_FAILED) {
            const retryAfter = millis(last.failure?.retryAfter);
            const next = retryAfter > now ? `next attempt ${formatDateTime(new Date(retryAfter))}` : 'next attempt due';
            parts.push(`${label} failed: ${acmeFailureReasonText(last.failure?.reason)}; ${next}`);
            tone = 'attention';
        }
    } else if (!last) {
        parts.push('no attempt yet');
    }
    return {hostname: status.hostname, text: parts.join(' · '), tone};
}
