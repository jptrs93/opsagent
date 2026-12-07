import {formatDate} from './date.js';

export const CERT_OK = 1, CERT_NOT_A_CERTIFICATE_AND_KEY = 2, CERT_HOSTNAME_NOT_COVERED = 3, CERT_EXPIRED = 4;

// The secrets that the HTTPS routes of a spec name as their certificate,
// each with the hostname of its route.
export function certSecretsOf(spec) {
    const out = [];
    for (const route of spec?.networking?.ingress || []) {
        const ref = route?.config?.value?.https?.certSource?.value?.secret?.secret;
        if (ref?.secretId) out.push({secretId: Number(ref.secretId), version: Number(ref.version || 0), hostname: String(route.hostname || '')});
    }
    return out;
}

export function describeCertificateProblem({hostname}, {result, notAfter}) {
    switch (Number(result)) {
        case CERT_NOT_A_CERTIFICATE_AND_KEY: return `The secret of ${hostname} does not hold a certificate and its key.`;
        case CERT_HOSTNAME_NOT_COVERED: return `The certificate of ${hostname} does not cover that hostname.`;
        case CERT_EXPIRED: return `The certificate of ${hostname} expired${formatDate(notAfter) ? ` on ${formatDate(notAfter)}` : ''}.`;
        default: return '';
    }
}

// certificateProblems asks the primary to read each certificate secret of a
// spec, and returns a sentence for each one that its route cannot serve. No
// write makes this check. A check that fails, as it does for a user who may
// not reveal the secret, finds no problem: the node that prepares the
// deployment reads the certificate again.
export async function certificateProblems(spec, check) {
    const answers = await Promise.all(certSecretsOf(spec).map(async cert => {
        try {
            return describeCertificateProblem(cert, await check(cert));
        } catch {
            return '';
        }
    }));
    return answers.filter(Boolean);
}
