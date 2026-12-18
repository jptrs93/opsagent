import van from 'vanjs-core';
import {acmeAttemptsS, ingressesS, secretRefsS} from '../state/deployments.js';
import {acmeStatusOf, describeAcmeStatus} from '../lib/acmeAttempts.js';
import {certificatePin, targetId} from '../lib/ingress.js';

const {div, p} = van.tags;

export function routesText(ingress) {
    const https = ingress.config.value.https;
    if (https) return https.routes.map(route => `${route.pathPrefix} → ${route.target.containerPort}`).join(' · ');
    const tls = ingress.config.value.tlsPassthrough;
    return `TLS passthrough · ${tls.hostPort ?? 443} → ${tls.target.containerPort}`;
}

// certificateStatus states where the certificate of a hostname comes from
// and, for one the cluster obtains, how far it is.
export function certificateStatus(ingress) {
    const pin = certificatePin(ingress);
    if (pin) {
        const ref = secretRefsS.val.find(item => Number(item.stableId) === Number(pin.secretId));
        return {text: `${ref?.name || `secret #${pin.secretId}`} · v${pin.version}`, tone: 'muted'};
    }
    if (!ingress.config.value.https) return {text: '', tone: 'muted'};
    return describeAcmeStatus(acmeStatusOf(acmeAttemptsS.val, ingress.hostname));
}

// ingressList names the hostnames published for a deployment. The Network
// page edits them.
export function ingressList(row) {
    return div({class: 'flex flex-col items-start gap-2 text-xs', 'data-testid': 'deployment-ingress-list'}, () => {
        const items = ingressesS.val.filter(i => targetId(i) === row.id);
        if (!items.length) return p({class: 'text-gray-500'}, row.hostNetwork ? 'Ingress requires virtual networking.' : 'No hostname is published.');
        return div({class: 'w-full'}, ...items.map(i => div({class: 'min-w-0 break-words py-1', 'data-testid': 'deployment-ingress'},
            p(i.hostname), p({class: 'text-gray-400'}, routesText(i)), certificateStatus(i).text ? p({class: 'text-gray-400'}, certificateStatus(i).text) : '')));
    });
}
