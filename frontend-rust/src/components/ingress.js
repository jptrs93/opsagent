import van from 'vanjs-core';
import {acmeAttemptsS, deploymentsS, ingressesS, secretRefsS} from '../state/deployments.js';
import {create, remove, update, write} from '../state/write.js';
import {INGRESS} from '../state/tree.js';
import {deploymentDeleted} from '../lib/deployment.js';
import {acmeStatusOf, describeAcmeStatus} from '../lib/acmeAttempts.js';
import {addressText, certificatePin, publication, targetId} from '../lib/ingress.js';

const {div, h2, input, select, label, option, p, button, span} = van.tags;
const control = 'w-full min-w-0 rounded border border-gray-700 bg-transparent px-2 py-1.5 text-sm';
const action = (text, onclick, style = '') => button({type: 'button', class: 'dep-btn text-xs px-3 py-1 ' + style, onclick}, text);
const field = (title, element) => {
    element.setAttribute('aria-label', title);
    return label({class: 'flex flex-col gap-1 text-xs text-gray-400'}, title, element);
};

export function ingressList(row, open) {
    return div({class: 'flex flex-col items-start gap-2 text-xs'}, () => {
        const items = ingressesS.val.filter(i => targetId(i) === row.id);
        return div({class: 'w-full'}, ...items.map(i => {
            const h = i.config.value.https;
            const pin = certificatePin(i);
            const description = h ? h.routes.map(r => r.pathPrefix + ' → ' + r.target.containerPort).join(' · ')
                : 'TLS passthrough · ' + (i.config.value.tlsPassthrough.hostPort ?? 443);
            const status = pin ? `Secret #${pin.secretId} · v${pin.version}`
                : h ? describeAcmeStatus(acmeStatusOf(acmeAttemptsS.val, i.hostname)).text : '';
            return div({class: 'flex items-center justify-between gap-2 py-1'},
                div({class: 'min-w-0 break-words'}, p(i.hostname), p({class: 'text-gray-400'}, description),
                    status && p({class: 'text-gray-400'}, status)), action('Edit', () => open(i)));
        }));
    }, row.hostNetwork ? p('Ingress requires virtual networking.') : action('Add hostname', () => open()));
}

export function ingressEditor(row, previous, close) {
    const https = previous?.config.value.https;
    const tls = previous?.config.value.tlsPassthrough;
    const pin = previous && certificatePin(previous);
    const error = van.state('');
    const saving = van.state(false);
    const hostname = input({class: control, value: previous?.hostname ?? '', disabled: !!previous, placeholder: 'api.example.org'});
    const addresses = input({class: control, value: addressText(previous?.listen), placeholder: 'All addresses'});
    const kind = van.state(tls ? 'tls' : 'https');
    const choices = (values, initial, onchange) => select({class: control, ...(onchange && {onchange})},
        ...values.map(([value, text]) => option({value, selected: String(initial) === String(value)}, text)));
    const targets = deploymentsS.val.map(d => d.config).filter(c => !deploymentDeleted(c) &&
        c.deployment.spaceId === row.spaceId && c.deployment.spec.networking.mode === 1);
    const deployment = choices(targets.map(c => [c.deployment.id, c.deployment.name]), row.id);
    const sources = [['http', 'Automatic · HTTP-01'], ['alpn', 'Automatic · TLS-ALPN-01']];
    for (const ref of secretRefsS.val) {
        if (ref.spaceId === row.spaceId || ref.spaceId === 1) {
            sources.push([ref.stableId + '/' + ref.version, `${ref.name} (#${ref.stableId}) · v${ref.version}`]);
        }
    }
    const source = pin ? pin.secretId + '/' + pin.version : https?.certSource?.value.acme?.challenge === 2 ? 'alpn' : 'http';
    if (pin && !sources.some(([v]) => v === source)) sources.push([source, 'Current pin · ' + source]);
    const certificate = choices(sources, source);
    const number = (value, placeholder = '') => input({class: control, type: 'number', min: 1, value: value ?? '', placeholder});
    const port = number(tls?.target.containerPort);
    const hostPort = number(tls?.hostPort, '443');
    const path = (r = {}) => ({
        pathPrefix: input({class: control, value: r.pathPrefix ?? '/'}),
        port: number(r.target?.containerPort),
        stripPrefix: input({type: 'checkbox', checked: r.stripPrefix ?? false}),
        backendProtocol: choices([[2, 'HTTP/1'], [1, 'h2c']], r.backendProtocol ?? 2),
        maxRequestBodyBytes: number(r.maxRequestBodyBytes, 'Unlimited'),
        flushIntervalMs: number(r.flushIntervalMs, 'Default'),
    });
    const paths = van.state((https?.routes ?? [{}]).map(path));
    const fields = () => div({class: 'flex flex-col gap-3'}, ...paths.val.map(r =>
        div({class: 'grid grid-cols-2 gap-2 border-t border-gray-700 pt-3'},
            field('Path prefix', r.pathPrefix), field('Container port', r.port), field('Backend', r.backendProtocol),
            label({class: 'flex items-center gap-2 text-xs'}, r.stripPrefix, 'Strip prefix'),
            field('Maximum body (bytes)', r.maxRequestBodyBytes), field('Flush interval (ms)', r.flushIntervalMs),
            paths.val.length > 1 ? action('Remove path', () => { paths.val = paths.val.filter(p => p !== r); }) : '')));
    async function submit(deleting) {
        if (saving.val || !deployment.value && !deleting) return;
        if (deleting && !window.confirm(`Withdraw ${previous.hostname} from this deployment?`)) return;
        saving.val = true;
        try {
            const base = {blockSeq: previous?.blockSeq};
            if (deleting) {
                await write(remove(INGRESS, previous.id, base));
            } else {
                const next = publication({
                    previous, hostname: hostname.value, deploymentId: deployment.value, addresses: addresses.value,
                    kind: kind.val, certificate: certificate.value, port: port.value, hostPort: hostPort.value,
                    routes: paths.val.map(r => Object.fromEntries(Object.entries(r).map(([key, el]) =>
                        [key, key === 'stripPrefix' ? el.checked : el.value]))),
                });
                await write(previous ? update(INGRESS, previous.id, () => next, base) : create(INGRESS, next));
            }
            close();
        } catch (e) {
            error.val = e.message;
        } finally {
            saving.val = false;
        }
    }
    const title = previous ? 'Edit ingress' : 'Publish hostname';
    return div({role: 'dialog', 'aria-label': title, 'aria-modal': 'true', class: 'fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4'},
        div({class: 'card app-scroll flex w-full max-w-lg flex-col gap-3 overflow-y-auto max-h-[90vh] shadow-2xl'},
            h2({class: 'font-semibold'}, title),
            field('Hostname', hostname), field('Target deployment', deployment),
            field('Listen addresses or prefixes, separated by commas', addresses),
            field('Protocol', choices([['https', 'HTTPS'], ['tls', 'TLS passthrough']], kind.val, e => { kind.val = e.target.value; })),
            () => kind.val === 'tls' ? div({class: 'grid grid-cols-2 gap-2'}, field('Host port', hostPort), field('Container port', port))
                : div({class: 'flex flex-col gap-3'}, field('Certificate', certificate), fields,
                    action('Add path', () => { paths.val = [...paths.val, path()]; })),
            () => error.val ? p({class: 'text-sm text-red-400'}, error.val) : '',
            div({class: 'flex items-center gap-2'}, previous ? action('Delete ingress', () => submit(true), 'dep-btn-danger') : '',
                span({class: 'flex-1'}), action('Cancel', () => { if (!saving.val) close(); }),
                action(() => saving.val ? 'Saving…' : 'Save ingress', () => submit(false), 'dep-btn-primary'))));
}
