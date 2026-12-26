export function browserSupportsPasskeys() {
    return typeof window !== "undefined" && !!window.PublicKeyCredential && !!navigator.credentials;
}

export function passkeyNotAllowedMessage(action, e) {
    const detail = e?.message?.trim();
    const base = `${action} could not be completed. The browser may have blocked the passkey prompt, no usable passkey may be available in this browser profile, another passkey prompt may already be open, or the request timed out.`;
    return detail ? `${base} Browser detail: ${detail}` : base;
}

export function passkeyServerErrorMessage(action, e) {
    if (e?.reason === 2) {
        return `${action} was rejected. Check the selected passkey and the address of this site.`;
    }
    return e?.message ?? `${action} failed.`;
}


const bytes = buffer => new Uint8Array(buffer);
const verification = options => options.requireUserVerification ? 'required' : 'preferred';

export async function assertPasskey(options) {
    // Login carries a random challenge. A write names a specific credential
    // and binds the 16-byte leader prefix to the 32-byte proposal digest.
    if (options.challenge.byteLength !== (options.credentialId ? 48 : 32)) {
        throw new Error("Unexpected passkey challenge length.");
    }
    const credential = await navigator.credentials.get({publicKey: {
        challenge: options.challenge,
        rpId: options.relyingPartyId,
        allowCredentials: options.credentialId
            ? [{type: 'public-key', id: options.credentialId}] : undefined,
        userVerification: verification(options),
    }});
    const {rawId, response} = credential;
    return {
        credentialId: bytes(rawId),
        clientDataJson: bytes(response.clientDataJSON),
        authenticatorData: bytes(response.authenticatorData),
        signature: bytes(response.signature),
        userHandle: response.userHandle && bytes(response.userHandle),
    };
}

export async function enrollPasskey(request) {
    const {options} = request;
    if (options.challenge.byteLength !== 32) throw new Error("Unexpected registration challenge length.");
    const credential = await navigator.credentials.create({publicKey: {
        challenge: options.challenge,
        rp: {id: options.relyingPartyId, name: request.relyingPartyName},
        user: {id: request.userHandle, name: request.userName, displayName: request.displayName},
        pubKeyCredParams: request.algorithms.map(alg => ({alg, type: 'public-key'})),
        excludeCredentials: request.excludedCredentialIds.map(id => ({id, type: 'public-key'})),
        authenticatorSelection: {
            residentKey: request.requireResidentKey ? 'required' : 'preferred',
            userVerification: verification(options),
        },
    }});
    const {rawId, response} = credential;
    const spki = response.getPublicKey?.();
    if (!spki || response.getPublicKeyAlgorithm() !== -7) throw new Error("An ES256 passkey is required.");
    const key = await crypto.subtle.importKey("spki", spki, {name: "ECDSA", namedCurve: "P-256"}, true, ["verify"]);
    return {credentialId: bytes(rawId), publicKey: bytes(await crypto.subtle.exportKey("raw", key))};
}
