import {formatIpPrefix} from './ipaddr.js';

export const targetId = i => i.config.value.https?.routes[0].target.deploymentId
    ?? i.config.value.tlsPassthrough.target.deploymentId;

export const certificatePin = i => i.config.value.https?.certSource?.value.secret?.secret;

export function addressText(listen = []) {
    if (listen.some(l => !l.addresses.length)) return '';
    return [...new Set(listen.flatMap(l => l.addresses.map(formatIpPrefix)))].join(', ');
}

// masked clears the bits of an address past the length of its prefix.
export function masked(prefix) {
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
