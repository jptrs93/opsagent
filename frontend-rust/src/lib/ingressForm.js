// The form of the ingress editor: the fields a person fills in, read from
// and written to the instance the code of an ingress states.
import {addressesText, prefixInstance} from '../dsl/ingress.js';
import {masked} from './ingress.js';
import {parseIpPrefix} from './ipaddr.js';

const ACME = {http: 'Http01', alpn: 'TlsAlpn01'};
const text = value => value === undefined || value === null || value === 0 ? '' : String(value);
const number = value => {
    const n = Number(String(value ?? '').trim());
    return Number.isFinite(n) ? n : NaN;
};

function certificateOf(https) {
    const source = https?.cert_source;
    if (source?.secret_cert_source) return `${source.secret_cert_source.secret.secret_id}/${source.secret_cert_source.secret.version}`;
    return source?.acme_cert_source?.challenge === 'TlsAlpn01' ? 'alpn' : 'http';
}

export function ingressForm(instance) {
    const tls = instance.config.tls_passthrough_config;
    const https = instance.config.https_config;
    const target = tls ? tls.target : https.routes[0]?.target;
    return {
        hostname: instance.hostname,
        deploymentId: Number(target?.deployment_id || 0),
        addresses: addressesText(instance.listen),
        kind: tls ? 'tls' : 'https',
        certificate: certificateOf(https),
        port: text(tls?.target.container_port),
        hostPort: text(tls?.host_port),
        routes: (https?.routes || [{path_prefix: '/'}]).map(route => ({
            pathPrefix: route.path_prefix || '/',
            port: text(route.target?.container_port),
            stripPrefix: Boolean(route.strip_prefix),
            backendProtocol: route.backend_protocol || 'Http1',
            maxRequestBodyBytes: text(route.max_request_body_bytes),
            flushIntervalMs: text(route.flush_interval_ms),
        })),
    };
}

// The form offers one combined set of prefixes and no node. The selectors
// of the instance the form was filled from stand while the addresses and
// the deployment are as they were.
function listenOf(form, base) {
    if (form.addresses.trim() === addressesText(base.listen) && form.deploymentId === ingressForm(base).deploymentId) return base.listen;
    if (!form.addresses.trim()) return [];
    return [{addresses: form.addresses.split(',').map(raw => {
        const prefix = parseIpPrefix(raw.trim());
        if (!prefix) throw new Error(`${JSON.stringify(raw.trim())} is not an address or a prefix such as "203.0.113.0/24".`);
        return prefixInstance(masked(prefix));
    })}];
}

function sourceOf(form, base) {
    if (form.certificate.includes('/')) {
        const [secret_id, version] = form.certificate.split('/').map(Number);
        return {secret_cert_source: {secret: {secret_id, version}}};
    }
    const before = base.config.https_config?.cert_source;
    if (form.certificate === 'http' && !before?.acme_cert_source) return undefined;
    return {acme_cert_source: {challenge: ACME[form.certificate]}};
}

// formInstance is the instance a form states. A field that holds no number
// gives one no law accepts, so the laws name it.
export function formInstance(form, base) {
    const port = value => { const n = number(value); return Number.isInteger(n) ? n : 0; };
    const optional = value => String(value ?? '').trim() ? {value: Number.isInteger(number(value)) ? number(value) : -1} : null;
    const target = value => ({deployment_id: Number(form.deploymentId || 0), container_port: port(value)});
    const instance = {id: base.id, hostname: form.hostname, listen: listenOf(form, base)};
    if (form.kind === 'tls') {
        const hostPort = optional(form.hostPort);
        instance.config = {tls_passthrough_config: {...(hostPort ? {host_port: hostPort.value} : {}), target: target(form.port)}};
        return instance;
    }
    const source = sourceOf(form, base);
    instance.config = {https_config: {
        ...(source ? {cert_source: source} : {}),
        routes: form.routes.map(route => {
            const body = optional(route.maxRequestBodyBytes);
            const flush = optional(route.flushIntervalMs);
            return {
                path_prefix: route.pathPrefix.trim().replace(/(.)\/$/, '$1') || '/',
                target: target(route.port),
                strip_prefix: Boolean(route.stripPrefix),
                backend_protocol: route.backendProtocol,
                ...(body ? {max_request_body_bytes: body.value} : {}),
                ...(flush ? {flush_interval_ms: flush.value} : {}),
            };
        }),
    }};
    return instance;
}
