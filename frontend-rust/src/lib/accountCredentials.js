// Generated English phrases may be copied with extra spaces or line breaks.
export const normalizePhrase = text => text.trim().toLowerCase().replace(/\s+/g, " ");

export function confirmPhrase(generated, entered) {
    return generated.split(" ").length === 12 && normalizePhrase(entered) === generated;
}

export function keyName(key) {
    if (key.label) return key.label;
    const kind = {passkey: "Passkey", ed25519: "Ed25519 key", p256: "P-256 key"}[key.kind];
    return `${kind || "User key"} #${key.id}`;
}

export function canRemoveKey(keys, id) {
    return keys.some(key => key.id === id) && keys.some(key => key.id !== id);
}
