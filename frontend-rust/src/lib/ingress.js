import {formatIpPrefix, parseIpPrefix} from './ipaddr.js';

export const targetId = i => i.config.value.https?.routes[0].target.deploymentId
    ?? i.config.value.tlsPassthrough.target.deploymentId;

export const certificatePin = i => i.config.value.https?.certSource?.value.secret?.secret;

export function addressText(listen = []) {
    if (listen.some(l => !l.addresses.length)) return '';
    return [...new Set(listen.flatMap(l => l.addresses.map(formatIpPrefix)))].join(', ');
}

// masked clears the bits of an address past the length of its prefix.
function masked(prefix) {
    const family = prefix?.value?.ipv4 ? 'ipv4' : prefix?.value?.ipv6 ? 'ipv6' : '';
    const held = family && prefix.value[family];
    const octets = held?.address?.octets;
    const bits = Number(held?.prefixLength || 0);
    if (!octets || octets.length !== (family === 'ipv4' ? 4 : 16) || bits > octets.length * 8) return prefix;
    const out = Uint8Array.from(octets);
    for (let i = 0; i < out.length; i++) {
        const keep = Math.min(8, Math.max(0, bits - i * 8));
        out[i] &= (0xff << (8 - keep)) & 0xff;
    }
    return {value: {[family]: {...held, address: {...held.address, octets: out}}}};
}

const positive = (value, max = Number.MAX_SAFE_INTEGER) => {
    const n = Number(value);
    if (!Number.isSafeInteger(n) || n < 1 || n > max) throw new Error(`Enter a whole number between 1 and ${max}.`);
    return n;
};

// The editor offers one placement and one combined prefix set. Preserve the
// original selectors when an unrelated field changes.
export function publication({previous, hostname, deploymentId, addresses, kind, certificate, routes, port, hostPort}) {
    const target = containerPort => ({deploymentId: positive(deploymentId), containerPort: positive(containerPort, 65535)});
    const next = {id: previous?.id ?? 0, hostname: previous?.hostname ?? hostname.trim().toLowerCase().replace(/\.$/, ''), listen: []};
    if (!next.hostname) throw new Error('Enter a hostname.');
    if (previous && addresses === addressText(previous.listen) && targetId(previous) === Number(deploymentId)) {
        next.listen = previous.listen;
    } else if (addresses.trim()) {
        next.listen.push({addresses: addresses.split(',').map(raw => {
            const prefix = parseIpPrefix(raw.trim());
            if (!prefix) throw new Error(`Invalid address or prefix “${raw}”.`);
            return masked(prefix);
        })});
    }
    if (kind === 'tls') {
        const tlsPassthrough = {target: target(port)};
        if (hostPort) tlsPassthrough.hostPort = positive(hostPort, 65535);
        next.config = {value: {tlsPassthrough}};
        return next;
    }
    const seen = new Set();
    const https = {routes: routes.map(r => {
        const pathPrefix = r.pathPrefix.trim().replace(/\/$/, '') || '/';
        if (!pathPrefix.startsWith('/') || seen.has(pathPrefix)) throw new Error('Use distinct paths beginning with /.');
        seen.add(pathPrefix);
        const route = {pathPrefix, target: target(r.port), stripPrefix: r.stripPrefix, backendProtocol: Number(r.backendProtocol)};
        if (r.maxRequestBodyBytes) route.maxRequestBodyBytes = positive(r.maxRequestBodyBytes);
        if (r.flushIntervalMs) route.flushIntervalMs = positive(r.flushIntervalMs, 4294967295);
        return route;
    })};
    if (!https.routes.length) throw new Error('Add at least one HTTPS path.');
    if (certificate === 'alpn') https.certSource = {value: {acme: {challenge: 2}}};
    else if (certificate === 'http') {
        const existing = previous?.config.value.https?.certSource;
        if (existing?.value.acme?.challenge === 1) https.certSource = existing;
    } else {
        const [secretId, version] = certificate.split('/').map(v => positive(v));
        https.certSource = {value: {secret: {secret: {secretId, version}}}};
    }
    next.config = {value: {https}};
    return next;
}
