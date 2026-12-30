export function availableTo(source, spaceId) {
    return source.spaceId
        ? Number(source.spaceId) === Number(spaceId)
        : source.availableTo?.includes(Number(spaceId)) === true;
}

export const hex = bytes => Array.from(bytes || [], n => n.toString(16).padStart(2, "0")).join("");

export function readHex(value, size) {
    const text = value?.trim() || "";
    if (text.length !== size * 2 || !/^[0-9a-f]+$/i.test(text)) return undefined;
    return Uint8Array.from(text.match(/../g), pair => Number.parseInt(pair, 16));
}

export function sourceOrigin(source) {
    const origin = source.origin.value;
    return origin.sourceRepository?.repo || origin.sourceImage?.image;
}

export function sourceDefinition(form) {
    const sourceId = Number(form.sourceId.val);
    const version = Number(form.sourceVersion.val);
    return sourceId && version ? {sourceId, version} : undefined;
}
